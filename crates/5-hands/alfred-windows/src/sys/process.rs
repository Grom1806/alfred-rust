//! Закрытие процессов программы без видимых окон: просьба окнам, одно ожидание, затем
//! завершение только собственных процессов программы.

use std::collections::HashMap;
use std::time::Duration;

use ::windows::Win32::Foundation::{CloseHandle, HANDLE, LPARAM, WAIT_OBJECT_0, WPARAM};
use ::windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use ::windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use ::windows::Win32::System::Threading::{
    GetCurrentProcessId, GetProcessIoCounters, IO_COUNTERS, OpenProcess,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, TerminateProcess,
    WaitForMultipleObjects, WaitForSingleObject,
};
use ::windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowThreadProcessId, PostMessageW, WM_CLOSE,
};
use alfred_desktop::BackgroundClose;
use alfred_domain::WindowRef;

/// Сколько ждём, пока программа сама уйдёт после просьбы, прежде чем смотреть, чем она занята.
const GRACE_MS: u32 = 1500;
/// Столько смотрим. Ничем не занята: ждать больше нечего.
const LOOK_MS: u32 = 500;
/// Сколько таких взглядов даём занятой: дописать большой файл.
const LOOKS: u32 = 21;
/// Записала за один взгляд столько: сохраняет, а не ведёт журнал.
const SAVES_BYTES: u64 = 256 * 1024;
/// Считала из одного взгляда столько: готовит то, что запишет.
const SAVES_CPU: Duration = Duration::from_millis(300);
/// Сколько ждём после завершения силой.
const KILL_MS: u32 = 500;
/// Предел `WaitForMultipleObjects`.
const MAX_WAIT: usize = 64;

/// Процесс с exe `name` принадлежит программе: имя из списка, либо это сосед обновлятора из
/// списка, и обновлятор лежит в той же папке.
fn belongs(pid: u32, name: &str, exes: &[String], target: Option<&str>) -> bool {
    // У программы из индекса процесс обязан лежать в папке цели ярлыка.
    if target.is_some_and(|t| {
        !super::windows::exe_path(pid).is_some_and(|p| crate::background::same_folder(&p, t))
    }) {
        return false;
    }
    if exes.iter().any(|e| e == name) {
        return true;
    }
    let Some(patcher) = crate::background::patcher_of(name, exes) else {
        return false;
    };
    super::windows::exe_path(pid)
        .is_some_and(|p| std::path::Path::new(&p).with_file_name(patcher).is_file())
}

/// Номера процессов, чей exe принадлежит программе, кроме самого Альфреда и номеров 0 и 4.
pub(crate) fn pids_of(exes: &[String], target: Option<&str>) -> Vec<u32> {
    let mut out = Vec::new();
    if exes.is_empty() {
        return out;
    }
    // SAFETY: чтение номера своего процесса.
    let me = unsafe { GetCurrentProcessId() };
    each_process(|e| {
        let name = file_name(e);
        if e.th32ProcessID > 4
            && e.th32ProcessID != me
            && belongs(e.th32ProcessID, &name, exes, target)
        {
            out.push(e.th32ProcessID);
        }
    });
    out
}

/// Имя файла процесса строчными.
fn file_name(e: &PROCESSENTRY32W) -> String {
    let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(0);
    String::from_utf16_lossy(&e.szExeFile[..len]).to_lowercase()
}

/// Поднял ли процесс `ancestor` процесс `pid`, сам или через других. Сам себе предок тоже.
pub(crate) fn descends(pid: u32, ancestor: u32) -> bool {
    let mut parents = HashMap::new();
    each_process(|e| {
        parents.insert(e.th32ProcessID, e.th32ParentProcessID);
    });
    climbs(&parents, pid, ancestor)
}

/// Жив ли хоть один процесс, который поднял `launched`, сам или через других.
pub(crate) fn left_behind(launched: u32) -> bool {
    let mut parents = HashMap::new();
    each_process(|e| {
        parents.insert(e.th32ProcessID, e.th32ParentProcessID);
    });
    parents
        .keys()
        .any(|pid| *pid != launched && climbs(&parents, *pid, launched))
}

/// Процессы того же файла, что поднял запуск `launched` (сам или через других), но работающие без
/// него.
pub(crate) fn passed_to(launched: u32) -> Vec<u32> {
    let mut parents = HashMap::new();
    let mut names = Vec::new();
    each_process(|e| {
        parents.insert(e.th32ProcessID, e.th32ParentProcessID);
        names.push((e.th32ProcessID, file_name(e)));
    });
    let (raised, mut others): (Vec<_>, Vec<_>) = names
        .into_iter()
        .partition(|(pid, _)| climbs(&parents, *pid, launched));
    // Одинаковое имя бывает и у разных программ («launcher.exe»): сверяется весь путь.
    others.retain(|(pid, name)| {
        raised.iter().any(|(ours, same)| {
            same == name
                && super::windows::exe_path(*ours)
                    .is_some_and(|path| super::windows::exe_path(*pid) == Some(path))
        })
    });
    others.into_iter().map(|(pid, _)| pid).collect()
}

