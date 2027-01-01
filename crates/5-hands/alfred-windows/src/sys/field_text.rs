//! Текст редактора, который не отдаёт его через UI Automation: обычное сообщение окну с пределом
//! времени и длины. Ничего не пишет.

use ::windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use ::windows::Win32::UI::WindowsAndMessaging::{
    SEND_MESSAGE_TIMEOUT_FLAGS, SMTO_ABORTIFHUNG, SMTO_BLOCK, SendMessageTimeoutW, WM_GETTEXT,
    WM_GETTEXTLENGTH,
};

/// Длиннее этого не читаем: старые поля отдают таким сообщением не больше 64 тысяч знаков.
const MAX_CHARS: usize = 60_000;
/// Предел на одно сообщение, мс.
const WAIT_MS: u32 = 300;

fn send(hwnd: HWND, message: u32, w: usize, l: isize) -> Option<usize> {
    let flags = SEND_MESSAGE_TIMEOUT_FLAGS(SMTO_ABORTIFHUNG.0 | SMTO_BLOCK.0);
    let mut result = 0usize;
    // SAFETY: любое значение дескриптора безопасно; буфер из `l` держит вызывающий до конца
    // вызова, а текст между процессами переносит сама система.
    let answered = unsafe {
        SendMessageTimeoutW(
            hwnd,
            message,
            WPARAM(w),
            LPARAM(l),
            flags,
            WAIT_MS,
            Some(&raw mut result),
        )
    };
    (answered.0 != 0).then_some(result)
}

/// Весь текст окна `hwnd`. `None`: не ответило в срок, текст слишком длинный или прочитан не весь.
pub(crate) fn read(hwnd: HWND) -> Option<Box<str>> {
    if hwnd.is_invalid() {
        return None;
    }
    let len = send(hwnd, WM_GETTEXTLENGTH, 0, 0)?;
    if len > MAX_CHARS {
        return None;
    }
    if len == 0 {
        return Some(Box::default());
    }
    let mut buf = vec![0u16; len + 1];
    let got = send(hwnd, WM_GETTEXT, buf.len(), buf.as_mut_ptr() as isize)?;
    // Непустой текст, пришедший пустым, не доказывает пустой лист.
    if got == 0 {
        return None;
    }
    Some(String::from_utf16_lossy(&buf[..got.min(len)]).into())
}
