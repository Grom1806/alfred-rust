//! Дождаться окна, которое открыла оболочка, и вывести его вперёд: см. [`crate::coming`].

use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use ::windows::Win32::UI::Shell::{
    ASSOCF_IS_PROTOCOL, ASSOCF_NONE, ASSOCSTR_EXECUTABLE, AssocQueryStringW,
};
use ::windows::core::{HSTRING, PCWSTR, PWSTR};
use alfred_desktop::OwnerHand;
use alfred_domain::WindowRef;

use super::windows::{
    Show, bring_to_front, exe_file, foreground_root, frame_child_pid, is_iconic, show,
    top_level_windows, window_title,
};
use super::{cursor_at, last_input_tick, owner_hand};
use crate::coming::{Mark, Opens, Shown};

/// Перечислить окна стоит около миллисекунды. Кто не пришёл сразу, того спрашивают реже.
const STEP: Duration = Duration::from_millis(25);
const LATE_STEP: Duration = Duration::from_millis(100);
/// Работающая программа показывает новое раньше; дальше годится и окно, где ничего не сменилось.
const LATE: Duration = Duration::from_millis(700);
/// Тяжёлая программа открывает файл и по нескольку секунд. Дольше окно хозяину уже не ко времени.
const LONGEST: Duration = Duration::from_secs(10);

/// Номер последнего открытия: прежнего окна больше не ждут.
static LAST: AtomicU32 = AtomicU32::new(0);

#[derive(Debug)]
pub(crate) struct Coming {
    mark: Mark,
    had: Vec<Shown>,
    front: Option<WindowRef>,
    owner: Owner,
    /// Номер последней своей отправки до запуска.
    sent: u32,
}

impl Coming {
    pub(crate) fn before(opens: Opens<'_>) -> Self {
        let mark = match opens {
            Opens::Site => Mark {
                exe: handler("https", true),
                file: None,
            },
            Opens::Program(exe) => Mark {
                exe: Some(exe.to_owned()),
                file: None,
            },
            Opens::File(path) => {
                let text = |s: &std::ffi::OsStr| s.to_string_lossy().into_owned();
                let kind = path.extension().map(|e| format!(".{}", text(e)));
                Mark {
                    exe: kind.and_then(|kind| handler(&kind, false)),
                    file: path.file_name().map(text),
                }
            }
        };
        Self {
            mark,
            had: windows(),
            front: foreground_root(),
            owner: Owner::now(),
            sent: crate::owner::last_sent(),
        }
    }

    pub(crate) fn bring(self) {
        let number = LAST.fetch_add(1, Ordering::SeqCst).wrapping_add(1);
        // Потока не дали: окно остаётся там, куда его поставила Windows.
        let _ = std::thread::Builder::new()
            .name("alfred-front".into())
            .spawn(move || self.wait(number));
    }

    fn wait(mut self, number: u32) {
        let began = Instant::now();
        while began.elapsed() < LONGEST
            && LAST.load(Ordering::SeqCst) == number
            && self.still_ahead()
        {
            let late = began.elapsed() >= LATE;
            if let Some(handle) = self.mark.window(&self.had, &windows(), late) {
                if is_iconic(handle) {
                    show(handle, Show::Restore);
                }
                bring_to_front(handle, true);
                return;
            }
            std::thread::sleep(if late { LATE_STEP } else { STEP });
        }
    }

    /// Впереди всё то же окно, и в нём никто не занят: ни хозяин, ни сам Альфред следующим делом.
    /// Другое окно: наше вышло само или хозяин ушёл в своё. Игра и видео на весь экран: поверх них
    /// ничего не встаёт, и свёрнутое окно там не разворачивается.
    fn still_ahead(&mut self) -> bool {
        let same = foreground_root().is_none_or(|front| {
            Some(front) == self.front && !crate::machine::fills_screen(front.handle)
        });
        same && crate::owner::last_sent() == self.sent && !self.owner.busy()
    }
}

/// Рука хозяина с запуска.
#[derive(Debug)]
struct Owner {
    /// Счёт хода. Ход кончился: его нет, и остаётся метка последнего ввода.
    hand: Option<OwnerHand>,
    tick: Option<u32>,
    cursor: Option<(i32, i32)>,
    /// Сколько раз ввод был, а мышь стояла: клавиши или щелчок.
    touches: u32,
}

impl Owner {
    fn now() -> Self {
        Self {
            hand: owner_hand(),
            tick: last_input_tick(),
            cursor: cursor_at(),
            touches: 0,
        }
    }

    /// Щёлкнул или печатает. Одно событие это ещё отпущенная клавиша, нажатая до просьбы.
    fn busy(&mut self) -> bool {
        if let Some((then, now)) = self.hand.zip(owner_hand()) {
            return now.clicks != then.clicks || now.typed_since(then);
        }
        let (tick, cursor) = (last_input_tick(), cursor_at());
        let input = tick != self.tick && !crate::owner::just_sent(tick);
        if input && cursor == self.cursor {
            self.touches += 1;
        }
        (self.tick, self.cursor) = (tick, cursor);
        self.touches >= 2
    }
}

/// Окна верхнего уровня с заголовком, сверху вниз.
fn windows() -> Vec<Shown> {
    let mut all = Vec::new();
    top_level_windows(&mut all);
    let read = |w: WindowRef| {
        let title = window_title(w.handle);
        let own = exe_file(w.pid)?;
        let framed = (own == "applicationframehost.exe").then(|| frame_child_pid(w.handle, w.pid));
        let exe = framed.flatten().and_then(exe_file).unwrap_or(own);
        (!title.is_empty()).then_some(Shown {
            handle: w.handle,
            title,
            personal: exe != "explorer.exe" && !alfred_app_maps::may_capture(&exe),
            exe,
        })
    };
    all.into_iter().filter_map(read).collect()
}

/// Программа, которой Windows открывает `what`: расширение с точкой или протокол.
pub(super) fn handler(what: &str, protocol: bool) -> Option<String> {
    let flags = if protocol {
        ASSOCF_IS_PROTOCOL
    } else {
        ASSOCF_NONE
    };
    let mut buf = [0u16; 520];
    let mut len = u32::try_from(buf.len()).ok()?;
    // SAFETY: строка и буфер живут до конца вызова, `len` это вместимость буфера в символах.
    let answer = unsafe {
        AssocQueryStringW(
            flags,
            ASSOCSTR_EXECUTABLE,
            &HSTRING::from(what),
            PCWSTR::null(),
            Some(PWSTR(buf.as_mut_ptr())),
            &raw mut len,
        )
    };
    let path = String::from_utf16_lossy(buf.split(|c| *c == 0).next()?);
    // «Выберите приложение»: программы для такого файла нет.
    let asks = path.to_lowercase().ends_with("openwith.exe");
    (answer.is_ok() && !path.is_empty() && !asks).then_some(path)
}
