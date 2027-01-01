//! Запуск и подключение к браузерам: Chromium (CDP) и Firefox (`WebDriver` `BiDi`).
//!
//! Chrome 136 и новее игнорирует `--remote-debugging-port` в профиле по умолчанию, поэтому у Альфреда
//! свой профиль для каждого браузера: `%LOCALAPPDATA%\alfred\profiles\<браузер>`. Браузер запускается
//! один раз; дальше работающий экземпляр переиспользуется, а соединение живёт всё время работы.
//! Chromium стартует с портом 0 и пишет порт в `DevToolsActivePort`; Firefox получает свободный
//! порт от нас, а мы записываем его в файл профиля, чтобы переподключаться без перезапуска.

use std::ffi::OsString;
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::api::Browser;
use crate::bidi::{BidiClient, FirefoxController};
use crate::controller::ChromeController;
use crate::error::WebError;
use crate::kind::{BrowserKind, Protocol, choose};
use crate::port::{DebugEndpoint, parse_devtools_active_port};
use crate::rpc::RpcClient;
use crate::sites::SiteBook;
use crate::ws::{NOBODY, WsTransport};

/// Контроллер поверх настоящего Chromium (оставлен для кода, которому нужен именно CDP).
pub type LiveChrome = ChromeController<RpcClient<WsTransport>>;
/// Контроллер поверх любого настоящего браузера.
pub type LiveBrowser = Box<dyn Browser + Send>;

const PORT_FILE: &str = "DevToolsActivePort";
/// Файл с портом `BiDi` в профиле Firefox Альфреда.
const BIDI_PORT_FILE: &str = "alfred-bidi-port";
/// Файл карт сайтов в профиле браузера Альфреда.
const SITES_FILE: &str = "alfred-sites.jsonl";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
/// Шаг ожидания старта браузера: единственное опрашивание, и оно разовое.
const START_STEP: Duration = Duration::from_millis(25);
/// Сколько ждать старта браузера (25 мс × 600 = 15 с).
const START_STEPS: u32 = 600;

/// Где Альфред держит свою страницу. Сайты, которые хозяин хочет видеть, открываются не здесь, а в его
/// собственном браузере.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Room {
    /// Окно, которое видит хозяин: сайт управления, где он входит сам.
    #[default]
    Window,
    /// Без окна: страницу читает только Альфред. Профиль свой, входов хозяина в нём нет.
    Silent,
}

/// Профиль Альфреда для браузера внутри каталога `LOCALAPPDATA`.
///
/// Для Chrome прежний каталог `alfred\chrome-profile` сохраняется, если он уже есть: в нём входы
/// хозяина на сайты, терять их из-за переименования папки незачем.
pub fn profile_for(local_app_data: &Path, kind: BrowserKind) -> PathBuf {
    let root = local_app_data.join("alfred");
    if kind == BrowserKind::Chrome {
        let legacy = root.join("chrome-profile");
        if legacy.is_dir() {
            return legacy;
        }
    }
    root.join("profiles").join(kind.profile_name())
}

/// Профиль для чтения без окна: один профиль двум запущенным браузерам не открыть.
fn profile_in(local_app_data: &Path, kind: BrowserKind, room: Room) -> PathBuf {
    match room {
        Room::Window => profile_for(local_app_data, kind),
        Room::Silent => local_app_data
            .join("alfred")
            .join("reading")
            .join(kind.profile_name()),
    }
}

/// Довод «без окна» и размер, при котором сайт отдаёт обычную страницу, а не для телефона.
const fn silent_args(protocol: Protocol) -> &'static [&'static str] {
    match protocol {
        Protocol::Cdp => &["--headless=new", "--window-size=1280,900", "--mute-audio"],
        Protocol::Bidi => &["--headless"],
    }
}

/// Аргументы запуска Chromium. Порт 0: браузер сам выберет свободный и запишет в файл профиля.
pub fn chromium_args(profile: &Path) -> Vec<OsString> {
    let mut user_data = OsString::from("--user-data-dir=");
    user_data.push(profile);
    vec![
        OsString::from("--remote-debugging-port=0"),
        user_data,
        OsString::from("--no-first-run"),
        OsString::from("--no-default-browser-check"),
    ]
}

