//! Мышь, пиксели экрана и буфер обмена для рисования (`alfred-draw`).
//!
//! Мышь двигается абсолютными координатами всего виртуального экрана. Вмешательство хозяина
//! узнаётся по метке последнего ввода системы и по месту курсора: после каждой своей порции
//! запоминаем и то и другое, и любое расхождение на следующей проверке значит «это не мы».

use std::time::{Duration, Instant};

use ::windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND, POINT, RECT};
use ::windows::Win32::Graphics::Gdi::{GetDC, GetPixel, ReleaseDC};
use ::windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use ::windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use ::windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_MOUSE, MOUSE_EVENT_FLAGS, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_HWHEEL,
    MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_MOVE_NOCOALESCE,
    MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL,
    MOUSEINPUT, SendInput,
};
use ::windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GetCursorPos, GetSystemMetrics, GetWindowRect, HWND_MESSAGE,
    SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, WINDOW_EX_STYLE,
    WINDOW_STYLE,
};
use ::windows::core::{PCWSTR, w};
use alfred_domain::WindowRef;

use alfred_draw::{CanvasRect, Clip, Content, DrawIo, Rgb, Screen, ScreenPt, Stop};

use super::windows::{foreground_root, is_private, private_at};

/// Сколько курсор обязан простоять перед своим движением: рука, ведущая мышь, за это время видна.
const STILL: Duration = Duration::from_millis(150);
/// Допуск расхождения курсора с ожидаемым местом, пикселей (округление нормализации).
const CURSOR_SLACK: i32 = 4;
/// Столько своя мышь помнит, где оставила курсор: он там же, значит, хозяин её не трогал.
const LEFT_HERE: Duration = Duration::from_secs(4);
/// Один щелчок колеса (`WHEEL_DELTA`).
const WHEEL_NOTCH: i32 = 120;
/// Пауза между щелчками колеса и между половинами двойного щелчка, мс.
const NOTCH_MS: u64 = 25;
/// Сколько курсор стоит на месте до нажатия и после отпускания, мс. Программа, которая рисует себя
/// сама (игра, редактор, пульт), раз в кадр спрашивает, где курсор сейчас: приехал, нажал и уехал за
/// один её кадр для неё значит «не нажимал».
const AIM_MS: u64 = 45;
const LEAVE_MS: u64 = 80;
/// Сколько ждём, пока с листа уйдёт уведомление: Windows держит его пять секунд.
const COVER_WAIT: Duration = Duration::from_secs(7);

/// Мышь Альфреда для одного сеанса рисования.
#[allow(clippy::struct_excessive_bools)] // независимые признаки одного движения
pub(crate) struct Mouse<'a> {
    /// Окно, которое обязано оставаться впереди.
    window: WindowRef,
    /// Отменён ли ход: ждать, пока лист освободится, после «стоп» нельзя.
    cancelled: &'a dyn Fn() -> bool,
    /// Слежение за хозяином на время рисования, если его не ведёт урок. Свои клавиши, нажатия
    /// кнопок и вывод окна вперёд идут мимо мыши, и отличить их от его руки умеет только оно.
    _watch: Option<crate::owner::OwnerWatch>,
    /// Где должен стоять курсор после нашей последней порции.
    at: Option<(i32, i32)>,
    down: bool,
    /// Программа уже получила нажатие или поворот колеса.
    begun: bool,
    /// Поверх листа легло чужое окно: дальше мышь туда не идёт.
    covered: bool,
    /// Куда класть снимки холста на трети работы (для проверки живописи), если нужно.
    shots: Option<std::path::PathBuf>,
    /// Нажимать правой кнопкой, а не левой.
    right: bool,
    /// Свои меню и списки поверх окна дела: на листе рисунка их нет, а свободной мыши туда можно.
    over: Vec<u64>,
}

impl<'a> Mouse<'a> {
    pub(crate) fn new(window: WindowRef, cancelled: &'a dyn Fn() -> bool) -> Self {
        Self {
            window,
            cancelled,
            _watch: (!crate::owner::watching()).then(crate::owner::watch_owner),
            at: None,
            down: false,
            begun: false,
            covered: false,
            shots: None,
            right: false,
            over: Vec::new(),
        }
    }

