//! Окна материи: прозрачное во весь экран, сквозь которое проходит мышь, и невидимая «ладонь»
//! ровно по форме того, что можно нажать.

use std::cell::RefCell;
use std::mem::size_of;
use std::sync::Arc;
use std::time::Duration;

use windows::Win32::Foundation::{
    COLORREF, CloseHandle, HANDLE, HWND, LPARAM, LRESULT, POINT, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, CombineRgn, CreateRectRgn, DeleteObject, RGN_OR, SetWindowRgn,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::Input::{
    GetCurrentInputMessageSource, IMDT_MOUSE, IMDT_TOUCHPAD, IMO_HARDWARE, INPUT_MESSAGE_SOURCE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetCursorPos,
    GetMessageExtraInfo, HWND_TOPMOST, IDC_ARROW, LWA_ALPHA, LoadCursorW, MA_NOACTIVATE, MSG,
    MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW, QS_ALLINPUT,
    RegisterClassExW, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_SHOWWINDOW, SetLayeredWindowAttributes, SetPropW, SetWindowPos, ShowWindow,
    WINDOW_EX_STYLE, WINDOW_STYLE, WM_CLOSE, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_QUIT, WM_RBUTTONDOWN, WNDCLASSEXW,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP, WindowFromPoint,
};
use windows::core::{PCWSTR, w};

use super::desk::Screen;
use super::{Result, What};
use crate::form::Rect;

/// Что случилось с окнами. Места в точках всех экранов.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Event {
    /// Указатель прошёл над материей.
    Point([i32; 2]),
    /// По ней нажали левой кнопкой. `real`: настоящей мышью, а не программой.
    Press { at: [i32; 2], real: bool },
    /// Левую кнопку над ней отпустили.
    Release { at: [i32; 2], real: bool },
    /// По ней нажали правой кнопкой: хозяин просит убрать это.
    Dismiss,
    /// Экраны сменились: другой размер, масштаб или их число.
    Changed,
    /// Пора закончить: окно закрывает сама Windows.
    Close,
}

thread_local! {
    /// Окна и показ живут на одном потоке, поэтому события ждут здесь без замков.
    static EVENTS: RefCell<Vec<Event>> = const { RefCell::new(Vec::new()) };
}

const CLASS: PCWSTR = w!("AlfredMatter");

/// Окно, на котором рисует видеокарта.
pub(crate) struct Overlay {
    window: HWND,
    clear: bool,
}

impl Overlay {
    /// Прозрачный слой во весь экран или, для проб, обычное окно такого же размера.
    pub(crate) fn new(screen: &Screen, clear: bool) -> Result<Self> {
        let (style, extra) = if clear {
            // Без собственной картинки, поверх всех, без кнопки на панели и без клавиатуры.
            // Слой вместе с TRANSPARENT отдаёт мышь окнам других программ под ним.
            let extra = WS_EX_NOREDIRECTIONBITMAP
                | WS_EX_LAYERED
                | WS_EX_TRANSPARENT
                | WS_EX_NOACTIVATE
                | WS_EX_TOOLWINDOW
                | WS_EX_TOPMOST;
            (WS_POPUP, extra)
        } else {
            (WS_POPUP, WINDOW_EX_STYLE(0))
        };
        let size = screen.size.map(|side| side as i32);
        let window = create(style, extra, screen.at, size)?;
        if clear {
            // SAFETY: окно своё. Непрозрачность слоя полная: прозрачность задаёт сама картинка.
            unsafe {
                SetLayeredWindowAttributes(window, COLORREF(0), 255, LWA_ALPHA)
                    .what("прозрачное окно")?;
                // Окно во весь экран, но это не игра: панель задач не должна из-за него прятаться.
                let _ = SetPropW(
                    window,
                    w!("NonRudeHWND"),
                    Some(HANDLE(std::ptr::without_provenance_mut(1))),
                );
            }
        }
        Ok(Self { window, clear })
    }

    pub(crate) fn handle(&self) -> HWND {
        self.window
    }

    /// Показать, не отбирая клавиатуру.
    pub(crate) fn show(&self) {
        // SAFETY: окно своё и живо.
        let _ = unsafe { ShowWindow(self.window, SW_SHOWNOACTIVATE) };
    }

    /// Встать поверх и тех окон, которые тоже держатся сверху, но открылись позже.
    pub(crate) fn raise(&self) {
        if self.clear {
            let stays = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
            // SAFETY: окно своё и живо; место, размер и клавиатура остаются как были.
            let _ = unsafe { SetWindowPos(self.window, Some(HWND_TOPMOST), 0, 0, 0, 0, stays) };
        }
    }

    /// Спрятать: в покое поверх экрана не лежит ничего.
    pub(crate) fn hide(&self) {
        // SAFETY: окно своё и живо.
        let _ = unsafe { ShowWindow(self.window, SW_HIDE) };
    }