/// Аргументы запуска Firefox: свой профиль, свой экземпляр, порт `BiDi`.
pub fn firefox_args(profile: &Path, port: u16) -> Vec<OsString> {
    vec![
        OsString::from(format!("--remote-debugging-port={port}")),
        OsString::from("--profile"),
        profile.as_os_str().to_owned(),
        OsString::from("--no-remote"),
    ]
}

/// Настройки Firefox Альфреда: без приветствий и вопроса «сделать браузером по умолчанию».
const FIREFOX_USER_JS: &str = "user_pref(\"browser.shell.checkDefaultBrowser\", false);\n\
user_pref(\"browser.aboutwelcome.enabled\", false);\n\
user_pref(\"browser.startup.homepage_override.mstone\", \"ignore\");\n\
user_pref(\"datareporting.policy.dataSubmissionPolicyBypassNotification\", true);\n";

/// Прочитать файл порта Chromium из профиля.
pub fn read_endpoint(profile: &Path) -> Result<DebugEndpoint, WebError> {
    let content = std::fs::read_to_string(profile.join(PORT_FILE))
        .map_err(|_| WebError::Unavailable("браузер Альфреда не запущен"))?;
    parse_devtools_active_port(&content)
}

/// Прочитать порт `BiDi` Firefox из профиля.
pub fn read_bidi_endpoint(profile: &Path) -> Result<DebugEndpoint, WebError> {
    let content = std::fs::read_to_string(profile.join(BIDI_PORT_FILE))
        .map_err(|_| WebError::Unavailable("Firefox Альфреда не запущен"))?;
    let port: u16 = content
        .trim()
        .parse()
        .ok()
        .filter(|p| *p != 0)
        .ok_or(WebError::Protocol("порт BiDi"))?;
    Ok(DebugEndpoint {
        port,
        path: "/session".into(),
    })
}

/// Карты сайтов этого браузера: файл в его профиле Альфреда.
fn sites(profile: &Path) -> SiteBook {
    SiteBook::open(profile.join(SITES_FILE))
}

/// Подключиться к уже работающему браузеру с этим профилем (на любой ОС).
pub fn attach_kind(profile: &Path, kind: BrowserKind) -> Result<LiveBrowser, WebError> {
    match kind.protocol() {
        Protocol::Cdp => {
            let endpoint = read_endpoint(profile)?;
            let transport = WsTransport::connect(&endpoint, CONNECT_TIMEOUT)?;
            Ok(Box::new(
                ChromeController::new(RpcClient::new(transport)).with_sites(sites(profile)),
            ))
        }
        Protocol::Bidi => {
            let endpoint = read_bidi_endpoint(profile)?;
            let transport = WsTransport::connect(&endpoint, CONNECT_TIMEOUT)?;
            let mut client = BidiClient::new(transport);
            client.open_session()?;
            Ok(Box::new(
                FirefoxController::new(client).with_sites(sites(profile)),
            ))
        }
    }
}

/// Подключиться к работающему Chromium с этим профилем (как раньше, для Chrome).
pub fn attach(profile: &Path) -> Result<LiveChrome, WebError> {
    let endpoint = read_endpoint(profile)?;
    let transport = WsTransport::connect(&endpoint, CONNECT_TIMEOUT)?;
    Ok(ChromeController::new(RpcClient::new(transport)))
}

/// Свободный порт на 127.0.0.1 для Firefox (узнаём у системы и отпускаем).
fn free_port() -> Result<u16, WebError> {
    TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .and_then(|l| l.local_addr())
        .map(|a| a.port())
        .map_err(|_| WebError::Io("свободный порт"))
}

/// Возможные места файла браузера: корни берутся из переменных окружения через `env`.
pub fn candidate_paths(kind: BrowserKind, env: &dyn Fn(&str) -> Option<PathBuf>) -> Vec<PathBuf> {
    kind.install_tails()
        .iter()
        .filter_map(|(var, tail)| env(var).map(|base| base.join(tail)))
        .collect()
}

