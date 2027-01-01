//! Осведомлённость процесса о DPI: без неё при масштабе 125-200 % или втором мониторе другого
//! масштаба прямоугольники UIA, кадры `PrintWindow` и координаты `SendInput` расходятся.

use ::windows::Win32::Foundation::E_ACCESSDENIED;
use ::windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use ::windows::Win32::UI::WindowsAndMessaging::SetProcessDPIAware;

/// Включить `PerMonitorV2` для всего процесса. Звать раз, до первого окна. Повторный вызов и
/// «уже задано» (манифест или прошлый вызов) — не ошибка. На старой системе без
/// `SetProcessDpiAwarenessContext` берётся `SetProcessDPIAware`. `false` — ничего не вышло.
pub(crate) fn make_process_dpi_aware() -> bool {
    // SAFETY: вызов без указателей; константа контекста — из системных заголовков.
    match unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) } {
        Ok(()) => true,
        // Режим уже зафиксирован: так и должно быть при повторе.
        Err(e) if e.code() == E_ACCESSDENIED => true,
        // Старая система или контекст не поддержан: грубый запасной вариант.
        // SAFETY: вызов без аргументов, без побочных эффектов кроме режима процесса.
        Err(_) => unsafe { SetProcessDPIAware() }.as_bool(),
    }
}

#[cfg(test)]
mod tests {
    use super::make_process_dpi_aware;

    #[test]
    fn twice_is_fine() {
        assert!(make_process_dpi_aware());
        assert!(make_process_dpi_aware());
    }
}