    /// Наверху ли в точке окно дела или его же меню. В личном окне Альфреда мышь ведёт только хозяин.
    fn on_top(&self, p: ScreenPt) -> bool {
        let root = root_at(p);
        (root == self.window.handle || self.over.contains(&root)) && !is_private(root)
    }

    /// Снимать холст на трети и две трети работы в `dir` (`paint_1of3.png`, `paint_2of3.png`).
    pub(crate) fn with_shots(mut self, dir: std::path::PathBuf) -> Self {
        self.shots = Some(dir);
        self
    }

    /// Наверху ли своё окно во всех точках. Подсказка программы и уведомление
    /// гаснут сами: их ждём, а не бросаем начатый рисунок.
    fn clear(&mut self, pts: &[ScreenPt]) -> bool {
        let until = Instant::now() + COVER_WAIT;
        let mut waited = false;
        loop {
            self.covered = !pts.iter().all(|p| self.on_top(*p));
            if !self.covered && !waited {
                return true;
            }
            // Пока ждали, многое могло измениться: проверяется и перед самым продолжением.
            if (self.cancelled)() || crate::owner_came() || foreground_root() != Some(self.window) {
                return false;
            }
            if !self.covered {
                return true;
            }
            if Instant::now() > until {
                return false;
            }
            waited = true;
            std::thread::sleep(Duration::from_millis(60));
        }
    }

    /// Почему мышь остановилась, для отчёта: только времена, места и имена файлов программ.
    pub(crate) fn why(&self) -> String {
        if let Some(sign) = crate::owner_sign() {
            return format!("ввод хозяина: {sign:?}");
        }
        let mut pt = POINT::default();
        // SAFETY: `pt` живёт на стеке до конца вызова.
        let known = unsafe { GetCursorPos(&raw mut pt) }.is_ok();
        let front = foreground_root().and_then(|w| super::exe_file(w.pid));
        format!(
            "слежение {}, курсор {:?}, ждали {:?}, впереди {}, лист закрыт чужим: {}",
            crate::owner::watching(),
            known.then_some((pt.x, pt.y)),
            self.at,
            front.as_deref().unwrap_or("неизвестно"),
            self.covered
        )
    }

    /// Нажатие и отпускание своей кнопки.
    const fn button(&self) -> (MOUSE_EVENT_FLAGS, MOUSE_EVENT_FLAGS) {
        if self.right {
            (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP)
        } else {
            (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP)
        }
    }

    /// Навести курсор на точку, ничего не нажимая.
    fn point_at(&mut self, p: ScreenPt) -> bool {
        self.clear(&[p])
            && self.send(
                &[Self::event(Some(p), MOUSE_EVENT_FLAGS(0))],
                Some(p),
                false,
            )
    }

    /// Один щелчок колеса под курсором.
    fn wheel(&mut self, side: bool, forward: bool) -> bool {
        let flags = if side {
            MOUSEEVENTF_HWHEEL
        } else {
            MOUSEEVENTF_WHEEL
        };
        let mut turn = Self::event(None, flags);
        let notch = if forward { WHEEL_NOTCH } else { -WHEEL_NOTCH };
        turn.Anonymous.mi.mouseData = notch.cast_unsigned();
        let sent = self.send(&[turn], None, false);
        self.begun |= sent;
        sent
    }

    /// Нормализация в 0..=65535 по виртуальному экрану.
    fn norm(x: i32, y: i32) -> (i32, i32) {
        // SAFETY: только чтение размеров экрана.
        let (vx, vy, vw, vh) = unsafe {
            (
                GetSystemMetrics(SM_XVIRTUALSCREEN),
                GetSystemMetrics(SM_YVIRTUALSCREEN),
                GetSystemMetrics(SM_CXVIRTUALSCREEN).max(2),
                GetSystemMetrics(SM_CYVIRTUALSCREEN).max(2),
            )
        };
        let f = |v: i32, origin: i32, size: i32| {
            let n = i64::from(v - origin).clamp(0, i64::from(size) - 1);
            i32::try_from((n * 65535 + i64::from(size - 1) / 2) / i64::from(size - 1)).unwrap_or(0)
        };
        (f(x, vx, vw), f(y, vy, vh))
    }

