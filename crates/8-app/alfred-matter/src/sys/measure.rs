//! Замеры: сколько программа занимает на самом деле.

use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

/// Нагрузка в эту минуту.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Load {
    /// Время процессора с начала работы, в миллисекундах.
    pub(crate) busy_ms: f64,
    /// Память, занятая сейчас, в байтах.
    pub(crate) working: u64,
    /// Память, которой ни с кем не делятся, в байтах.
    pub(crate) private: u64,
}

/// Измерить себя. Чего Windows не сказала, то остаётся нулём.
pub(crate) fn load() -> Load {
    let mut times = [FILETIME::default(); 4];
    let mut memory = PROCESS_MEMORY_COUNTERS_EX::default();
    let size = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
    memory.cb = size;
    let [created, ended, kernel, user] = &mut times;
    // SAFETY: дескриптор своего процесса закрывать не нужно; расширенная структура памяти
    // начинается с обычной, её полный размер передан.
    unsafe {
        let me = GetCurrentProcess();
        let _ = GetProcessTimes(me, created, ended, kernel, user);
        let counters = (&raw mut memory).cast::<PROCESS_MEMORY_COUNTERS>();
        let _ = GetProcessMemoryInfo(me, counters, size);
    }
    // Время Windows идёт по 100 наносекунд.
    let ms = |t: FILETIME| {
        (u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime)) as f64 / 10_000.0
    };
    Load {
        busy_ms: ms(times[2]) + ms(times[3]),
        working: memory.WorkingSetSize as u64,
        private: memory.PrivateUsage as u64,
    }
}
