//! Проверка «отвечает ли окно»: пустое сообщение с пределом времени и вердикт системы.

use std::time::Instant;

use ::windows::Win32::Foundation::{LPARAM, WPARAM};
use ::windows::Win32::UI::WindowsAndMessaging::{
    IsHungAppWindow, IsWindow, SEND_MESSAGE_TIMEOUT_FLAGS, SMTO_ABORTIFHUNG, SMTO_BLOCK,
    SendMessageTimeoutW, WM_NULL,
};

use super::windows::u64_to_hwnd;

/// Что узнали об окне за одну проверку.
pub(crate) struct Probe {
    /// За сколько мс окно ответило; без ответа это весь предел.
    pub(crate) latency_ms: u64,
    /// Окно ответило на пустое сообщение в срок.
    pub(crate) answered: bool,
    /// Вердикт системы: окно зависло (не берёт сообщения несколько секунд). Занятое, но живое
    /// окно, которое просто не успело ответить за предел, зависшим не считается.
    pub(crate) hung: bool,
}

/// Спросить окно `handle`: за сколько миллисекунд оно ответило и считает ли его система
/// зависшим. Мёртвое окно не «зависшее»: об уходе окна говорят другие проверки.
pub(crate) fn probe(handle: u64, timeout_ms: u32) -> Probe {
    let hwnd = u64_to_hwnd(handle);
    // SAFETY: любое значение дескриптора безопасно для `IsWindow`.
    if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        return Probe {
            latency_ms: 0,
            answered: true,
            hung: false,
        };
    }
    let flags = SEND_MESSAGE_TIMEOUT_FLAGS(SMTO_ABORTIFHUNG.0 | SMTO_BLOCK.0);
    let mut result = 0usize;
    let start = Instant::now();
    // SAFETY: `WM_NULL` ничего не делает; `result` живёт на стеке до конца вызова; `SMTO_BLOCK`
    // держит только вызывающий поток, не дольше `timeout_ms`.
    let answered = unsafe {
        SendMessageTimeoutW(
            hwnd,
            WM_NULL,
            WPARAM(0),
            LPARAM(0),
            flags,
            timeout_ms,
            Some(&raw mut result),
        )
    }
    .0 != 0;
    let spent = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
    // SAFETY: только чтение состояния окна.
    let hung = unsafe { IsHungAppWindow(hwnd) }.as_bool();
    Probe {
        latency_ms: if answered {
            spent
        } else {
            u64::from(timeout_ms)
        },
        answered,
        hung,
    }
}

/// Считает ли сама система окно зависшим. Окну ничего не посылает.
pub(crate) fn hung(handle: u64) -> bool {
    // SAFETY: только чтение состояния окна, дескриптор годится любой.
    unsafe { IsHungAppWindow(u64_to_hwnd(handle)) }.as_bool()
}