    fn event(p: Option<ScreenPt>, flags: MOUSE_EVENT_FLAGS) -> INPUT {
        let (dx, dy) = p.map_or((0, 0), |p| Self::norm(p.x, p.y));
        let pos = if p.is_some() {
            MOUSEEVENTF_ABSOLUTE.0 | MOUSEEVENTF_VIRTUALDESK.0 | MOUSEEVENTF_MOVE.0
        } else {
            0
        };
        INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx,
                    dy,
                    mouseData: 0,
                    dwFlags: MOUSE_EVENT_FLAGS(flags.0 | pos),
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }

    /// Отправить события и запомнить место курсора как «наше».
    fn send(&mut self, events: &[INPUT], at: Option<ScreenPt>, lift: bool) -> bool {
        let Ok(size) = i32::try_from(size_of::<INPUT>()) else {
            return false;
        };
        // SAFETY: `events` — живой срез корректно заполненных мышиных `INPUT`, `size` равен
        // размеру `INPUT`; система только читает массив на время вызова.
        let post = || unsafe { SendInput(events, size) };
        // Отпускание кнопки уходит всегда, даже если хозяин уже вернулся.
        let sent = if lift {
            crate::owner::own_release(post)
        } else {
            match crate::owner::own_input(post) {
                Ok(sent) => sent,
                Err(_) => return false,
            }
        };
        if let Some(p) = at {
            self.at = Some((p.x, p.y));
        }
        usize::try_from(sent).ok() == Some(events.len())
    }
}

/// Верхнее окно в этой точке: поверх листа могло лечь уведомление или чужое окно.
fn root_at(p: ScreenPt) -> u64 {
    use ::windows::Win32::UI::WindowsAndMessaging::{GA_ROOT, GetAncestor, WindowFromPoint};
    // SAFETY: оба вызова только спрашивают систему; пустой дескриптор для них допустим.
    let root = unsafe { GetAncestor(WindowFromPoint(POINT { x: p.x, y: p.y }), GA_ROOT) };
    super::windows::hwnd_to_u64(root)
}

/// Не ведёт ли хозяин мышь прямо сейчас: до своего движения курсор обязан стоять.
fn hand_still() -> bool {
    let before = super::cursor_at();
    std::thread::sleep(STILL);
    before.is_some() && before == super::cursor_at()
}

/// Одно движение с нажатой кнопкой по листу окна; курсор потом возвращается, если мышь не у
/// хозяина. В ошибке второе: успела ли программа получить нажатие.
pub(crate) fn drag(
    window: WindowRef,
    path: &[(i32, i32)],
    cancelled: &dyn Fn() -> bool,
) -> Result<(), (Stop, bool)> {
    let path: Vec<ScreenPt> = path.iter().map(|&(x, y)| ScreenPt { x, y }).collect();
    let mut mouse = Mouse::new(window, cancelled);
    let mut home = POINT::default();
    // SAFETY: `home` живёт на стеке до конца вызова.
    let known = unsafe { GetCursorPos(&raw mut home) }.is_ok();
    if !hand_still() {
        return Err((Stop::Owner, false));
    }
    if foreground_root() != Some(window) || !path.iter().all(|p| mouse.on_top(*p)) {
        return Err((Stop::Focus, false));
    }
    let out = alfred_draw::drag::drag(&path, &mut mouse, cancelled);
    if known && mouse.at.is_some() && out != Err(Stop::Owner) {
        let home = ScreenPt {
            x: home.x,
            y: home.y,
        };
        mouse.send(
            &[Mouse::event(Some(home), MOUSE_EVENT_FLAGS(0))],
            Some(home),
            false,
        );
    }
    out.map_err(|why| (why, mouse.begun))
}

/// Где и когда свободная мышь оставила курсор.
static LEFT: std::sync::Mutex<Option<((i32, i32), Instant)>> = std::sync::Mutex::new(None);

