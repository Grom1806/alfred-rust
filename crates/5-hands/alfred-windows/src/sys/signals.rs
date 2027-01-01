//! Сигналы системы для ожиданий: ушёл процесс, спряталось окно, другое окно впереди, в папке
//! появилось или переименовалось имя, записалась установленная программа.
//!
//! Один поток на всё; он спит в `MsgWaitForMultipleObjectsEx`, пока системе нечего сказать.
//! Сигнал не несёт подробностей: получатель сам посмотрит, сбылось ли то, чего он ждёт.

use std::cell::RefCell;
use std::path::Path;
use std::sync::Arc;
use std::thread::JoinHandle;

use ::windows::Win32::Foundation::{
    CloseHandle, ERROR_SUCCESS, FILETIME, HANDLE, HWND, WAIT_FAILED,
};
use ::windows::Win32::Storage::FileSystem::{
    FILE_NOTIFY_CHANGE_FILE_NAME, FindCloseChangeNotification, FindFirstChangeNotificationW,
    FindNextChangeNotification,
};
use ::windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, REG_NOTIFY_CHANGE_LAST_SET,
    REG_NOTIFY_CHANGE_NAME, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegCloseKey, RegEnumKeyExW,
    RegGetValueW, RegNotifyChangeKeyValue, RegOpenKeyExW,
};
use ::windows::Win32::System::Threading::{
    CreateEventW, INFINITE, OpenProcess, PROCESS_SYNCHRONIZE, SetEvent,
};
use ::windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use ::windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE, EVENT_SYSTEM_FOREGROUND, MSG,
    MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW, QS_ALLINPUT,
    TranslateMessage, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS,
};
use ::windows::core::{HSTRING, PCWSTR, PWSTR};

use crate::signals::{InstalledProgram, Wanted};

/// Процессов под присмотром, не больше: у ожидания Windows предел 63 вместе с остальным.
const MAX_PROCESSES: usize = 40;
/// Где Windows держит список установленных программ.
const UNINSTALL: [(HKEY, &str); 3] = [
    (
        HKEY_LOCAL_MACHINE,
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
    ),
    (
        HKEY_LOCAL_MACHINE,
        r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
    ),
    (
        HKEY_CURRENT_USER,
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
    ),
];
/// Секунд между 1601 и 1970 годом.
const UNIX_EPOCH: i64 = 11_644_473_600;

type Poke = Box<dyn Fn()>;

thread_local! {
    /// Кого будить; колбэк `OUTOFCONTEXT` приходит в поток, поставивший подписку.
    static POKE: RefCell<Option<Poke>> = const { RefCell::new(None) };
}

fn poke() {
    POKE.with(|p| {
        if let Some(f) = p.borrow().as_ref() {
            f();
        }
    });
}

unsafe extern "system" fn on_event(
    _hook: HWINEVENTHOOK,
    event: u32,
    _hwnd: HWND,
    object: i32,
    child: i32,
    _thread: u32,
    _time: u32,
) {
    // Окна, а не их части: каретка, строка меню и элементы списков не считаются.
    if event == EVENT_SYSTEM_FOREGROUND || (object == 0 && child == 0) {
        poke();
    }
}

/// Дескриптор, который закрывается сам.
struct Owned(HANDLE);

// SAFETY: дескриптор события действует во всём процессе, `SetEvent` можно звать из любого потока.
unsafe impl Send for Owned {}
// SAFETY: как выше.
unsafe impl Sync for Owned {}

