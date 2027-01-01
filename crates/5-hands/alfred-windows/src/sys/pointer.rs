//! Ввод в окно без мыши хозяина: сообщения окну и синтетическое перо или касание.
//!
//! Курсор хозяина не двигается ни одним из путей. Событие уходит только в окно, которое
//! вызывающий назвал своим, и только если точка на экране действительно принадлежит этому окну
//! (`WindowFromPoint`): закрытое чужим окном место не нажимается. Хуков, драйверов и внедрения
//! в чужой процесс здесь нет.

use std::thread::sleep;
use std::time::Duration;

use ::windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use ::windows::Win32::Graphics::Gdi::{
    ClientToScreen, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
    ScreenToClient,
};
use ::windows::Win32::UI::Controls::{
    CreateSyntheticPointerDevice, DestroySyntheticPointerDevice, HSYNTHETICPOINTERDEVICE,
    POINTER_FEEDBACK_NONE, POINTER_TYPE_INFO, POINTER_TYPE_INFO_0,
};
use ::windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
use ::windows::Win32::UI::Input::Pointer::{
    InjectSyntheticPointerInput, POINTER_FLAG_DOWN, POINTER_FLAG_INCONTACT, POINTER_FLAG_INRANGE,
    POINTER_FLAG_NEW, POINTER_FLAG_PRIMARY, POINTER_FLAG_UP, POINTER_FLAG_UPDATE, POINTER_FLAGS,
    POINTER_INFO, POINTER_PEN_INFO, POINTER_TOUCH_INFO,
};
use ::windows::Win32::UI::WindowsAndMessaging::{
    GA_ROOT, GetAncestor, GetCursorPos, GetForegroundWindow, IsChild, IsWindow, IsWindowVisible,
    MONITORINFOF_PRIMARY, POINTER_INPUT_TYPE, PT_PEN, PT_TOUCH, PostMessageW, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WindowFromPoint,
};

use super::bg_guard::{NoActivate, injection_point, recover, restore_front, uipi_blocked};
use super::windows::{hwnd_to_u64, is_private, u64_to_hwnd};

/// Сколько миллисекунд кадр касания живёт до следующего.
const FRAME_GAP: Duration = Duration::from_millis(10);
/// Нажатие кнопки мыши в `wParam` сообщений.
const MK_LBUTTON: usize = 1;

/// Почему событие не ушло.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PointerFail {
    /// Окна нет или оно скрыто.
    Gone,
    /// В точке другое окно: нажимать нельзя.
    Covered,
    /// Хозяин вернулся, свой ввод не посылается.
    Owner,
    /// Система отказала (старая Windows, нет прав).
    Refused,
    /// Окно повышенных прав, мы нет: ввод молча пропал бы.
    Uipi,
    /// Начало виртуального стола не (0,0): сдвиг координат вживую не проверен.
    Layout,
}

/// Состояние стола, которое нажатие не должно менять.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Snap {
    /// Курсор хозяина.
    pub(crate) cursor: (i32, i32),
    /// Окно впереди.
    pub(crate) front: u64,
    /// Нажатые клавиши (по номеру виртуальной клавиши). Какие именно, дальше не печатается.
    pub(crate) keys: [u64; 4],
}

/// Снять состояние стола.
pub(crate) fn snap() -> Snap {
    let mut p = POINT::default();
    // SAFETY: `p` живёт до конца вызова.
    let cursor = if unsafe { GetCursorPos(&raw mut p) }.is_ok() {
        (p.x, p.y)
    } else {
        (i32::MIN, i32::MIN)
    };
    // SAFETY: вызов без аргументов.
    let front = hwnd_to_u64(unsafe { GetForegroundWindow() });
    let mut keys = [0u64; 4];
    for vk in 8..=254i32 {
        // SAFETY: любое значение клавиши допустимо.
        let down = unsafe { GetAsyncKeyState(vk) } < 0;
        if down {
            // Номер не больше 254, индекс в пределах четырёх слов.
            let (word, bit) = ((vk / 64).unsigned_abs() as usize, vk % 64);
            keys[word] |= 1u64 << bit;
        }
    }
    Snap {
        cursor,
        front,
        keys,
    }
}

/// Сколько клавиш было нажато до и перестало быть нажатым после.
pub(crate) fn keys_lost(before: &Snap, after: &Snap) -> u32 {
    before
        .keys
        .iter()
        .zip(&after.keys)
        .map(|(b, a)| (b & !a).count_ones())
        .sum()
}

/// Окно `top` на основном экране (пробные окна держим на втором).
pub(crate) fn on_primary(top: u64) -> bool {
    let hwnd = u64_to_hwnd(top);
    // SAFETY: любой дескриптор допустим; структура заполнена по контракту.
    unsafe {
        let m = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: u32::try_from(size_of::<MONITORINFO>()).unwrap_or(0),
            ..MONITORINFO::default()
        };
        GetMonitorInfoW(m, &raw mut info).as_bool() && info.dwFlags & MONITORINFOF_PRIMARY != 0
    }
}

