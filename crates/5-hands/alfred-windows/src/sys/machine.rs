//! Состояние машины для фоновых дел: простой без ввода и питание от сети.

use ::windows::Win32::System::Power::{
    CallNtPowerInformation, ES_DISPLAY_REQUIRED, GetSystemPowerStatus, SYSTEM_POWER_STATUS,
    SystemExecutionState,
};
use ::windows::Win32::System::SystemInformation::GetTickCount;
use ::windows::Win32::System::Threading::{
    GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN, THREAD_PRIORITY_LOWEST,
};
use ::windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};

/// Сколько секунд прошло с последнего нажатия клавиши или движения мыши.
/// `None`, если система не ответила.
pub(crate) fn idle_secs() -> Option<u64> {
    let mut info = LASTINPUTINFO {
        cbSize: u32::try_from(size_of::<LASTINPUTINFO>()).ok()?,
        dwTime: 0,
    };
    // SAFETY: `info` живёт на стеке до конца вызова, `cbSize` заполнен по контракту.
    if !unsafe { GetLastInputInfo(&raw mut info) }.as_bool() {
        return None;
    }
    // SAFETY: чтение счётчика времени, без побочных эффектов.
    let now = unsafe { GetTickCount() };
    // Оба счётчика 32-битные и переполняются раз в 49 дней: разность берём по кольцу.
    Some(u64::from(now.wrapping_sub(info.dwTime)) / 1000)
}

/// Питание от сети: `Some(true)` — сеть, `Some(false)` — батарея, `None` — неизвестно.
pub(crate) fn ac_power() -> Option<bool> {
    let mut st = SYSTEM_POWER_STATUS::default();
    // SAFETY: `st` живёт на стеке до конца вызова.
    unsafe { GetSystemPowerStatus(&raw mut st) }.ok()?;
    match st.ACLineStatus {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}

/// Просит ли кто-то не гасить экран (видео, показ, звонок). Система не ответила: `true`,
/// лишний раз не открываем окна.
pub(crate) fn display_required() -> bool {
    let mut state = 0u32;
    let len = u32::try_from(size_of::<u32>()).unwrap_or(4);
    // SAFETY: входного буфера нет, выходной `state` живёт до конца вызова, размер его точный.
    let status = unsafe {
        CallNtPowerInformation(
            SystemExecutionState,
            None,
            0,
            Some((&raw mut state).cast()),
            len,
        )
    };
    status.is_err() || state & ES_DISPLAY_REQUIRED.0 != 0
}

/// Тот же счётчик, что у метки последнего ввода.
pub(crate) fn tick_now() -> u32 {
    // SAFETY: чтение счётчика времени, без побочных эффектов.
    unsafe { GetTickCount() }
}

/// Метка последнего ввода (счётчик миллисекунд системы): изменилась — хозяин тронул
/// клавиатуру или мышь. `None`, если система не ответила.
pub(crate) fn last_input_tick() -> Option<u32> {
    let mut info = LASTINPUTINFO {
        cbSize: u32::try_from(size_of::<LASTINPUTINFO>()).ok()?,
        dwTime: 0,
    };
    // SAFETY: `info` живёт на стеке до конца вызова, `cbSize` заполнен по контракту.
    unsafe { GetLastInputInfo(&raw mut info) }
        .as_bool()
        .then_some(info.dwTime)
}

/// Где курсор. Только место: что нажато, не читается.
pub(crate) fn cursor_at() -> Option<(i32, i32)> {
    let mut at = ::windows::Win32::Foundation::POINT::default();
    // SAFETY: `at` живёт на стеке до конца вызова.
    unsafe { ::windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&raw mut at) }
        .ok()
        .map(|()| (at.x, at.y))
}

/// Фоновый режим текущего потока: низкий приоритет процессора и диска. Не вышло — просто
/// самый низкий приоритет процессора. Возврата нет: поток живёт недолго и умирает сам.
pub(crate) fn lower_thread_priority() {
    // SAFETY: псевдодескриптор текущего потока не закрывается, вызовы только меняют его приоритет.
    unsafe {
        let me = GetCurrentThread();
        if SetThreadPriority(me, THREAD_MODE_BACKGROUND_BEGIN).is_err() {
            let _ = SetThreadPriority(me, THREAD_PRIORITY_LOWEST);
        }
    }
}