impl Owned {
    fn event() -> Option<Self> {
        // SAFETY: безымянное событие со сбросом при пробуждении, без особых прав.
        unsafe { CreateEventW(None, false, false, PCWSTR::null()) }
            .ok()
            .map(Self)
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: дескриптор наш и закрывается один раз.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// Слежение за именами в папке.
struct Folder(HANDLE);

impl Folder {
    fn watch(path: &Path) -> Option<Self> {
        // SAFETY: строка живёт на время вызова; подпапки не нужны.
        unsafe {
            FindFirstChangeNotificationW(
                &HSTRING::from(path.to_str()?),
                false,
                FILE_NOTIFY_CHANGE_FILE_NAME,
            )
        }
        .ok()
        .map(Self)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // SAFETY: слежение наше и закрывается один раз.
        unsafe {
            let _ = FindCloseChangeNotification(self.0);
        }
    }
}

/// Открытый раздел реестра (только чтение).
struct Key(HKEY);

impl Key {
    fn open(root: HKEY, path: &str) -> Option<Self> {
        let mut key = HKEY::default();
        // SAFETY: строка и выходная переменная живут на время вызова.
        let got =
            unsafe { RegOpenKeyExW(root, &HSTRING::from(path), None, KEY_READ, &raw mut key) };
        (got == ERROR_SUCCESS).then_some(Self(key))
    }

    /// Попросить сигнал о следующем изменении: одна просьба даёт один сигнал.
    fn notify(&self, event: &Owned) -> bool {
        // SAFETY: раздел и событие живы, пока жив поток слежения.
        let got = unsafe {
            RegNotifyChangeKeyValue(
                self.0,
                true,
                REG_NOTIFY_CHANGE_NAME | REG_NOTIFY_CHANGE_LAST_SET,
                Some(event.0),
                true,
            )
        };
        got == ERROR_SUCCESS
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: раздел открыт нами и закрывается один раз.
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

/// Живое слежение; уходит вместе со своим потоком.
pub(crate) struct Listening {
    stop: Arc<Owned>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Listening {
    fn drop(&mut self) {
        // SAFETY: событие живо, пока жива эта ссылка.
        unsafe {
            let _ = SetEvent(self.stop.0);
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Начать слежение. `None` — поток или событие не создались.
pub(crate) fn listen(wanted: Wanted, poke: impl Fn() + Send + 'static) -> Option<Listening> {
    let stop = Arc::new(Owned::event()?);
    let s = Arc::clone(&stop);
    let thread = std::thread::Builder::new()
        .name("alfred-signals".into())
        .spawn(move || run(&wanted, &s, Box::new(poke)))
        .ok()?;
    Some(Listening {
        stop,
        thread: Some(thread),
    })
}

fn hook(from: u32, to: u32, pid: u32) -> Option<HWINEVENTHOOK> {
    // SAFETY: колбэк живёт весь процесс; `OUTOFCONTEXT` не внедряет код в чужие процессы.
    let h = unsafe {
        SetWinEventHook(
            from,
            to,
            None,
            Some(on_event),
            pid,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        )
    };
    (!h.is_invalid()).then_some(h)
}

fn run(wanted: &Wanted, stop: &Owned, notify: Poke) {
    POKE.with(|p| *p.borrow_mut() = Some(notify));
    let pids = &wanted.pids[..wanted.pids.len().min(MAX_PROCESSES)];
    let mut hooks: Vec<HWINEVENTHOOK> = Vec::new();
    if wanted.windows {
        hooks.extend(hook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, 0));
    }
    // События окон только этих программ: общая подписка будила бы на каждую подсказку.
    hooks.extend(
        pids.iter()
            .filter_map(|p| hook(EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE, *p)),
    );
    let mut processes: Vec<Owned> = pids
        .iter()
        // SAFETY: только право ожидания; дескриптор сразу в RAII.
        .filter_map(|p| unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, *p) }.ok())
        .map(Owned)
        .collect();
    let folder = wanted.folder.as_deref().and_then(Folder::watch);
    let keys: Vec<(Key, Owned)> = if wanted.installs {
        UNINSTALL
            .iter()
            .filter_map(|(root, path)| Some((Key::open(*root, path)?, Owned::event()?)))
            .filter(|(k, e)| k.notify(e))
            .collect()
    } else {
        Vec::new()
    };
    loop {
        // Порядок дескрипторов: остановка, реестр, папка, процессы.
        let mut handles = vec![stop.0];
        handles.extend(keys.iter().map(|(_, e)| e.0));
        handles.extend(folder.iter().map(|f| f.0));
        let first_process = handles.len();
        handles.extend(processes.iter().map(|p| p.0));
        // SAFETY: дескрипторы живы весь цикл, их меньше предела; поток спит до сигнала.
        let woke = unsafe {
            MsgWaitForMultipleObjectsEx(Some(&handles), INFINITE, QS_ALLINPUT, MWMO_INPUTAVAILABLE)
        };
        if woke == WAIT_FAILED {
            break;
        }
        let i = woke.0 as usize;
        if i == 0 {
            break;
        }
        if i >= handles.len() {
            pump();
            continue;
        }
        if i >= first_process {
            // Ушедший процесс сигналит всегда: из списка его надо убрать.
            processes.swap_remove(i - first_process);
        } else if let Some((key, event)) = keys.get(i - 1) {
            if !key.notify(event) {
                break;
            }
        } else if let Some(f) = &folder {
            // SAFETY: слежение живо.
            if unsafe { FindNextChangeNotification(f.0) }.is_err() {
                break;
            }
        }
        poke();
    }
    for h in hooks {
        // SAFETY: подписка поставлена этим же потоком.
        unsafe {
            let _ = UnhookWinEvent(h);
        }
    }
    POKE.with(|p| *p.borrow_mut() = None);
}

/// Раздать накопившиеся сообщения: в них приходят события окон.
fn pump() {
    let mut msg = MSG::default();
    // SAFETY: `msg` живёт на стеке; очередь своего потока.
    unsafe {
        while PeekMessageW(&raw mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&raw const msg);
            DispatchMessageW(&raw const msg);
        }
    }
}

/// Установленные программы: название и когда запись о ней менялась.
pub(crate) fn installed() -> Vec<InstalledProgram> {
    let mut out = Vec::new();
    for (root, path) in UNINSTALL {
        let Some(key) = Key::open(root, path) else {
            continue;
        };
        for i in 0.. {
            let mut name = [0u16; 256];
            let mut len = 256;
            let mut time = FILETIME::default();
            // SAFETY: буфер и его длина согласованы, выходные переменные живут на время вызова.
            let got = unsafe {
                RegEnumKeyExW(
                    key.0,
                    i,
                    Some(PWSTR(name.as_mut_ptr())),
                    &raw mut len,
                    None,
                    None,
                    None,
                    Some(&raw mut time),
                )
            };
            if got != ERROR_SUCCESS {
                break;
            }
            let id = String::from_utf16_lossy(&name[..(len as usize).min(name.len())]);
            // Части Windows и обновления программ хозяин не ставил.
            if number(key.0, &id, "SystemComponent") == Some(1)
                || text(key.0, &id, "ParentKeyName").is_some()
            {
                continue;
            }
            let Some(title) = text(key.0, &id, "DisplayName") else {
                continue;
            };
            let ticks = (i64::from(time.dwHighDateTime) << 32) | i64::from(time.dwLowDateTime);
            out.push(InstalledProgram {
                name: title,
                written: ticks / 10_000_000 - UNIX_EPOCH,
                publisher: text(key.0, &id, "Publisher").unwrap_or_default(),
                folder: crate::signals::own_folder(
                    text(key.0, &id, "InstallLocation").as_deref(),
                    text(key.0, &id, "DisplayIcon").as_deref(),
                ),
                fixed: number(key.0, &id, "NoRemove") == Some(1),
                id,
            });
        }
    }
    out
}

fn text(key: HKEY, sub: &str, value: &str) -> Option<String> {
    let mut buf = [0u16; 256];
    let mut bytes = 512;
    // SAFETY: буфер и его размер в байтах согласованы; только чтение.
    let got = unsafe {
        RegGetValueW(
            key,
            &HSTRING::from(sub),
            &HSTRING::from(value),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&raw mut bytes),
        )
    };
    let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    let s = String::from_utf16_lossy(&buf[..end]).trim().to_owned();
    (got == ERROR_SUCCESS && !s.is_empty()).then_some(s)
}

fn number(key: HKEY, sub: &str, value: &str) -> Option<u32> {
    let mut n = 0u32;
    let mut bytes = 4;
    // SAFETY: число и его размер согласованы; только чтение.
    let got = unsafe {
        RegGetValueW(
            key,
            &HSTRING::from(sub),
            &HSTRING::from(value),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut n).cast()),
            Some(&raw mut bytes),
        )
    };
    (got == ERROR_SUCCESS).then_some(n)
}