/// Точка клиентской области `top` в экранных координатах, если окно живо и видимо.
pub(crate) fn screen_point(top: HWND, cx: i32, cy: i32) -> Result<POINT, PointerFail> {
    // SAFETY: любой дескриптор допустим.
    unsafe {
        if !IsWindow(Some(top)).as_bool() || !IsWindowVisible(top).as_bool() {
            return Err(PointerFail::Gone);
        }
        let mut p = POINT { x: cx, y: cy };
        if !ClientToScreen(top, &raw mut p).as_bool() {
            return Err(PointerFail::Gone);
        }
        Ok(p)
    }
}

/// То же по числовому дескриптору.
pub(crate) fn screen_point_of(top: u64, cx: i32, cy: i32) -> Result<POINT, PointerFail> {
    screen_point(u64_to_hwnd(top), cx, cy)
}

/// Окно в точке экрана, если это `top` или его потомок. В личном окне Альфреда нажимает только
/// хозяин.
fn hit(top: HWND, p: POINT) -> Result<HWND, PointerFail> {
    // SAFETY: любые значения допустимы.
    unsafe {
        let at = WindowFromPoint(p);
        let own = at == top || IsChild(top, at).as_bool();
        if own && !is_private(hwnd_to_u64(at)) {
            Ok(at)
        } else {
            Err(PointerFail::Covered)
        }
    }
}

fn lparam(x: i32, y: i32) -> LPARAM {
    // Две 16-битные половины со знаком, как у `MAKELPARAM`.
    let packed = ((y.cast_unsigned() & 0xffff) << 16) | (x.cast_unsigned() & 0xffff);
    LPARAM(isize::try_from(packed).unwrap_or(0))
}

/// Путь 2: сообщения окну в координатах клиента. Курсор, окно впереди и клавиши не трогаются.
pub(crate) fn post_click(top: u64, cx: i32, cy: i32) -> Result<(), PointerFail> {
    if crate::owner::owner_came() {
        return Err(PointerFail::Owner);
    }
    let top = u64_to_hwnd(top);
    let screen = screen_point(top, cx, cy)?;
    post_at(top, screen)
}

/// То же в точке экрана для окна дела.
pub(crate) fn tap(top: u64, point: (i32, i32)) -> Result<(), PointerFail> {
    if crate::owner::owner_came() {
        return Err(PointerFail::Owner);
    }
    let at = POINT {
        x: point.0,
        y: point.1,
    };
    post_at(u64_to_hwnd(top), at)
}

fn post_at(top: HWND, screen: POINT) -> Result<(), PointerFail> {
    if uipi_blocked(top) {
        return Err(PointerFail::Uipi);
    }
    let target = hit(top, screen)?;
    let mut local = screen;
    // SAFETY: `local` живёт до конца вызова.
    if !unsafe { ScreenToClient(target, &raw mut local) }.as_bool() {
        return Err(PointerFail::Gone);
    }
    let lp = lparam(local.x, local.y);
    // SAFETY: сообщения без указателей.
    unsafe {
        PostMessageW(Some(target), WM_MOUSEMOVE, WPARAM(0), lp)
            .map_err(|_| PointerFail::Refused)?;
        PostMessageW(Some(target), WM_LBUTTONDOWN, WPARAM(MK_LBUTTON), lp)
            .map_err(|_| PointerFail::Refused)?;
        PostMessageW(Some(target), WM_LBUTTONUP, WPARAM(0), lp)
            .map_err(|_| PointerFail::Refused)?;
    }
    Ok(())
}

/// Синтетическое устройство: перо или касание. Живёт, пока жив объект.
#[derive(Debug)]
pub(crate) struct Synth {
    device: HSYNTHETICPOINTERDEVICE,
    kind: POINTER_INPUT_TYPE,
}

impl Synth {
    /// Создать устройство (Windows 10 1809 и новее).
    pub(crate) fn new(pen: bool) -> Result<Self, PointerFail> {
        // Флаг, оставшийся от упавшего прошлого запуска, снимается до новой работы.
        recover();
        let kind = if pen { PT_PEN } else { PT_TOUCH };
        // SAFETY: аргументы по контракту, дескриптор возвращается владельцу.
        let device = unsafe { CreateSyntheticPointerDevice(kind, 1, POINTER_FEEDBACK_NONE) }
            .map_err(|_| PointerFail::Refused)?;
        Ok(Self { device, kind })
    }

