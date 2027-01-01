//! Защита фоновой мыши: окно не берёт фокус от касания, фокус хозяина возвращается, чужое окно
//! повышенных прав не трогается. Приёмы взяты из Cua Driver (MIT, Cua AI, Inc.,
//! `platform-windows/src/input/inject.rs`) и переписаны под нашу защиту; вживую не проверено.

use ::windows::Win32::Foundation::HWND;
use ::windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use ::windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use ::windows::Win32::UI::Shell::{IVirtualDesktopManager, VirtualDesktopManager};
use ::windows::Win32::UI::WindowsAndMessaging::{
    GA_ROOT, GWL_EXSTYLE, GetAncestor, GetForegroundWindow, GetSystemMetrics, GetWindowLongPtrW,
    GetWindowThreadProcessId, IsWindow, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SetForegroundWindow,
    SetWindowLongPtrW,
};

use super::windows::{hwnd_to_u64, is_elevated, u64_to_hwnd};

/// Файл-метка: какое окно мы пометили. `panic = abort` не вызывает `Drop`, поэтому флаг,
/// оставшийся после падения, снимается при следующем запуске (`recover`).
fn marker() -> std::path::PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map_or_else(std::env::temp_dir, std::path::PathBuf::from)
        .join("alfred")
        .join("noactivate.mark")
}

/// Снять флаг, оставшийся от прерванного касания. Окно узнаётся по дескриптору И процессу:
/// чужое окно с переиспользованным дескриптором не трогается.
pub(super) fn recover() {
    let path = marker();
    let Ok(text) = std::fs::read_to_string(&path) else {
        return;
    };
    let mut it = text.split_whitespace().map(str::parse::<u64>);
    if let (Some(Ok(h)), Some(Ok(pid))) = (it.next(), it.next()) {
        let root = u64_to_hwnd(h);
        let mut now = 0u32;
        // SAFETY: любые значения допустимы; `now` живёт до конца вызова.
        unsafe {
            if IsWindow(Some(root)).as_bool() {
                GetWindowThreadProcessId(root, Some(&raw mut now));
                if u64::from(now) == pid {
                    let cur = GetWindowLongPtrW(root, GWL_EXSTYLE);
                    SetWindowLongPtrW(root, GWL_EXSTYLE, cur & !NO_ACTIVATE);
                }
            }
        }
    }
    let _ = std::fs::remove_file(path);
}

/// `WS_EX_NOACTIVATE` как число стиля окна.
const NO_ACTIVATE: isize = 0x0800_0000;

/// Точка экрана в координатах ввода пером и касанием (сдвиг на начало виртуального стола).
/// `None`, если начало стола не (0,0): сдвиг по схеме Cua на такой раскладке вживую не проверен,
/// и вслепую не нажимаем (ревизия 22.12).
pub(super) fn injection_point(sx: i32, sy: i32) -> Option<(i32, i32)> {
    // SAFETY: чтение метрик системы, аргументы константы.
    let (left, top) = unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
        )
    };
    if (left, top) != (0, 0) {
        return None;
    }
    Some(crate::inject_math::to_injection(sx, sy, left, top))
}

/// Окно целевого процесса повышенных прав, а мы нет: сообщения и ввод молча пропадут (UIPI).
/// Не узнать — считаем, что заблокировано.
pub(super) fn uipi_blocked(top: HWND) -> bool {
    let mut pid = 0u32;
    // SAFETY: `pid` живёт до конца вызова, дескриптор любой.
    unsafe { GetWindowThreadProcessId(top, Some(&raw mut pid)) };
    pid == 0 || (is_elevated(pid) && !is_elevated(std::process::id()))
}

/// На текущем ли виртуальном столе окно. Не узнать — «нет»: рамку тогда не трогаем.
fn on_current_desktop(root: HWND) -> bool {
    // SAFETY: COM в этом потоке (повторная инициализация безвредна), объект живёт в функции.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        CoCreateInstance::<_, IVirtualDesktopManager>(&VirtualDesktopManager, None, CLSCTX_ALL)
            .and_then(|m| m.IsWindowOnCurrentVirtualDesktop(root))
            .is_ok_and(::windows::core::BOOL::as_bool)
    }
}

/// На время касания окно с флагом `WS_EX_NOACTIVATE` не берёт фокус от нажатия; флаг снимается
/// при выходе, только если поставили его мы.
#[derive(Debug)]
pub(super) struct NoActivate {
    root: isize,
    applied: bool,
}

impl NoActivate {
    pub(super) fn arm(target: HWND) -> Self {
        // SAFETY: любые дескрипторы допустимы; стиль меняется только у окна, которое вызывающий
        // уже проверил как своё доказанное окно.
        unsafe {
            let mut root = GetAncestor(target, GA_ROOT);
            if root.0.is_null() {
                root = target;
            }
            let mut me = Self {
                root: root.0 as isize,
                applied: false,
            };
            let want = NO_ACTIVATE;
            let prev = GetWindowLongPtrW(root, GWL_EXSTYLE);
            if prev & want == 0 && on_current_desktop(root) {
                let mut pid = 0u32;
                GetWindowThreadProcessId(root, Some(&raw mut pid));
                let path = marker();
                if let Some(dir) = path.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                // Метка раньше стиля: упавшая программа не оставит окно без записи.
                if std::fs::write(&path, format!("{} {pid}", hwnd_to_u64(root))).is_err() {
                    return me;
                }
                SetWindowLongPtrW(root, GWL_EXSTYLE, prev | want);
                me.applied = GetWindowLongPtrW(root, GWL_EXSTYLE) & want != 0;
            }
            me
        }
    }
}

impl Drop for NoActivate {
    fn drop(&mut self) {
        if !self.applied {
            let _ = std::fs::remove_file(marker());
            return;
        }
        let root = HWND(self.root as *mut core::ffi::c_void);
        // SAFETY: окно могло закрыться: `IsWindow` ответит, прежде чем трогать стиль.
        unsafe {
            if IsWindow(Some(root)).as_bool() {
                let cur = GetWindowLongPtrW(root, GWL_EXSTYLE);
                SetWindowLongPtrW(root, GWL_EXSTYLE, cur & !NO_ACTIVATE);
            }
        }
        let _ = std::fs::remove_file(marker());
    }
}

/// Вернуть впереди окно хозяина, если его отняло именно наше окно `target`. Если хозяин сам
/// перешёл в третье окно, его выбор не трогаем. `true`: впереди прежнее окно.
pub(super) fn restore_front(prev: u64, target: u64) -> bool {
    let prev = u64_to_hwnd(prev);
    // SAFETY: любые дескрипторы допустимы; потоки присоединяются на время вызова и отпускаются.
    unsafe {
        let cur = GetForegroundWindow();
        let mut root = GetAncestor(u64_to_hwnd(target), GA_ROOT);
        if root.0.is_null() {
            root = u64_to_hwnd(target);
        }
        if cur == prev || cur != root || !IsWindow(Some(prev)).as_bool() {
            return cur == prev;
        }
        let me = GetCurrentThreadId();
        let theirs = GetWindowThreadProcessId(cur, None);
        let attached = theirs != 0 && theirs != me && AttachThreadInput(me, theirs, true).as_bool();
        let _ = SetForegroundWindow(prev);
        if attached {
            let _ = AttachThreadInput(me, theirs, false);
        }
        hwnd_to_u64(GetForegroundWindow()) == hwnd_to_u64(prev)
    }
}