/// Выбор браузера для просьбы: названный, иначе по умолчанию в системе, иначе Chrome.
/// Реестр читается только на Windows; в других системах выбор остаётся Chrome.
pub fn resolve(named: Option<BrowserKind>) -> BrowserKind {
    if named.is_some() {
        return choose(named, None, &[]);
    }
    choose(None, default_browser(), &installed_browsers())
}

/// Установленные браузеры (Windows; в других системах пусто).
pub fn installed_browsers() -> Vec<BrowserKind> {
    #[cfg(windows)]
    {
        BrowserKind::ALL
            .into_iter()
            .filter(|k| sys::find_exe(*k).is_some())
            .collect()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

/// Браузер по умолчанию для ссылок `http` (Windows: `UserChoice` в реестре, только чтение).
pub fn default_browser() -> Option<BrowserKind> {
    #[cfg(windows)]
    {
        win::default_prog_id().and_then(|p| BrowserKind::from_prog_id(&p))
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Стоит ли такой браузер у хозяина.
pub fn installed(kind: BrowserKind) -> Option<PathBuf> {
    sys::find_exe(kind)
}

/// Страница, которую Альфред открывал раньше, по словам о ней. Браузер ради этого не запускается.
pub fn visited(kind: BrowserKind, words: &str) -> Option<String> {
    let local = PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
    [Room::Window, Room::Silent]
        .iter()
        .find_map(|room| sites(&profile_in(&local, kind, *room)).find_visit(words))
}

/// Подключиться к работающему браузеру, а без `start` не запускать. `started` получает номер
/// запущенного процесса. Не на Windows браузер не находится, и ответ честный: `Unavailable`.
pub fn launch_or_attach(
    kind: BrowserKind,
    room: Room,
    start: bool,
    started: &dyn Fn(u32),
) -> Result<LiveBrowser, WebError> {
    let local = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .ok_or(WebError::Unavailable("нет LOCALAPPDATA"))?;
    let profile = profile_in(&local, kind, room);
    let gone = match attach_kind(&profile, kind) {
        Ok(b) => return Ok(b),
        Err(e) => e == NOBODY,
    };
    if !start {
        return Err(WebError::NoTab);
    }
    let exe = sys::find_exe(kind).ok_or(WebError::Unavailable("браузер не установлен"))?;
    std::fs::create_dir_all(&profile).map_err(|_| WebError::Io("каталог профиля"))?;
    let mut args = match kind.protocol() {
        Protocol::Cdp => {
            // Файл порта остался от закрытого браузера: убираем, чтобы не принять его за живой.
            // Если на порту кто-то есть, это завис на миг сам браузер. Второго файла он не
            // напишет, и без этого к нему было бы не подключиться до его перезапуска.
            if gone {
                let _ = std::fs::remove_file(profile.join(PORT_FILE));
            }
            chromium_args(&profile)
        }
        Protocol::Bidi => {
            let user_js = profile.join("user.js");
            if !user_js.exists() {
                let _ = std::fs::write(&user_js, FIREFOX_USER_JS);
            }
            let port = free_port()?;
            std::fs::write(profile.join(BIDI_PORT_FILE), port.to_string())
                .map_err(|_| WebError::Io("порт BiDi"))?;
            firefox_args(&profile, port)
        }
    };
    if room == Room::Silent {
        args.extend(silent_args(kind.protocol()).iter().map(OsString::from));
    }
    sys::spawn(&exe, &args, started)?;
    for _ in 0..START_STEPS {
        if let Ok(b) = attach_kind(&profile, kind) {
            return Ok(b);
        }
        std::thread::sleep(START_STEP);
    }
    Err(WebError::Timeout("запуск браузера"))
}

/// Не Windows: браузеры не ищем и не запускаем.
#[cfg(not(windows))]
mod sys {
    use std::ffi::OsString;
    use std::path::{Path, PathBuf};

    use super::BrowserKind;
    use crate::error::WebError;

    pub(super) fn find_exe(_kind: BrowserKind) -> Option<PathBuf> {
        None
    }

    pub(super) fn spawn(_exe: &Path, _args: &[OsString], _: &dyn Fn(u32)) -> Result<(), WebError> {
        Err(WebError::Unavailable(
            "запуск браузера поддержан только в Windows",
        ))
    }
}

#[cfg(windows)]
use win as sys;

#[cfg(windows)]
mod win {
    use std::ffi::OsString;
    use std::os::windows::process::CommandExt;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};

    use super::{BrowserKind, candidate_paths};
    use crate::error::WebError;
    use crate::kind::{parse_reg_default_value, parse_reg_value};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

    /// Вывод `reg query` (только чтение) или `None`.
    fn reg_query(args: &[&str]) -> Option<String> {
        let out = Command::new("reg")
            .arg("query")
            .args(args)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .ok()?;
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
    }

    /// `ProgId` обработчика ссылок `http` у хозяина.
    pub(super) fn default_prog_id() -> Option<String> {
        let out = reg_query(&[
            r"HKCU\Software\Microsoft\Windows\Shell\Associations\UrlAssociations\http\UserChoice",
            "/v",
            "ProgId",
        ])?;
        parse_reg_value(&out, "ProgId")
    }

    /// Путь к браузеру: сначала обычные места (быстро), затем реестр `App Paths`.
    pub(super) fn find_exe(kind: BrowserKind) -> Option<PathBuf> {
        let env = |name: &str| std::env::var_os(name).map(PathBuf::from);
        if let Some(p) = candidate_paths(kind, &env)
            .into_iter()
            .find(|p| p.is_file())
        {
            return Some(p);
        }
        let key = format!(
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\{}",
            kind.exe_name()
        );
        for hive in ["HKLM", "HKCU"] {
            let found = reg_query(&[&format!(r"{hive}\{key}"), "/ve"])
                .and_then(|o| parse_reg_default_value(&o))
                .filter(|p| p.is_file());
            if found.is_some() {
                return found;
            }
        }
        None
    }

    /// Запустить отдельным процессом. Номер нужен тому, кто решает, пережить ли браузеру Альфреда; пока
    /// `started` работает, процесс мы держим, и номер не достанется чужому.
    #[allow(clippy::zombie_processes)]
    pub(super) fn spawn(
        exe: &Path,
        args: &[OsString],
        started: &dyn Fn(u32),
    ) -> Result<(), WebError> {
        let mut cmd = Command::new(exe);
        // Браузер не наследует секреты Альфреда и ключи API.
        alfred_env::scrub_all_secrets(&mut cmd);
        cmd.args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP)
            .spawn()
            .map(|child| started(child.id()))
            .map_err(|_| WebError::Unavailable("браузер не запустился"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(a: &[OsString]) -> Vec<String> {
        a.iter().map(|s| s.to_string_lossy().into_owned()).collect()
    }

    fn tmp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("alfred-web-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn reading_without_a_window_has_its_own_profile_and_no_window() {
        let local = tmp("rooms");
        for k in BrowserKind::ALL {
            assert_ne!(
                profile_in(&local, k, Room::Window),
                profile_in(&local, k, Room::Silent)
            );
            let hides = |a: &&str| a.starts_with("--headless");
            assert!(silent_args(k.protocol()).iter().any(hides));
        }
    }

    #[test]
    fn profiles_are_separate_per_browser() {
        let local = tmp("profiles");
        let mut seen = Vec::new();
        for k in BrowserKind::ALL {
            let p = profile_for(&local, k);
            assert!(
                p.ends_with(Path::new("profiles").join(k.profile_name())),
                "{p:?}"
            );
            seen.push(p);
        }
        seen.sort();
        seen.dedup();
        assert_eq!(seen.len(), BrowserKind::ALL.len());
        // прежний профиль Chrome сохраняется, чтобы не потерять входы на сайты
        std::fs::create_dir_all(local.join("alfred").join("chrome-profile")).unwrap();
        assert!(profile_for(&local, BrowserKind::Chrome).ends_with("chrome-profile"));
        assert!(
            profile_for(&local, BrowserKind::Edge).ends_with(Path::new("profiles").join("edge"))
        );
        std::fs::remove_dir_all(&local).unwrap();
    }

    #[test]
    fn chromium_args_have_port_zero_profile_and_flags() {
        let a = strings(&chromium_args(Path::new("/p")));
        assert!(a.contains(&"--remote-debugging-port=0".to_owned()));
        assert!(a.contains(&"--user-data-dir=/p".to_owned()));
        assert!(a.contains(&"--no-first-run".to_owned()));
        assert!(a.contains(&"--no-default-browser-check".to_owned()));
    }

    #[test]
    fn firefox_args_have_port_profile_and_own_instance() {
        let a = strings(&firefox_args(Path::new("/p"), 4444));
        assert_eq!(
            a,
            [
                "--remote-debugging-port=4444",
                "--profile",
                "/p",
                "--no-remote"
            ]
        );
        assert!(FIREFOX_USER_JS.contains("checkDefaultBrowser"));
    }

    #[test]
    fn read_endpoints_from_profile_dir() {
        let dir = tmp("endpoint");
        assert!(matches!(read_endpoint(&dir), Err(WebError::Unavailable(_))));
        assert!(matches!(
            read_bidi_endpoint(&dir),
            Err(WebError::Unavailable(_))
        ));
        std::fs::write(dir.join(PORT_FILE), "40123\n/devtools/browser/abc\n").unwrap();
        assert_eq!(read_endpoint(&dir).unwrap().port, 40123);
        std::fs::write(dir.join(BIDI_PORT_FILE), "40555\n").unwrap();
        let e = read_bidi_endpoint(&dir).unwrap();
        assert_eq!((e.port, &*e.path), (40555, "/session"));
        assert_eq!(e.ws_url(), "ws://127.0.0.1:40555/session");
        std::fs::write(dir.join(BIDI_PORT_FILE), "0").unwrap();
        assert!(read_bidi_endpoint(&dir).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn free_port_is_usable() {
        let p = free_port().unwrap();
        assert!(p > 0);
    }

    #[test]
    fn candidate_paths_use_env_roots() {
        let env = |n: &str| match n {
            "PROGRAMFILES" => Some(PathBuf::from("/pf")),
            "LOCALAPPDATA" => Some(PathBuf::from("/la")),
            _ => None,
        };
        let ff = candidate_paths(BrowserKind::Firefox, &env);
        assert_eq!(ff.len(), 1);
        assert!(ff[0].starts_with("/pf"));
        let ya = candidate_paths(BrowserKind::Yandex, &env);
        assert!(ya.iter().any(|p| p.starts_with("/la")));
        for k in BrowserKind::ALL {
            let all = |_: &str| Some(PathBuf::from("/x"));
            assert!(!candidate_paths(k, &all).is_empty());
        }
    }

    #[test]
    fn named_browser_wins_without_registry() {
        assert_eq!(resolve(Some(BrowserKind::Edge)), BrowserKind::Edge);
    }

    #[cfg(not(windows))]
    #[test]
    fn launch_unavailable_off_windows() {
        for k in BrowserKind::ALL {
            assert!(matches!(
                launch_or_attach(k, Room::Silent, true, &|_| ()),
                Err(WebError::Unavailable(_))
            ));
        }
        assert_eq!(resolve(None), BrowserKind::Chrome);
    }

    #[test]
    fn a_frozen_browser_is_not_taken_for_a_closed_one() {
        let dir = tmp("frozen");
        let busy = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = busy.local_addr().unwrap().port();
        std::fs::write(
            dir.join(PORT_FILE),
            format!("{port}\n/devtools/browser/a\n"),
        )
        .unwrap();
        let answer = attach_kind(&dir, BrowserKind::Chrome).err();
        assert!(answer.is_some() && answer != Some(NOBODY), "{answer:?}");
        drop(busy);
        assert_eq!(attach_kind(&dir, BrowserKind::Chrome).err(), Some(NOBODY));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn attach_without_port_file_is_unavailable() {
        let dir = tmp("attach");
        for k in [BrowserKind::Chrome, BrowserKind::Firefox] {
            assert!(matches!(
                attach_kind(&dir, k),
                Err(WebError::Unavailable(_))
            ));
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