    fn frame(&self, flags: POINTER_FLAGS, p: POINT) -> POINTER_TYPE_INFO {
        let info = POINTER_INFO {
            pointerType: self.kind,
            pointerId: 0,
            pointerFlags: flags,
            ptPixelLocation: p,
            ..POINTER_INFO::default()
        };
        let body = if self.kind == PT_PEN {
            POINTER_TYPE_INFO_0 {
                penInfo: POINTER_PEN_INFO {
                    pointerInfo: info,
                    penMask: 1, // PEN_MASK_PRESSURE
                    pressure: 400,
                    ..POINTER_PEN_INFO::default()
                },
            }
        } else {
            POINTER_TYPE_INFO_0 {
                touchInfo: POINTER_TOUCH_INFO {
                    pointerInfo: info,
                    touchMask: 1 | 4, // контакт и нажим
                    rcContact: RECT {
                        left: p.x - 2,
                        top: p.y - 2,
                        right: p.x + 2,
                        bottom: p.y + 2,
                    },
                    pressure: 32,
                    ..POINTER_TOUCH_INFO::default()
                },
            }
        };
        POINTER_TYPE_INFO {
            r#type: self.kind,
            Anonymous: body,
        }
    }

    /// Отпустить без оглядки на хозяина: поднятое касание не должно остаться зажатым.
    fn release(&self, p: POINT) {
        // Отпускание шлётся и при необычной раскладке: без точки берём исходную.
        let (x, y) = injection_point(p.x, p.y).unwrap_or((p.x, p.y));
        let one = [self.frame(POINTER_FLAG_PRIMARY | POINTER_FLAG_UP, POINT { x, y })];
        // SAFETY: массив живёт до конца вызова, устройство наше.
        let _ =
            crate::owner::own_release(|| unsafe { InjectSyntheticPointerInput(self.device, &one) });
    }

    fn send(&self, flags: POINTER_FLAGS, p: POINT) -> Result<(), PointerFail> {
        let (x, y) = injection_point(p.x, p.y).ok_or(PointerFail::Layout)?;
        let one = [self.frame(flags, POINT { x, y })];
        // SAFETY: массив живёт до конца вызова, устройство наше.
        let sent =
            crate::owner::own_input(|| unsafe { InjectSyntheticPointerInput(self.device, &one) })
                .map_err(|_| PointerFail::Owner)?;
        sent.map_err(|_| PointerFail::Refused)
    }

    /// Путь 3: касание (`count` раз подряд одним устройством) в точке клиентской области `top`.
    /// Точка проверена `WindowFromPoint`, корнем окна под ней должно быть именно `top`. С
    /// `contain` окну на время касания ставится `WS_EX_NOACTIVATE`, а после касания прежнее окно
    /// впереди возвращается; ответ `true`, если впереди то же окно, что и до касания.
    pub(crate) fn tap(
        &self,
        top: u64,
        cx: i32,
        cy: i32,
        count: u32,
        contain: bool,
    ) -> Result<bool, PointerFail> {
        let top_h = u64_to_hwnd(top);
        let p = screen_point(top_h, cx, cy)?;
        if uipi_blocked(top_h) {
            return Err(PointerFail::Uipi);
        }
        let at = hit(top_h, p)?;
        // SAFETY: любые значения допустимы.
        if unsafe { GetAncestor(at, GA_ROOT) } != top_h && at != top_h {
            return Err(PointerFail::Covered);
        }
        // SAFETY: вызов без аргументов.
        let prev = hwnd_to_u64(unsafe { GetForegroundWindow() });
        let _guard = contain.then(|| NoActivate::arm(top_h));
        let down = POINTER_FLAG_NEW
            | POINTER_FLAG_INRANGE
            | POINTER_FLAG_INCONTACT
            | POINTER_FLAG_PRIMARY
            | POINTER_FLAG_DOWN;
        let held = POINTER_FLAG_INRANGE
            | POINTER_FLAG_INCONTACT
            | POINTER_FLAG_PRIMARY
            | POINTER_FLAG_UPDATE;
        for _ in 0..count.clamp(1, 3) {
            self.send(down, p)?;
            sleep(FRAME_GAP);
            // С этого места касание зажато: при любой ошибке отпускаем всегда.
            if let Err(e) = self.send(held, p) {
                self.release(p);
                return Err(e);
            }
            sleep(FRAME_GAP);
            if let Err(e) = self.send(POINTER_FLAG_PRIMARY | POINTER_FLAG_UP, p) {
                self.release(p);
                return Err(e);
            }
        }
        if contain {
            Ok(restore_front(prev, top))
        } else {
            // SAFETY: вызов без аргументов.
            Ok(hwnd_to_u64(unsafe { GetForegroundWindow() }) == prev)
        }
    }
}

impl Drop for Synth {
    fn drop(&mut self) {
        // SAFETY: устройство создано нами и ещё не уничтожено.
        unsafe { DestroySyntheticPointerDevice(self.device) };
    }
}