/// Курсор стоит там, где его только что оставили мы: ждать, не ведёт ли мышь хозяин, незачем.
/// Иначе десять мазков подряд стояли бы полторы секунды.
fn as_we_left_it() -> bool {
    let left = LEFT.lock().ok().and_then(|l| *l);
    left.is_some_and(|(at, when)| {
        when.elapsed() < LEFT_HERE && super::cursor_at() == Some(at) && !crate::owner_came()
    })
}

/// Свободная мышь: щелчок, двойной, правая, протяжка, наведение, колесо. Хозяин, «стоп», чужое окно
/// в точке останавливают её так же, как рисование; кнопка и клавиши отпускаются всегда.
pub(crate) fn work(
    window: WindowRef,
    job: &alfred_desktop::MouseJob<'_>,
    cancelled: &dyn Fn() -> bool,
) -> Result<(), (Stop, bool)> {
    use alfred_domain::MouseDo;
    let path: Vec<ScreenPt> = job.path.iter().map(|&(x, y)| ScreenPt { x, y }).collect();
    let Some(&first) = path.first() else {
        return Ok(());
    };
    let mut mouse = Mouse::new(window, cancelled);
    mouse.right = job.act == MouseDo::Right;
    let over = super::windows::windows_over(window.handle);
    mouse.over = over.into_iter().map(|w| w.handle).collect();
    let home = super::cursor_at();
    if !as_we_left_it() && !hand_still() {
        return Err((Stop::Owner, false));
    }
    if foreground_root() != Some(window) || !path.iter().all(|p| mouse.on_top(*p)) {
        return Err((Stop::Focus, false));
    }
    if !mouse.point_at(first) {
        return Err((mouse.interrupted().unwrap_or(Stop::Io), false));
    }
    mouse.pause_ms(AIM_MS);
    // Клавиши зажимаются уже над местом: по дороге туда программа могла бы понять их по-своему.
    let keys = Keys::hold(job.held).map_err(|why| (why, false))?;
    let out = match job.act {
        MouseDo::Click | MouseDo::Right => alfred_draw::drag::drag(&[first], &mut mouse, cancelled),
        MouseDo::Double => {
            let first_half = alfred_draw::drag::drag(&[first], &mut mouse, cancelled);
            mouse.pause_ms(NOTCH_MS);
            first_half.and_then(|()| alfred_draw::drag::drag(&[first], &mut mouse, cancelled))
        }
        MouseDo::Drag => alfred_draw::drag::drag(&path, &mut mouse, cancelled),
        MouseDo::Hover => Ok(()),
        MouseDo::Wheel(n) => turned(&mut mouse, n, false),
        MouseDo::Sideways(n) => turned(&mut mouse, n, true),
    };
    if out.is_ok() {
        mouse.pause_ms(LEAVE_MS);
    }
    // Не раньше паузы: программа, которая спрашивает о клавишах раз в кадр, иначе их не застанет.
    drop(keys);
    // Наведённый курсор остаётся: от него открываются подсказки и подменю.
    if let Some((x, y)) = home
        && mouse.at.is_some()
        && out != Err(Stop::Owner)
        && job.act != MouseDo::Hover
    {
        let home = ScreenPt { x, y };
        mouse.send(
            &[Mouse::event(Some(home), MOUSE_EVENT_FLAGS(0))],
            Some(home),
            false,
        );
    }
    if let Ok(mut left) = LEFT.lock() {
        *left = super::cursor_at().map(|at| (at, Instant::now()));
    }
    out.map_err(|why| (why, mouse.begun))
}

/// Повернуть колесо `n` раз там, где стоит курсор.
fn turned(mouse: &mut Mouse<'_>, n: i8, side: bool) -> Result<(), Stop> {
    for _ in 0..n.unsigned_abs() {
        mouse.pause_ms(NOTCH_MS);
        if let Some(stop) = mouse.interrupted() {
            return Err(stop);
        }
        if !mouse.wheel(side, n > 0) {
            return Err(mouse.interrupted().unwrap_or(Stop::Io));
        }
    }
    Ok(())
}

/// Зажатые на время работы клавиши. Отпускаются при любом выходе: залипший `Ctrl` хуже ошибки.
struct Keys(Vec<u16>);