    /// Проверить на деле, что мышь проходит насквозь: спросить у Windows, какое окно лежит под
    /// несколькими точками экрана. Лучше не показаться вовсе, чем закрыть хозяину весь экран.
    pub(crate) fn lets_through(&self, screen: &Screen) -> bool {
        if !self.clear {
            return true;
        }
        let [width, height] = screen.size.map(|side| side as i32);
        (1..4).all(|part| {
            let spot = POINT {
                x: screen.at[0] + width * part / 4,
                y: screen.at[1] + height * part / 4,
            };
            // SAFETY: функция без условий, окна принадлежат Windows и только сравниваются.
            unsafe { WindowFromPoint(spot) != self.window }
        })
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        close(self.window);
    }
}

/// Невидимое окно, которое принимает нажатия вместо прозрачного.
pub(crate) struct Touch {
    window: HWND,
}

impl Touch {
    /// Пока ничего не закрывает.
    pub(crate) fn new() -> Result<Self> {
        // Без картинки и без слоя: на экране пусто, но для мыши окно настоящее.
        let extra = WS_EX_NOREDIRECTIONBITMAP | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST;
        let window = create(WS_POPUP, extra, [0, 0], [1, 1])?;
        Ok(Self { window })
    }

    /// Принимать нажатия только в этих прямоугольниках экрана. Пустой список: нигде.
    pub(crate) fn cover(&self, screen: &Screen, parts: &[Rect]) {
        let edges = |r: &Rect| {
            let px = |v: f32| (v * screen.scale).round() as i32;
            [px(r.x), px(r.y), px(r.x + r.w), px(r.y + r.h)]
        };
        let Some(whole) = parts.iter().map(edges).reduce(|a, b| {
            [
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[2].max(b[2]),
                a[3].max(b[3]),
            ]
        }) else {
            // SAFETY: окно своё и живо.
            let _ = unsafe { ShowWindow(self.window, SW_HIDE) };
            return;
        };
        // SAFETY: области создаются и удаляются здесь же; последнюю забирает само окно, поэтому
        // её удалять нельзя, если `SetWindowRgn` её принял.
        unsafe {
            let shape = CreateRectRgn(0, 0, 0, 0);
            for part in parts.iter().map(edges) {
                let part = CreateRectRgn(
                    part[0] - whole[0],
                    part[1] - whole[1],
                    part[2] - whole[0],
                    part[3] - whole[1],
                );
                CombineRgn(Some(shape), Some(shape), Some(part), RGN_OR);
                let _ = DeleteObject(part.into());
            }
            if SetWindowRgn(self.window, Some(shape), false) == 0 {
                let _ = DeleteObject(shape.into());
            }
            let _ = SetWindowPos(
                self.window,
                Some(HWND_TOPMOST),
                screen.at[0] + whole[0],
                screen.at[1] + whole[1],
                whole[2] - whole[0],
                whole[3] - whole[1],
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
    }
}

impl Drop for Touch {
    fn drop(&mut self) {
        close(self.window);
    }
}

/// Где указатель сейчас, в точках всех экранов.
pub(crate) fn cursor() -> Option<[i32; 2]> {
    let mut at = POINT::default();
    // SAFETY: `at` живёт до конца вызова. На экране блокировки ответа нет.
    unsafe { GetCursorPos(&raw mut at) }.ok()?;
    Some([at.x, at.y])
}

fn close(window: HWND) {
    // SAFETY: окно создано этим же потоком. Уже закрытое вернёт ошибку, она не важна.
    let _ = unsafe { DestroyWindow(window) };
}

fn create(
    style: WINDOW_STYLE,
    extra: WINDOW_EX_STYLE,
    at: [i32; 2],
    size: [i32; 2],
) -> Result<HWND> {
    // SAFETY: имена статические, описание класса живо до конца вызова. Повторная регистрация
    // вернёт ноль, и это не важно: класс уже есть.
    unsafe {
        let me = GetModuleHandleW(None).what("окно")?;
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(answer),
            hInstance: me.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: CLASS,
            ..WNDCLASSEXW::default()
        };
        RegisterClassExW(&raw const class);
        CreateWindowExW(
            extra,
            CLASS,
            w!("Материя"),
            style,
            at[0],
            at[1],
            size[0],
            size[1],
            None,
            None,
            Some(me.into()),
            None,
        )
    }
    .what("окно")
}

unsafe extern "system" fn answer(
    window: HWND,
    message: u32,
    wide: WPARAM,
    long: LPARAM,
) -> LRESULT {
    let tell = |event: Event| {
        // Обработчик может быть вызван изнутри самого себя; тогда список занят, и событие
        // указателя можно пропустить: следующее придёт через мгновение.
        EVENTS.with(|all| {
            if let Ok(mut all) = all.try_borrow_mut() {
                all.push(event);
            }
        });
        LRESULT(0)
    };
    let spot = || {
        let mut spot = POINT {
            x: i32::from(long.0 as i16),
            y: i32::from((long.0 >> 16) as i16),
        };
        // SAFETY: окно живо, пока идёт его обработчик.
        let _ = unsafe { ClientToScreen(window, &raw mut spot) };
        [spot.x, spot.y]
    };
    match message {
        WM_MOUSEMOVE => tell(Event::Point(spot())),
        WM_LBUTTONDOWN => {
            let real = is_real_mouse();
            if real {
                // Соскользнуть с кнопки и отпустить могут где угодно, и знать об этом нужно.
                // SAFETY: окно живо, пока идёт его обработчик.
                unsafe { SetCapture(window) };
            }
            tell(Event::Press { at: spot(), real })
        }
        WM_LBUTTONUP => {
            let real = is_real_mouse();
            // SAFETY: отпускает только то, что держит это же окно.
            let _ = unsafe { ReleaseCapture() };
            tell(Event::Release { at: spot(), real })
        }
        // Нажатие не должно уводить клавиатуру из программы хозяина.
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        // Клавиатуры у этих окон нет, поэтому убрать показ руками можно только мышью.
        WM_RBUTTONDOWN => tell(Event::Dismiss),
        WM_DISPLAYCHANGE | WM_DPICHANGED => tell(Event::Changed),
        WM_CLOSE => tell(Event::Close),
        // SAFETY: данные пришли от Windows и без изменений уходят в её обычный обработчик.
        _ => unsafe { DefWindowProcW(window, message, wide, long) },
    }
}

/// Пришло ли сообщение, которое сейчас разбирается, от настоящей мыши.
///
/// Источник называет сама Windows, программе его не подделать: у `SendInput` он «послано программой»,
/// у нарисованных касаний и пера другое устройство, а у `PostMessage` и `SendMessage` его нет.
fn is_real_mouse() -> bool {
    /// Этой меткой Windows отличает мышь от касаний и пера, которые она выдаёт за мышь.
    const TOUCHED: isize = 0xFF51_5700;
    // SAFETY: чтение метки разбираемого сообщения.
    let extra = unsafe { GetMessageExtraInfo() };
    let mut source = INPUT_MESSAGE_SOURCE::default();
    // SAFETY: `source` живёт до конца вызова.
    let known = unsafe { GetCurrentInputMessageSource(&raw mut source) }.is_ok();
    known
        && extra.0 & 0xFFFF_FF00 != TOUCHED
        && source.originId == IMO_HARDWARE
        && [IMDT_MOUSE, IMDT_TOUCHPAD].contains(&source.deviceType)
}

/// Звонок из другого потока: «готово, проснись».
#[derive(Clone)]
pub(crate) struct Bell(Arc<Handle>);

struct Handle(HANDLE);

// SAFETY: событием Windows можно пользоваться из любого потока, дескриптор закрывается один раз.
unsafe impl Send for Handle {}
// SAFETY: то же самое; `SetEvent` сам себе синхронизация.
unsafe impl Sync for Handle {}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: последний владелец закрывает свой дескриптор.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

impl Bell {
    /// Новый, ещё не звонивший.
    pub(crate) fn new() -> Result<Self> {
        // SAFETY: событие без имени, сбрасывается само после пробуждения.
        let event = unsafe { CreateEventW(None, false, false, None) }.what("звонок")?;
        Ok(Self(Arc::new(Handle(event))))
    }

