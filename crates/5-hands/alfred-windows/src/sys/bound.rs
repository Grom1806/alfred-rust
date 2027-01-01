//! Помощник, который не переживает Альфреда: задание (job) закрывается системой вместе с ним,
//! даже если он упал, и помощник завершается. Иначе сервер слуха остался бы держать порт.
//!
//! Сюда идут только собственные служебные процессы, которые сами ничего не запускают: программы
//! хозяина в задание попасть не должны. Кто может запустить чужое (мозг), идёт в задание, которое
//! его детей не берёт: [`die_with_me_alone`].

use std::sync::OnceLock;

use ::windows::Win32::Foundation::{CloseHandle, HANDLE};
use ::windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_LIMIT_PROCESS_MEMORY,
    JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectExtendedLimitInformation, SetInformationJobObject,
};
use ::windows::Win32::System::ProcessStatus::K32EmptyWorkingSet;
use ::windows::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA,
    PROCESS_TERMINATE,
};
use ::windows::core::PCWSTR;

/// Задание этого процесса. Дескриптор не закрывается нарочно: его закрывает система на выходе.
static JOB: OnceLock<Option<usize>> = OnceLock::new();

/// Такое же, но дети его процессов в него не попадают.
static JOB_ALONE: OnceLock<Option<usize>> = OnceLock::new();

fn job(kept: &OnceLock<Option<usize>>, flags: JOB_OBJECT_LIMIT) -> Option<HANDLE> {
    let raw = *kept.get_or_init(|| {
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = flags;
        made(&limits)
    });
    raw.map(|p| HANDLE(p as *mut _))
}

/// Новое задание с такими пределами.
fn made(limits: &JOBOBJECT_EXTENDED_LIMIT_INFORMATION) -> Option<usize> {
    // SAFETY: безымянное задание с правами по умолчанию, указатели пусты.
    let job = unsafe { CreateJobObjectW(None, PCWSTR::null()) }.ok()?;
    let size = u32::try_from(size_of_val(limits)).ok()?;
    // SAFETY: структура нужного вида и размера живёт до конца вызова.
    let set = unsafe {
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            std::ptr::from_ref(limits).cast(),
            size,
        )
    };
    if set.is_err() {
        // SAFETY: своё только что созданное задание, больше не используется.
        let _ = unsafe { CloseHandle(job) };
        return None;
    }
    Some(job.0 as usize)
}

/// Больше `bytes` памяти этому процессу система не даст: дальше он падает сам, а не весь компьютер.
/// Только для служебного процесса на одно дело: предел остаётся до его конца.
pub(crate) fn bound_memory(bytes: usize) -> bool {
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_PROCESS_MEMORY;
    limits.ProcessMemoryLimit = bytes;
    let Some(job) = made(&limits) else {
        return false;
    };
    // SAFETY: задание своё и живо, дескриптор текущего процесса закрывать не нужно.
    unsafe { AssignProcessToJobObject(HANDLE(job as *mut _), GetCurrentProcess()) }.is_ok()
}

/// Привязать процесс `pid`, который мы сами только что запустили и ещё держим.
pub(crate) fn die_with_me(pid: u32) -> bool {
    bind(job(&JOB, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE), pid)
}

/// То же, но всё, что запустит сам `pid`, живёт отдельно и вместе с Альфредом не закроется.
pub(crate) fn die_with_me_alone(pid: u32) -> bool {
    let flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK;
    bind(job(&JOB_ALONE, flags), pid)
}

fn bind(job: Option<HANDLE>, pid: u32) -> bool {
    let Some(job) = job else { return false };
    // SAFETY: номер процесса наш: его дескриптор держит вызывающий, номер занят.
    let Ok(process) = (unsafe { OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, false, pid) })
    else {
        return false;
    };
    // SAFETY: оба дескриптора живы.
    let bound = unsafe { AssignProcessToJobObject(job, process) }.is_ok();
    // SAFETY: дескриптор открыт выше и больше не нужен.
    let _ = unsafe { CloseHandle(process) };
    bound
}

/// Отдать системе память своего процесса `pid`, которой он сейчас не пользуется.
pub(crate) fn give_back_memory(pid: u32) -> bool {
    let rights = PROCESS_SET_QUOTA | PROCESS_QUERY_LIMITED_INFORMATION;
    // SAFETY: номер процесса наш, дескриптор закрывается ниже.
    let Ok(process) = (unsafe { OpenProcess(rights, false, pid) }) else {
        return false;
    };
    // SAFETY: дескриптор жив; содержимое страниц вызов не меняет, они возвращаются по обращению.
    let done = unsafe { K32EmptyWorkingSet(process) }.as_bool();
    // SAFETY: дескриптор открыт выше и больше не нужен.
    let _ = unsafe { CloseHandle(process) };
    done
}