impl Keys {
    fn hold(held: alfred_domain::Held) -> Result<Self, Stop> {
        const SHIFT: u16 = 0x10;
        const CTRL: u16 = 0x11;
        const ALT: u16 = 0x12;
        let down: Vec<u16> = [(held.ctrl, CTRL), (held.shift, SHIFT), (held.alt, ALT)]
            .into_iter()
            .filter_map(|(on, key)| on.then_some(key))
            .collect();
        let keys = Self(down);
        if !keys.0.is_empty() && super::windows::hold_keys(&keys.0, true).is_err() {
            return Err(Stop::Io);
        }
        Ok(keys)
    }
}

impl Drop for Keys {
    fn drop(&mut self) {
        if !self.0.is_empty() {
            let _ = super::windows::hold_keys(&self.0, false);
        }
    }
}

impl DrawIo for Mouse<'_> {
    fn press(&mut self, p: ScreenPt) -> bool {
        if !self.clear(&[p]) {
            return false;
        }
        if !self.send(
            &[Self::event(Some(p), MOUSE_EVENT_FLAGS(0))],
            Some(p),
            false,
        ) {
            return false;
        }
        // Paint должен увидеть курсор на месте до нажатия.
        std::thread::sleep(Duration::from_millis(3));
        self.down = self.send(&[Self::event(Some(p), self.button().0)], Some(p), false);
        self.begun |= self.down;
        self.down
    }

    fn drag(&mut self, pts: &[ScreenPt]) -> bool {
        if !self.clear(pts) {
            return false;
        }
        let events: Vec<INPUT> = pts
            .iter()
            .map(|p| Self::event(Some(*p), MOUSEEVENTF_MOVE_NOCOALESCE))
            .collect();
        self.send(&events, pts.last().copied(), false)
    }

    fn release(&mut self) {
        if self.down {
            let at = self.at.map(|(x, y)| ScreenPt { x, y });
            self.send(&[Self::event(at, self.button().1)], at, true);
            self.down = false;
        }
    }

    fn interrupted(&mut self) -> Option<Stop> {
        // Слежение кончилось раньше мыши: не знаем, чей ввод, значит, хозяина.
        if !crate::owner::watching() || crate::owner_came() {
            return Some(Stop::Owner);
        }
        if let Some((x, y)) = self.at {
            let mut pt = POINT::default();
            // SAFETY: `pt` живёт на стеке до конца вызова.
            if unsafe { GetCursorPos(&raw mut pt) }.is_ok()
                && ((pt.x - x).abs() > CURSOR_SLACK || (pt.y - y).abs() > CURSOR_SLACK)
            {
                return Some(Stop::Owner);
            }
        }
        if (self.cancelled)() {
            return Some(Stop::Cancelled);
        }
        (self.covered || foreground_root() != Some(self.window)).then_some(Stop::Focus)
    }

    fn pause_ms(&mut self, ms: u64) {
        std::thread::sleep(Duration::from_millis(ms));
    }

    fn responsive(&mut self) -> Option<u64> {
        // Общая проверка ответа окна (пустое сообщение с ограничением и признак зависания).
        let r = crate::responsive::responds(self.window.handle, crate::responsive::PROBE_MS);
        (!r.hung).then_some(r.latency_ms)
    }

    fn stroke_done(&mut self, canvas: CanvasRect, done: usize, total: usize) {
        crate::responsive::STEP.store(done, std::sync::atomic::Ordering::Relaxed);
        let Some(dir) = self.shots.clone() else {
            return;
        };
        let part = [(total / 3, 1), (2 * total / 3, 2)]
            .into_iter()
            .find(|&(at, _)| at > 0 && at == done)
            .map(|(_, n)| n);
        if let Some(n) = part
            && let Some(png) = self.grab(canvas).and_then(|b| b.png())
        {
            let _ = std::fs::write(dir.join(format!("paint_{n}of3.png")), png);
        }
    }
}

