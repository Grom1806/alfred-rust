//! Системные места и питание: страницы настроек, Корзина, диспетчер задач, блокировка, сон,
//! выключение. Адреса и команды только из закрытого списка `SystemOp`.

use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use ::windows::Win32::System::Power::SetSuspendState;
use ::windows::Win32::System::Shutdown::LockWorkStation;
use ::windows::Win32::UI::Shell::{
    SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHERB_NOSOUND, SHEmptyRecycleBinW, SHQUERYRBINFO,
    SHQueryRecycleBinW, ShellExecuteW,
};
use ::windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use ::windows::core::PCWSTR;
use alfred_domain::SystemOp;

use crate::coming::{Coming, Opens};

/// Окно консоли у запущенной команды не показываем.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// Сколько секунд дать до выключения и перезагрузки: хозяин может сказать «отмени» и успеть.
const GRACE: Duration = Duration::from_secs(10);

/// `E_UNEXPECTED` (0x8000FFFF): так отвечает очистка уже пустой Корзины.
const E_UNEXPECTED_CODE: i32 = -0x7FFF_0001;

/// Папки и Корзину показывает Проводник.
const EXPLORER: &str = "explorer.exe";

/// Путь к программе из системной папки, а не по поиску в PATH.
fn system32(name: &str) -> String {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".to_owned());
    format!("{root}\\System32\\{name}")
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// Открыть оболочкой закрытый список (`ms-settings:…`, `shell:RecycleBinFolder`, `taskmgr.exe`).
/// `shows`: чьё окно откроется, его потом вывести вперёд.
fn shell_open(target: &str, shows: &str) -> bool {
    let coming = Coming::before(Opens::Program(shows));
    let (verb, file) = (wide("open"), wide(target));
    // SAFETY: обе строки нуль-терминированы и живут до конца вызова; остальные указатели пусты.
    let rc = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(file.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    let opened = rc.0 as usize > 32;
    if opened {
        coming.bring();
    }
    opened
}

/// Диспетчер задач с правами самого Альфреда. Оболочка подняла бы его до администратора, и такое
/// окно Windows не даёт ни закрыть, ни прочитать: 24.12 хозяин попросил закрыть его и услышал отказ.
/// `RunAsInvoker` это обычная настройка совместимости, прав она не добавляет, а оставляет наши.
fn task_manager() -> bool {
    let exe = system32("taskmgr.exe");
    let coming = Coming::before(Opens::Program("taskmgr.exe"));
    let started = std::process::Command::new(&exe)
        .env("__COMPAT_LAYER", "RunAsInvoker")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    if started.is_err() {
        return shell_open(&exe, "taskmgr.exe");
    }
    coming.bring();
    true
}

/// Во всех Корзинах ничего не лежит. Счёт не прочитался: верим ответу очистки.
fn bin_is_empty() -> bool {
    let mut info = SHQUERYRBINFO {
        cbSize: u32::try_from(size_of::<SHQUERYRBINFO>()).unwrap_or(0),
        ..SHQUERYRBINFO::default()
    };
    // SAFETY: структура живёт до конца вызова, размер заполнен по контракту.
    let read = unsafe { SHQueryRecycleBinW(PCWSTR::null(), &raw mut info) };
    // Поля упакованной структуры читаются копией.
    let items = info.i64NumItems;
    read.is_err() || items == 0
}

/// `shutdown.exe` из системной папки, а не по поиску в PATH.
fn shutdown(args: &[&str]) -> bool {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    let exe = std::path::Path::new(&root)
        .join("System32")
        .join("shutdown.exe");
    Command::new(exe)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Номер выключения, которое сейчас отсчитывает последние секунды.
static SOON: Mutex<Option<u64>> = Mutex::new(None);

fn soon() -> MutexGuard<'static, Option<u64>> {
    SOON.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Выключить через [`GRACE`]. Секунды считаем сами: `shutdown /t` с любым числом больше нуля
/// закрывает программы силой, и несохранённое пропадает, а с нулём они успевают спросить.
fn power_soon(how: &'static str) -> bool {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    *soon() = Some(id);
    let started = std::thread::Builder::new()
        .name("alfred-power".into())
        .spawn(move || {
            std::thread::sleep(GRACE);
            let mine = soon().take_if(|now| *now == id).is_some();
            if mine && !shutdown(&[how, "/t", "0"]) {
                eprintln!("выключение не принято системой");
            }
        })
        .is_ok();
    if !started {
        call_off();
    }
    started
}

/// Снять выключение, пока идут его последние секунды.
pub(crate) fn call_off() -> bool {
    soon().take().is_some()
}

/// Диска нет или в приводе пусто: открывать нечего, а Проводник показал бы своё окно с ошибкой.
fn open_drive(letter: char) -> bool {
    let root = format!("{letter}:\\");
    letter.is_ascii_uppercase()
        && std::path::Path::new(&root).is_dir()
        && shell_open(&root, EXPLORER)
}

/// Исполнить просьбу. `true`: система приняла.
pub(crate) fn run(op: SystemOp) -> bool {
    match op {
        // Это вопрос, а не дело: на него отвечает `load_line`.
        // Это делает сама программа, а не система.
        SystemOp::Load | SystemOp::Autostart(_) => false,
        SystemOp::Settings(page) => shell_open(page.uri(), "systemsettings.exe"),
        SystemOp::RecycleBin => shell_open("shell:RecycleBinFolder", EXPLORER),
        SystemOp::Drive(letter) => open_drive(letter),
        SystemOp::TaskManager => task_manager(),
        SystemOp::EmptyRecycleBin => {
            // SAFETY: без окна-владельца и пути: чистятся все Корзины, окон и звуков нет.
            let r = unsafe {
                SHEmptyRecycleBinW(
                    None,
                    PCWSTR::null(),
                    SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND,
                )
            };
            // Уже пустая Корзина отвечает E_UNEXPECTED: цель достигнута, это не ошибка. Но занятый
            // файл мог остаться, поэтому «очистил» говорим только по пересчёту.
            r.as_ref()
                .err()
                .is_none_or(|e| e.code().0 == E_UNEXPECTED_CODE)
                && bin_is_empty()
        }
        // Окно, которое остаётся, возвращает вперёд исполнитель.
        SystemOp::ShowDesktop | SystemOp::OnlyFront => super::shell_windows::minimize_all(),
        SystemOp::RestoreWindows => super::shell_windows::restore_all(),
        SystemOp::Screenshot => super::shell_windows::screenshot(),
        // SAFETY: вызов без аргументов и указателей.
        SystemOp::Lock => unsafe { LockWorkStation() }.is_ok(),
        // SAFETY: три нулевых флага: усыпляем, не гибернируем и не форсируем.
        SystemOp::Sleep => (unsafe { SetSuspendState(0, 0, 0) }) != 0,
        SystemOp::SignOut => shutdown(&["/l"]),
        SystemOp::Restart => power_soon("/r"),
        SystemOp::Shutdown => power_soon("/s"),
        // Своё снимаем сами; чужое, уже отданное системе, отзывает она.
        SystemOp::AbortShutdown => call_off() || shutdown(&["/a"]),
    }
}