    /// Разбудить.
    pub(crate) fn ring(&self) {
        // SAFETY: дескриптор жив, пока жив `self`.
        let _ = unsafe { SetEvent(self.0.0) };
    }
}

/// Спать, пока не позвонят, не придёт сообщение окну или не выйдет срок. Без срока спит сколько
/// угодно: ни таймеров, ни кадров в это время нет.
pub(crate) fn wait(bell: &Bell, limit: Option<Duration>) {
    let ms = limit.map_or(INFINITE, |limit| {
        limit.as_millis().min(u128::from(INFINITE - 1)) as u32
    });
    // SAFETY: дескриптор звонка жив, пока жив `bell`.
    unsafe {
        MsgWaitForMultipleObjectsEx(Some(&[bell.0.0]), ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
    }
}

/// Раздать окнам их сообщения и забрать то, что касается материи.
pub(crate) fn events() -> Vec<Event> {
    let mut message = MSG::default();
    // SAFETY: очередь своего потока, `message` живёт весь цикл.
    unsafe {
        while PeekMessageW(&raw mut message, None, 0, 0, PM_REMOVE).as_bool() {
            if message.message == WM_QUIT {
                return vec![Event::Close];
            }
            DispatchMessageW(&raw const message);
        }
    }
    EVENTS.with(RefCell::take)
}