impl Screen for Mouse<'_> {
    fn pixel(&mut self, x: i32, y: i32) -> Option<Rgb> {
        // Точка берётся с самого экрана, а сверху могло лежать личное окно Альфреда.
        if private_at(x, y) {
            return None;
        }
        // SAFETY: контекст всего экрана берётся и освобождается здесь же; `GetPixel` вне
        // экрана возвращает `CLR_INVALID` (0xFFFF_FFFF), его отсекаем.
        unsafe {
            let dc = GetDC(None);
            if dc.is_invalid() {
                return None;
            }
            let c = GetPixel(dc, x, y).0;
            ReleaseDC(None, dc);
            (c != 0xFFFF_FFFF).then_some(Rgb(
                (c & 0xFF) as u8,
                ((c >> 8) & 0xFF) as u8,
                ((c >> 16) & 0xFF) as u8,
            ))
        }
    }

    fn window_rect(&mut self, window: WindowRef) -> Option<CanvasRect> {
        let mut r = RECT::default();
        let hwnd = HWND(usize::try_from(window.handle).ok()? as *mut core::ffi::c_void);
        // SAFETY: `r` живёт на стеке; для мёртвого окна вызов вернёт ошибку.
        unsafe { GetWindowRect(hwnd, &raw mut r) }.ok()?;
        Some(CanvasRect {
            left: r.left,
            top: r.top,
            right: r.right,
            bottom: r.bottom,
        })
    }

    fn foreground(&mut self) -> Option<WindowRef> {
        foreground_root()
    }

    fn grab(&mut self, canvas: CanvasRect) -> Option<alfred_draw::Bitmap> {
        let (bgrx, w, h) = super::capture::window_bgrx(self.window.handle)?;
        let origin = self.window_rect(self.window)?;
        let (w, h) = (usize::try_from(w).ok()?, usize::try_from(h).ok()?);
        let (cw, ch) = (
            usize::try_from(canvas.width()).ok()?,
            usize::try_from(canvas.height()).ok()?,
        );
        let (ox, oy) = (
            usize::try_from(canvas.left - origin.left).ok()?,
            usize::try_from(canvas.top - origin.top).ok()?,
        );
        if ox + cw > w || oy + ch > h || bgrx.len() < w * h * 4 {
            return None;
        }
        let mut px = Vec::with_capacity(cw * ch);
        for y in oy..oy + ch {
            for x in ox..ox + cw {
                let i = (y * w + x) * 4;
                px.push(Rgb(bgrx[i + 2], bgrx[i + 1], bgrx[i]));
            }
        }
        Some(alfred_draw::Bitmap { w: cw, h: ch, px })
    }
}

/// Буфер обмена. Открывается на каждый вызов и тут же закрывается.
pub(crate) struct Clipboard;

/// Окно-владелец буфера: без владельца `SetClipboardData` после `EmptyClipboard` отказывает.
struct Owner(HWND);

impl Owner {
    fn new() -> Option<Self> {
        // SAFETY: создаётся невидимое окно встроенного класса `STATIC`, только сообщения.
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                PCWSTR::null(),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                None,
                None,
            )
        }
        .ok()?;
        Some(Self(hwnd))
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        // SAFETY: окно создано в `new` этим же потоком и уничтожается один раз.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

/// Открытый буфер; закрывается при выходе из области видимости.
struct Open;

