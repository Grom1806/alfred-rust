//! Открыть адрес в браузере хозяина: в том, что впереди, или в браузере по умолчанию.

use std::process::{Command, Stdio};

use ::windows::Win32::UI::Shell::ShellExecuteW;
use ::windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use ::windows::core::PCWSTR;

use super::coming::handler;
use super::{command_line, exe_path, foreground_root};
use crate::browser_run::{same_browser, window_flag};

/// Открыть `url` вкладкой в браузере, окно которого впереди. `false`: впереди
/// не браузер или он не запустился. Адрес обязан быть проверенным http(s).
pub(crate) fn open_url_in_front(url: &str) -> bool {
    in_front().is_some_and(|(exe, args)| spawn(&exe, &args, url))
}

/// Открыть `url` в новом окне, `private`: в частном. Браузер тот, что впереди (`front`), или тот,
/// что открывает ссылки. `false`: окна не будет. Адрес обязан быть проверенным http(s).
pub(crate) fn open_url_in_window(url: &str, private: bool, front: bool) -> bool {
    let run = if front {
        in_front()
    } else {
        handler("https", true).and_then(|exe| same_browser(exe, ""))
    };
    run.is_some_and(|(exe, mut args)| {
        args.push(window_flag(&exe, private).to_owned());
        spawn(&exe, &args, url)
    })
}

/// Открыть `url` вкладкой в браузере с этим файлом, профиль обычный.
pub(crate) fn open_url_with(exe: &std::path::Path, url: &str) -> bool {
    exe.to_str().is_some_and(|exe| spawn(exe, &[], url))
}

/// Браузер впереди: его файл и папка данных.
fn in_front() -> Option<(String, Vec<String>)> {
    let pid = foreground_root()?.pid;
    same_browser(exe_path(pid)?, &command_line(pid)?)
}

fn spawn(exe: &str, args: &[String], url: &str) -> bool {
    // Работающий браузер забирает адрес себе, а запущенный для этого процесс сразу кончается.
    let mut cmd = Command::new(exe);
    // Ключи Альфреда браузеру хозяина не достаются.
    alfred_env::scrub_all_secrets(&mut cmd);
    cmd.args(args)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .is_ok()
}

/// Передать `url` оболочке (`open`): её обработчик http(s) — браузер по умолчанию со своим
/// профилем хозяина. Уже работающий браузер сам открывает вкладку в своём окне. Возврат —
/// «оболочка приняла», страница может ещё грузиться. Адрес обязан быть проверенным http(s).
pub(crate) fn open_url(url: &str) -> bool {
    let verb: Vec<u16> = "open\0".encode_utf16().collect();
    let mut file: Vec<u16> = url.encode_utf16().collect();
    file.push(0);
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
    // Успех — значение больше 32 (старый контракт `ShellExecute`).
    rc.0 as usize > 32
}
