//! Сведения о компьютере одной строкой для мозга: процессор, память, видеокарта, Windows, диски,
//! заряд. Только чтение. Диск, который спит, просыпается секунды, поэтому собирает фоновый поток, а
//! просьба хозяина ждёт его недолго.

use std::fmt::Write as _;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use ::windows::Win32::Foundation::ERROR_SUCCESS;
use ::windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives};
use ::windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use ::windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use ::windows::Win32::System::SystemInformation::{
    GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX,
};
use ::windows::core::PCWSTR;

/// Старше этого строку пора собрать заново (место на диске, память, заряд меняются).
const FRESH: Duration = Duration::from_secs(60);
/// Сколько ждёт просьба хозяина: сведения собираются за миллисекунды, дольше просыпается диск.
const WAIT: Duration = Duration::from_millis(700);
/// `DRIVE_FIXED`: встроенный диск, а не флешка и не сеть.
const DRIVE_FIXED: u32 = 3;
/// Батареи нет (`BatteryFlag`), доля заряда неизвестна (`BatteryLifePercent`).
const NO_BATTERY: u8 = 128;
const UNKNOWN_PERCENT: u8 = 255;
const GIB: u64 = 1 << 30;

const WINDOWS_KEY: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
/// С этой сборки Windows одиннадцатая: имя в реестре у неё осталось от десятой.
const ELEVEN: u32 = 22_000;
const CPU_KEY: &str = r"HARDWARE\DESCRIPTION\System\CentralProcessor\0";
/// Первая карта в классе «видеоадаптеры»: постоянный номер класса устройств Windows.
const GPU_KEY: &str =
    r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}\0000";

static LINE: Mutex<Option<(Instant, String)>> = Mutex::new(None);
static BUSY: AtomicBool = AtomicBool::new(false);
static READY: Condvar = Condvar::new();

/// Свежая строка. Диск не проснулся вовремя: прошлая, а в первый раз сведения без дисков.
pub(crate) fn line() -> String {
    let known = LINE.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((at, text)) = &*known
        && at.elapsed() <= FRESH
    {
        return text.clone();
    }
    if !BUSY.swap(true, Ordering::AcqRel) {
        let started = std::thread::Builder::new()
            .name("alfred-facts".into())
            .spawn(|| {
                let fresh = gather(&fixed_drives());
                let mut line = LINE.lock().unwrap_or_else(PoisonError::into_inner);
                *line = Some((Instant::now(), fresh));
                BUSY.store(false, Ordering::Release);
                READY.notify_all();
            });
        if started.is_err() {
            BUSY.store(false, Ordering::Release);
        }
    }
    let (known, _) = READY
        .wait_timeout_while(known, WAIT, |_| BUSY.load(Ordering::Acquire))
        .unwrap_or_else(PoisonError::into_inner);
    known
        .as_ref()
        .map_or_else(|| gather(&[]), |(_, text)| text.clone())
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// Строка из раздела машины; нет значения или оно длиннее буфера — `None`.
fn registry(key: &str, name: &str) -> Option<String> {
    let (key, name) = (wide(key), wide(name));
    let mut buf = [0u16; 128];
    let mut len = u32::try_from(size_of_val(&buf)).ok()?;
    // SAFETY: строки оканчиваются нулём и живут до конца вызова; буфер длиной `len` байт.
    let r = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(key.as_ptr()),
            PCWSTR(name.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&raw mut len),
        )
    };
    if r != ERROR_SUCCESS {
        return None;
    }
    let end = buf.iter().position(|&u| u == 0).unwrap_or(buf.len());
    let text = String::from_utf16_lossy(&buf[..end]);
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!text.is_empty()).then_some(text)
}

/// Свободно и всего на диске, ГБ.
fn disk(root: &str) -> Option<(u64, u64)> {
    let root = wide(root);
    let (mut free, mut total) = (0u64, 0u64);
    // SAFETY: путь оканчивается нулём, оба числа живут до конца вызова.
    unsafe {
        GetDiskFreeSpaceExW(
            PCWSTR(root.as_ptr()),
            Some(&raw mut free),
            Some(&raw mut total),
            None,
        )
    }
    .ok()?;
    Some((free / GIB, total / GIB))
}

/// Встроенные диски по буквам. Сетевые и съёмные не трогаем: они могут отвечать минуту.
fn fixed_drives() -> Vec<String> {
    // SAFETY: вызов без аргументов.
    let mask = unsafe { GetLogicalDrives() };
    ('A'..='Z')
        .enumerate()
        .filter(|(i, _)| mask & (1 << i) != 0)
        .map(|(_, letter)| format!("{letter}:\\"))
        .filter(|root| {
            let path = wide(root);
            // SAFETY: путь оканчивается нулём и живёт до конца вызова.
            unsafe { GetDriveTypeW(PCWSTR(path.as_ptr())) == DRIVE_FIXED }
        })
        .collect()
}

fn gather(drives: &[String]) -> String {
    let mut parts = Vec::new();
    if let Some(cpu) = registry(CPU_KEY, "ProcessorNameString") {
        parts.push(cpu);
    }
    let mut mem = MEMORYSTATUSEX {
        dwLength: u32::try_from(size_of::<MEMORYSTATUSEX>()).unwrap_or(0),
        ..MEMORYSTATUSEX::default()
    };
    // SAFETY: структура живёт до конца вызова, длина заполнена по контракту.
    if unsafe { GlobalMemoryStatusEx(&raw mut mem) }.is_ok() {
        // Системе видно чуть меньше купленного: 31,9 ГБ это 32.
        let total = mem.ullTotalPhys.div_ceil(GIB);
        parts.push(format!(
            "память {total} ГБ, занято {} %",
            mem.dwMemoryLoad.min(100)
        ));
    }
    if let Some(gpu) = registry(GPU_KEY, "DriverDesc") {
        parts.push(format!("видеокарта {gpu}"));
    }
    if let Some(build) = registry(WINDOWS_KEY, "CurrentBuild") {
        let eleven = build.parse().is_ok_and(|b: u32| b >= ELEVEN);
        let version = registry(WINDOWS_KEY, "DisplayVersion").unwrap_or_default();
        parts.push(format!(
            "Windows {} {version} (сборка {build})",
            if eleven { 11 } else { 10 }
        ));
    }
    // SAFETY: чтение счётчика времени, без побочных эффектов.
    let minutes = unsafe { GetTickCount64() } / 60_000;
    parts.push(format!(
        "без перезагрузки {} ч {} мин",
        minutes / 60,
        minutes % 60
    ));
    for root in drives {
        if let Some((free, total)) = disk(root) {
            parts.push(format!("диск {} свободно {free} из {total} ГБ", &root[..2]));
        }
    }
    let mut power = SYSTEM_POWER_STATUS::default();
    // SAFETY: `power` живёт на стеке до конца вызова.
    if unsafe { GetSystemPowerStatus(&raw mut power) }.is_ok() {
        if power.BatteryFlag & NO_BATTERY != 0 {
            parts.push("батареи нет".to_owned());
        } else if power.BatteryLifePercent != UNKNOWN_PERCENT {
            let mut text = format!("заряд {} %", power.BatteryLifePercent);
            if power.ACLineStatus == 1 {
                let _ = write!(text, ", заряжается от сети");
            }
            parts.push(text);
        }
    }
    parts.join("; ")
}
