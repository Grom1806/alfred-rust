//! Состояние окна и мягкие команды ему: закрыть, свернуть, развернуть.

use ::windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use ::windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use ::windows::Win32::UI::WindowsAndMessaging::{
    GA_ROOT, GW_OWNER, GetAncestor, GetPropW, GetWindow, GetWindowRect, IsIconic, IsWindow,
    IsWindowVisible, IsZoomed, PostMessageW, SHOW_WINDOW_CMD, SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE,
    ShowWindowAsync, WM_CLOSE, WindowFromPoint,
};
use ::windows::core::{PCWSTR, w};

use super::{front_window, hwnd_to_u64, u64_to_hwnd};

/// Метка личного окна Альфреда. Ставит её другой процесс, `alfred-panes` (`PRIVATE` в его
/// `sys/window.rs`): имена обязаны совпадать, иначе запрет молча пропадёт.
const PRIVATE: PCWSTR = w!("AlfredPrivate");
/// Дальше по владельцам не идём: у настоящих окон их один или два.
const OWNERS: usize = 8;

/// Личное окно самого Альфреда: код входа из почты или данные хозяина. Мозг не видит его ни при
/// каком доступе, и руки в нём не нажимают. Дочернее окно и временный слой поверх узнаются по
/// корневому окну и владельцам.
pub(crate) fn is_private(handle: u64) -> bool {
    let mut at = u64_to_hwnd(handle);
    for _ in 0..OWNERS {
        // SAFETY: только чтение, дескриптор любой; у исчезнувшего окна нет ни корня, ни владельца.
        let (root, owner) = unsafe {
            let root = GetAncestor(at, GA_ROOT);
            (root, GetWindow(root, GW_OWNER))
        };
        if marked(at) || marked(root) {
            return true;
        }
        let Ok(owner) = owner else {
            return false;
        };
        at = owner;
    }
    false
}

fn marked(hwnd: HWND) -> bool {
    // SAFETY: только чтение, дескриптор любой, имя живёт всю программу.
    !unsafe { GetPropW(hwnd, PRIVATE) }.0.is_null()
}

/// Личное ли окно сейчас берёт клавиши.
pub(crate) fn private_in_front() -> bool {
    is_private(front_window())
}

/// Личное ли окно лежит сверху в этой точке экрана.
pub(crate) fn private_at(x: i32, y: i32) -> bool {
    // SAFETY: точка любая, вызов только читает.
    is_private(hwnd_to_u64(unsafe { WindowFromPoint(POINT { x, y }) }))
}

/// Окно ещё существует?
pub(crate) fn is_window(handle: u64) -> bool {
    // SAFETY: `IsWindow` безопасна для любого значения дескриптора.
    unsafe { IsWindow(Some(u64_to_hwnd(handle))).as_bool() }
}

/// Окно видимо?
pub(crate) fn is_visible(handle: u64) -> bool {
    // SAFETY: `IsWindowVisible` безопасна для любого значения дескриптора.
    unsafe { IsWindowVisible(u64_to_hwnd(handle)).as_bool() }
}

/// Окно свёрнуто?
pub(crate) fn is_iconic(handle: u64) -> bool {
    // SAFETY: `IsIconic` безопасна для любого значения дескриптора.
    unsafe { IsIconic(u64_to_hwnd(handle)).as_bool() }
}

/// Окно развёрнуто на весь экран?
pub(crate) fn is_zoomed(handle: u64) -> bool {
    // SAFETY: `IsZoomed` безопасна для любого значения дескриптора.
    unsafe { IsZoomed(u64_to_hwnd(handle)).as_bool() }
}

/// Послать окну просьбу закрыться (`WM_CLOSE`) и не ждать. `false` — система отказала.
///
/// Только очередь сообщений окна: процесс не завершается, программа сама решает, закрыться ли
/// (может показать «Сохранить изменения?»). Зависшая программа не повесит и нас: `PostMessageW`
/// не блокируется.
pub(crate) fn post_close(handle: u64) -> bool {
    // SAFETY: `PostMessageW` безопасна для любого дескриптора; параметры сообщения нулевые.
    unsafe { PostMessageW(Some(u64_to_hwnd(handle)), WM_CLOSE, WPARAM(0), LPARAM(0)) }.is_ok()
}

/// Какое состояние окну задать через [`show`].
#[derive(Clone, Copy)]
pub(crate) enum Show {
    Minimize,
    Maximize,
    Restore,
}

/// Послать окну команду показа без ожидания (`ShowWindowAsync`). `false` — не принята.
///
/// Асинхронный вариант выбран нарочно: обычный `ShowWindow` ждёт ответа потока окна и повесил
/// бы ход, если программа зависла. Результат проверяется потом повторным наблюдением.
pub(crate) fn show(handle: u64, how: Show) -> bool {
    let cmd: SHOW_WINDOW_CMD = match how {
        Show::Minimize => SW_MINIMIZE,
        Show::Maximize => SW_MAXIMIZE,
        Show::Restore => SW_RESTORE,
    };
    // SAFETY: `ShowWindowAsync` безопасна для любого значения дескриптора.
    unsafe { ShowWindowAsync(u64_to_hwnd(handle), cmd).as_bool() }
}

/// Закрывает ли окно весь монитор, на котором оно стоит, и не развёрнуто ли оно обычным
/// способом. Так выглядят игры и полноэкранное видео: окно без рамки на весь экран.
/// Развёрнутое обычное окно не закрывает панель задач, поэтому сюда не попадает.
pub(crate) fn is_fullscreen(handle: u64) -> bool {
    let hwnd = u64_to_hwnd(handle);
    if is_zoomed(handle) {
        return false;
    }
    let mut rect = RECT::default();
    // SAFETY: `rect` живёт на стеке; для несуществующего окна вызов вернёт ошибку.
    if unsafe { GetWindowRect(hwnd, &raw mut rect) }.is_err() {
        return false;
    }
    // SAFETY: только чтение; `MONITOR_DEFAULTTONEAREST` всегда даёт монитор.
    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFO {
        cbSize: u32::try_from(size_of::<MONITORINFO>()).unwrap_or(0),
        ..MONITORINFO::default()
    };
    // SAFETY: `info` заполнен по контракту (`cbSize`), живёт до конца вызова.
    if !unsafe { GetMonitorInfoW(monitor, &raw mut info) }.as_bool() {
        return false;
    }
    let m = info.rcMonitor;
    rect.left <= m.left && rect.top <= m.top && rect.right >= m.right && rect.bottom >= m.bottom
}
