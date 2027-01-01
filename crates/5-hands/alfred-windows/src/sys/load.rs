//! Чем занят компьютер: программы с наибольшим расходом процессора и памяти, словами для
//! хозяина. Только чтение, с теми же минимальными правами, что и у остальных справок о процессах;
//! ответ собирает код, мозг для него не нужен.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use ::windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
use ::windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use ::windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
};

use alfred_domain::LoadReport;

use crate::load::{Busy, report};

/// Между двумя взглядами на время процессора: короче — шум, длиннее — хозяин ждёт.
const LOOK: Duration = Duration::from_millis(600);

struct Owned(HANDLE);

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: дескриптор получен нами и закрывается ровно один раз.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// Номера и имена exe всех процессов; системные 0 и 4 не в счёт.
fn processes() -> Vec<(u32, String)> {
    let mut out = Vec::new();
    // SAFETY: снимок процессов без побочных эффектов; дескриптор закрывает `Owned`.
    let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return out;
    };
    let snap = Owned(snap);
    let mut e = PROCESSENTRY32W {
        dwSize: u32::try_from(size_of::<PROCESSENTRY32W>()).unwrap_or(0),
        ..Default::default()
    };
    // SAFETY: `snap` жив, у `e` заполнен заявленный размер.
    let mut more = unsafe { Process32FirstW(snap.0, &raw mut e) }.is_ok();
    while more {
        let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(0);
        if e.th32ProcessID > 4 {
            let name = String::from_utf16_lossy(&e.szExeFile[..len]);
            out.push((e.th32ProcessID, name));
        }
        // SAFETY: как выше.
        more = unsafe { Process32NextW(snap.0, &raw mut e) }.is_ok();
    }
    out
}

/// Сколько процессорного времени процесс потратил с запуска. `None` — нет доступа.
pub(crate) fn spent(pid: u32) -> Option<Duration> {
    // SAFETY: минимальное право на чужой процесс; дескриптор закрывает `Owned`.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let process = Owned(handle);
    let mut times = [FILETIME::default(); 4];
    let [made, gone, kernel, user] = &mut times;
    // SAFETY: дескриптор жив, четыре структуры живут на стеке до конца вызова.
    unsafe { GetProcessTimes(process.0, made, gone, kernel, user) }.ok()?;
    let ticks = |t: &FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    // Счёт идёт шагами по 100 нс.
    Some(Duration::from_nanos(
        (ticks(&times[2]) + ticks(&times[3])).saturating_mul(100),
    ))
}

/// Имя для хозяина: как программа называет себя сама, иначе имя файла.
fn shown(pid: u32, exe: &str) -> String {
    // Описание пишет автор программы: в речь идёт только короткое имя без знаков и переводов строк.
    let named = super::windows::exe_description(pid)
        .and_then(|about| about.into_iter().next())
        .unwrap_or_else(|| exe.trim_end_matches(".exe").to_owned());
    named
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '.' | '-' | '+'))
        .take(40)
        .collect()
}

/// Ответ на «что грузит компьютер». Ждёт чуть больше половины секунды: расход процессора виден
/// только между двумя взглядами.
pub(crate) fn line() -> Option<LoadReport> {
    let before: HashMap<u32, Duration> = processes()
        .into_iter()
        .filter_map(|(pid, _)| Some((pid, spent(pid)?)))
        .collect();
    let started = Instant::now();
    std::thread::sleep(LOOK);
    let mut found: HashMap<String, (u32, Busy)> = HashMap::new();
    let all = processes();
    let wall = started.elapsed().as_secs_f64();
    let cores = std::thread::available_parallelism()
        .map_or(1.0, |n| f64::from(u32::try_from(n.get()).unwrap_or(1)));
    for (pid, exe) in all {
        let used = before
            .get(&pid)
            .and_then(|then| Some(spent(pid)?.saturating_sub(*then)))
            .map_or(0.0, |d| d.as_secs_f64() / wall / cores * 100.0);
        let bytes = super::windows::process_memory(pid).unwrap_or(0);
        let (_, one) = found
            .entry(exe.to_lowercase())
            .or_insert_with(|| (pid, Busy::default()));
        one.cpu += used;
        one.bytes += bytes;
    }
    let mut busy: Vec<(u32, String, Busy)> = found
        .into_iter()
        .map(|(exe, (pid, one))| (pid, exe, one))
        .collect();
    crate::load::keep_heaviest(&mut busy);
    let named = busy
        .into_iter()
        .map(|(pid, exe, one)| (shown(pid, &exe), one))
        .collect::<Vec<_>>();
    report(&named)
}