/// Ведёт ли цепочка родителей от `pid` к `ancestor`.
fn climbs(parents: &HashMap<u32, u32>, pid: u32, ancestor: u32) -> bool {
    // Номер ушедшего предка мог достаться другому процессу, и цепочка замкнётся: шаги считаем.
    std::iter::successors(Some(pid), |p| parents.get(p).copied().filter(|p| *p > 4))
        .take(16)
        .any(|p| p == ancestor)
}

/// Показать `see` каждый процесс системы.
fn each_process(mut see: impl FnMut(&PROCESSENTRY32W)) {
    // SAFETY: снимок процессов без побочных эффектов; дескриптор закрывается ниже.
    let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return;
    };
    let mut e = PROCESSENTRY32W {
        // Размер структуры — сотни байт, в `u32` помещается.
        #[allow(clippy::cast_possible_truncation)]
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    // SAFETY: `snap` жив, `e` — корректно заполненная структура нужного размера.
    let mut ok = unsafe { Process32FirstW(snap, &raw mut e) }.is_ok();
    while ok {
        see(&e);
        // SAFETY: как выше.
        ok = unsafe { Process32NextW(snap, &raw mut e) }.is_ok();
    }
    // SAFETY: дескриптор снимка наш и закрывается ровно один раз.
    unsafe {
        let _ = CloseHandle(snap);
    }
}

/// Колбэк `EnumWindows`: всем окнам верхнего уровня (и скрытым) процессов из списка — `WM_CLOSE`.
///
/// # Safety
/// `lparam` обязан быть `*const Vec<u32>`, живым на время вызова `EnumWindows`.
unsafe extern "system" fn ask_close(
    hwnd: ::windows::Win32::Foundation::HWND,
    lparam: LPARAM,
) -> ::windows::core::BOOL {
    // SAFETY: `ask_close_all` передаёт ровно `&Vec<u32>`, колбэк вызывается синхронно.
    let pids = unsafe { &*(lparam.0 as *const Vec<u32>) };
    let mut pid = 0u32;
    // SAFETY: `hwnd` выдан системой только что; вызов безопасен для любого значения.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&raw mut pid)) };
    if pids.contains(&pid) {
        // SAFETY: `PostMessageW` не блокируется и безопасна для любого окна.
        let _ = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
    ::windows::Win32::Foundation::TRUE
}

fn ask_close_all(pids: &Vec<u32>) {
    let ptr = std::ptr::from_ref(pids) as isize;
    // SAFETY: колбэк ждёт `*const Vec<u32>`; `pids` живёт дольше вызова.
    let _ = unsafe { EnumWindows(Some(ask_close), LPARAM(ptr)) };
}

/// Дескриптор процесса, который закрывается при выходе из области видимости.
struct Proc(HANDLE);

impl Drop for Proc {
    fn drop(&mut self) {
        // SAFETY: дескриптор получен от `OpenProcess` и закрывается ровно один раз.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// Открыть процесс для ожидания и завершения. `None` — нельзя: повышенные права, чужой
/// пользователь или другой сеанс, процесс уже ушёл, либо под этим номером теперь другой exe.
fn open_own(pid: u32, exes: &[String], target: Option<&str>, my_session: u32) -> Option<Proc> {
    let mut session = 0u32;
    // SAFETY: `session` — живой `u32`.
    unsafe { ProcessIdToSessionId(pid, &raw mut session) }.ok()?;
    if session != my_session {
        return None;
    }
    // SAFETY: минимальные права для ожидания, проверки образа и завершения; результат в RAII.
    let h = unsafe {
        OpenProcess(
            PROCESS_SYNCHRONIZE | PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION,
            false,
            pid,
        )
    }
    .ok()?;
    let proc = Proc(h);
    // Номер мог перейти другой программе между снимком и открытием.
    let exe = super::exe_file(pid)?;
    belongs(pid, &exe, exes, target).then_some(proc)
}

/// Жив ли процесс. Не открылся (ушёл или чужие права) — `false`.
pub(crate) fn is_alive(pid: u32) -> bool {
    // SAFETY: только право ожидания; дескриптор сразу в RAII.
    let Ok(h) = (unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) }) else {
        return false;
    };
    let proc = Proc(h);
    // SAFETY: дескриптор жив, пока жив `proc`; срок 0 не блокирует.
    unsafe { WaitForSingleObject(proc.0, 0) != WAIT_OBJECT_0 }
}

/// Все ли дескрипторы подали сигнал (процессы ушли) за `ms`. Одно ожидание на всех.
fn all_gone(handles: &[HANDLE], ms: u32) -> bool {
    if handles.is_empty() {
        return true;
    }
    // SAFETY: дескрипторы живы (владеют ими `Proc` вызывающего), число не больше `MAX_WAIT`.
    unsafe { WaitForMultipleObjects(handles, true, ms) == WAIT_OBJECT_0 }
}

/// Сколько процессы записали и сколько считали за свою жизнь.
fn worked(procs: &[(u32, Proc)]) -> (u64, Duration) {
    let mut sum = (0, Duration::ZERO);
    for (pid, process) in procs {
        let mut io = IO_COUNTERS::default();
        // SAFETY: дескриптор жив и открыт с правом спрашивать о процессе, `io` живёт до конца вызова.
        if unsafe { GetProcessIoCounters(process.0, &raw mut io) }.is_ok() {
            sum.0 += io.WriteTransferCount;
        }
        sum.1 += super::load::spent(*pid).unwrap_or_default();
    }
    sum
}

/// Чем кончилось ожидание после просьбы закрыться.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Wait {
    Gone,
    /// Осталась и ничего не пишет.
    Stayed,
    /// Время вышло, а она всё ещё пишет.
    Writes,
}