impl Open {
    fn new(owner: HWND) -> Option<Self> {
        for _ in 0..10 {
            // SAFETY: `owner` — живое окно этого потока.
            if unsafe { OpenClipboard(Some(owner)) }.is_ok() {
                return Some(Self);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        None
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: буфер открыт этим потоком в `new`.
        let _ = unsafe { CloseClipboard() };
    }
}

/// UTF-16 с завершающим нулём в глобальной памяти для буфера обмена.
fn global_wide(text: &str) -> Option<HGLOBAL> {
    let units: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    let bytes = units.len() * 2;
    // SAFETY: память выделяется и заполняется здесь; блокировка снимается до передачи системе.
    unsafe {
        let h = GlobalAlloc(GMEM_MOVEABLE, bytes).ok()?;
        let p = GlobalLock(h).cast::<u16>();
        if p.is_null() {
            // Блокировка не далась: память ещё наша, отдаём её системе обратно.
            let _ = GlobalFree(Some(h));
            return None;
        }
        std::ptr::copy_nonoverlapping(units.as_ptr(), p, units.len());
        let _ = GlobalUnlock(h);
        Some(h)
    }
}

/// Байты в глобальной памяти для буфера обмена.
fn global_bytes(data: &[u8]) -> Option<HGLOBAL> {
    // SAFETY: выделяется ровно `data.len()` байт, столько же копируется; блокировка снимается
    // до передачи системе.
    unsafe {
        let h = GlobalAlloc(GMEM_MOVEABLE, data.len()).ok()?;
        let p = GlobalLock(h).cast::<u8>();
        if p.is_null() {
            let _ = GlobalFree(Some(h));
            return None;
        }
        std::ptr::copy_nonoverlapping(data.as_ptr(), p, data.len());
        let _ = GlobalUnlock(h);
        Some(h)
    }
}

/// Кладёт в буфер; память после успеха принадлежит системе.
fn put(format: u32, mem: Option<HGLOBAL>) -> bool {
    let Some(h) = mem else { return false };
    // SAFETY: буфер открыт вызывающим; при успехе `h` переходит системе, при отказе память
    // осталась нашей и освобождается здесь.
    unsafe {
        if SetClipboardData(format, Some(HANDLE(h.0))).is_ok() {
            true
        } else {
            let _ = GlobalFree(Some(h));
            false
        }
    }
}

/// `CF_UNICODETEXT`.
const CF_UNICODETEXT: u32 = 13;
/// `CF_DIBV5`.
const CF_DIBV5: u32 = 17;

/// Положить в зарегистрированный формат.
fn put_named(name: PCWSTR, data: &[u8]) -> bool {
    // SAFETY: имя — нуль-терминированный литерал вызывающего.
    let format = unsafe { RegisterClipboardFormatW(name) };
    format != 0 && put(format, global_bytes(data))
}

impl Clip for Clipboard {
    fn get_text(&mut self) -> Option<String> {
        let owner = Owner::new()?;
        let _open = Open::new(owner.0)?;
        // SAFETY: буфер открыт; блокировка снимается до выхода, данные копируются.
        unsafe {
            let h = GetClipboardData(CF_UNICODETEXT).ok()?;
            let g = HGLOBAL(h.0);
            let cap = GlobalSize(g) / 2;
            let p = GlobalLock(g).cast::<u16>();
            if p.is_null() {
                return None;
            }
            let all = std::slice::from_raw_parts(p, cap);
            let end = all.iter().position(|&c| c == 0).unwrap_or(cap);
            let text = String::from_utf16_lossy(&all[..end]);
            let _ = GlobalUnlock(g);
            Some(text)
        }
    }

    fn set(&mut self, content: &Content<'_>) -> bool {
        let Some(owner) = Owner::new() else {
            return false;
        };
        let Some(_open) = Open::new(owner.0) else {
            return false;
        };
        // SAFETY: буфер открыт нами.
        if unsafe { EmptyClipboard() }.is_err() {
            return false;
        }
        let mut any = false;
        if let Some(svg) = content.svg {
            let mut bytes = svg.as_bytes().to_vec();
            bytes.push(0);
            any |= put_named(w!("image/svg+xml"), &bytes);
        }
        if let Some(image) = content.image {
            any |= put_named(w!("PNG"), &image.png);
            any |= put(CF_DIBV5, global_bytes(&image.dibv5()));
        }
        if let Some(text) = content.text {
            any |= put(CF_UNICODETEXT, global_wide(text));
        }
        any
    }

    fn sequence(&mut self) -> Option<u32> {
        // SAFETY: вызов без параметров, буфер открывать не нужно.
        Some(unsafe { GetClipboardSequenceNumber() })
    }

    fn set_text(&mut self, text: &str) -> bool {
        let Some(owner) = Owner::new() else {
            return false;
        };
        let Some(_open) = Open::new(owner.0) else {
            return false;
        };
        // SAFETY: буфер открыт нами.
        unsafe { EmptyClipboard() }.is_ok() && put(CF_UNICODETEXT, global_wide(text))
    }
}