/// Дождаться ухода процессов после просьбы. Кто ещё сохраняет, того ждём дольше: остановленный
/// силой, он потерял бы работу хозяина.
fn wait_to_leave(procs: &[(u32, Proc)], handles: &[HANDLE]) -> Wait {
    if all_gone(handles, GRACE_MS) {
        return Wait::Gone;
    }
    let mut writes = false;
    let mut then = worked(procs);
    for _ in 0..LOOKS {
        if all_gone(handles, LOOK_MS) {
            return Wait::Gone;
        }
        let now = worked(procs);
        writes = now.0.saturating_sub(then.0) >= SAVES_BYTES;
        if !writes && now.1.saturating_sub(then.1) < SAVES_CPU {
            return Wait::Stayed;
        }
        then = now;
    }
    if writes { Wait::Writes } else { Wait::Stayed }
}

/// Видимые окна верхнего уровня этих процессов.
fn shown(pids: &[u32]) -> Vec<WindowRef> {
    let mut all = Vec::new();
    super::top_level_windows(&mut all);
    all.retain(|w| pids.contains(&w.pid));
    all
}

/// Закрыть процессы программы по именам exe. Подробности — в [`Desktop::close_background`].
///
/// [`Desktop::close_background`]: alfred_desktop::Desktop::close_background
pub(crate) fn close_background(exes: &[String], target: Option<&str>) -> BackgroundClose {
    let pids = pids_of(exes, target);
    if pids.is_empty() {
        return BackgroundClose::NotRunning;
    }
    let mut my_session = 0u32;
    // SAFETY: чтение своего номера процесса и сеанса.
    let known = unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &raw mut my_session) }.is_ok();
    if !known {
        return BackgroundClose::Survived;
    }
    let mut procs: Vec<(u32, Proc)> = Vec::new();
    let mut skipped = pids.len() > MAX_WAIT;
    for &pid in pids.iter().take(MAX_WAIT) {
        match open_own(pid, exes, target, my_session) {
            Some(p) => procs.push((pid, p)),
            None => skipped = true,
        }
    }
    // Программа часто уходит сама вслед за своим окном: снимок её ещё видел, а открыть уже нечего.
    let none_left = || pids_of(exes, target).is_empty();
    if procs.is_empty() {
        return if none_left() {
            BackgroundClose::NotRunning
        } else {
            BackgroundClose::Survived
        };
    }
    let opened: Vec<u32> = procs.iter().map(|(pid, _)| *pid).collect();
    let before = shown(&opened);
    ask_close_all(&opened);
    let handles: Vec<HANDLE> = procs.iter().map(|(_, p)| p.0).collect();
    let wait = wait_to_leave(&procs, &handles);
    let mut gone = wait == Wait::Gone;
    if !gone {
        // Силой закрытая посреди вопроса, программа потеряла бы несохранённое. Вопрос спрятанной
        // программы бывает и окном без владельца.
        if opened.iter().any(|pid| !super::dialogs_of(*pid).is_empty())
            || shown(&opened).iter().any(|w| !before.contains(w))
        {
            return BackgroundClose::Asks;
        }
        // Недописанный файл испорчен: пусть допишет, а хозяин услышит, что программа ещё открыта.
        if wait == Wait::Writes {
            return BackgroundClose::Survived;
        }
        for h in &handles {
            // SAFETY: дескриптор жив; ноль мс — только проверка, ушёл ли процесс.
            if unsafe { WaitForSingleObject(*h, 0) } != WAIT_OBJECT_0 {
                // SAFETY: у дескриптора есть право `PROCESS_TERMINATE` (открыт выше).
                let _ = unsafe { TerminateProcess(*h, 1) };
            }
        }
        gone = all_gone(&handles, KILL_MS);
    }
    if gone && (!skipped || none_left()) {
        BackgroundClose::Closed
    } else {
        BackgroundClose::Survived
    }
}
