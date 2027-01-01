//! Плагин Figma: ключ, сервер, задание от мозга и `alfred --figma-test`.
//!
//! Ни тема, ни содержимое макета в журнал не пишутся.

use std::hash::{BuildHasher as _, RandomState};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use alfred_figma::{Hub, PORT};

fn print(text: &str) {
    let _ = crate::setup::out::print_line(text);
}

/// Случайные 32 шестнадцатеричных знака: ключи `RandomState` берутся у системы.
fn new_token() -> String {
    let part = |salt: u8| RandomState::new().hash_one((salt, SystemTime::now()));
    format!("{:016x}{:016x}", part(1), part(2))
}

/// Ключ плагина из папки данных; нет — создать.
fn token_in(dir: &Path) -> std::io::Result<String> {
    let path = dir.join("figma-token");
    if let Ok(text) = std::fs::read_to_string(&path) {
        let token = text.trim();
        if token.len() == 32 && token.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Ok(token.to_owned());
        }
    }
    std::fs::create_dir_all(dir)?;
    let token = new_token();
    let mut open = std::fs::OpenOptions::new();
    open.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
    open.open(&path)?.write_all(token.as_bytes())?;
    Ok(token)
}

/// Запустить сервер плагина; вернуть и ключ.
pub(crate) fn listen() -> Result<(Hub, String), &'static str> {
    let dir = crate::setup::data::process_data_dir().ok_or("нет папки данных")?;
    let token = token_in(&dir).map_err(|_| "не записать ключ плагина")?;
    let hub = Hub::listen(PORT, token.clone())
        .map_err(|_| "порт 47821 занят: закройте другого Альфреда")?;
    Ok((hub, token))
}

/// Сохранить PNG в «Изображения\\Alfred».
fn save_png(png: &[u8]) -> Option<PathBuf> {
    let dir = alfred_files::KnownFolder::Pictures
        .resolve()?
        .join("Alfred");
    std::fs::create_dir_all(&dir).ok()?;
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let path = dir.join(format!("figma-{time}.png"));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .ok()?;
    file.write_all(png).ok()?;
    Some(path)
}

/// Просьба мозгу, проверка (один повтор) и выполнение в плагине.
#[cfg(all(windows, feature = "brain"))]
pub(crate) fn design(
    hub: &Hub,
    topic: &str,
    cancel: &dyn Fn() -> bool,
) -> Result<alfred_exec::Drew, alfred_exec::HandsError> {
    use alfred_exec::{Drew, HandsError};

    let system = alfred_plan::design_system();
    let mut why: Option<String> = None;
    let mut spec = None;
    for _ in 0..2 {
        let user = alfred_plan::design_user(topic, why.as_deref());
        let reply = crate::commands::draw::ask_brain(&system, &user, cancel);
        if cancel() {
            return Ok(Drew::Stopped);
        }
        let reply = reply.ok_or(HandsError::Failed("мозг не дал макет"))?;
        match alfred_figma::parse_reply(&reply) {
            Ok(ok) => {
                spec = Some(ok);
                break;
            }
            Err(e) => why = Some(e.to_string()),
        }
    }
    let spec = spec.ok_or(HandsError::Failed("макет не прошёл проверку"))?;
    // Пока мозг думал, плагин мог переподключиться.
    if !hub.connected(Duration::from_secs(3)) {
        return Err(HandsError::Failed("плагин Figma отключился"));
    }
    match hub.run(&spec, cancel) {
        Ok(out) if out.done > 0 => {
            for png in &out.pngs {
                let _ = save_png(png);
            }
            Ok(Drew::Built {
                failed: out.failed.len(),
            })
        }
        Ok(_) => Err(HandsError::Failed("Figma не приняла макет")),
        Err(alfred_figma::JobError::Cancelled) => Ok(Drew::Stopped),
        Err(_) => Err(HandsError::Failed("плагин Figma не ответил")),
    }
}

fn test() -> Result<String, String> {
    let spec = alfred_figma::sample().map_err(|e| e.to_string())?;
    let (hub, token) = listen()?;
    print(&format!(
        "figma-test: ключ плагина: {token}\n\
         figma-test: запустите в Figma: Plugins → Development → Alfred (жду 2 минуты)"
    ));
    if !hub.connected(Duration::from_mins(2)) {
        return Err("плагин не подключился".to_owned());
    }
    let out = hub.run(&spec, &|| false).map_err(|e| e.to_string())?;
    for (i, why) in &out.failed {
        print(&format!("figma-test: операция {i}: {why}"));
    }
    for png in &out.pngs {
        if let Some(path) = save_png(png) {
            print(&format!("figma-test: PNG: {}", path.display()));
        }
    }
    let summary = format!("выполнено {} из {}", out.done, spec.ops.len());
    if out.failed.is_empty() && out.done == spec.ops.len() {
        Ok(summary)
    } else {
        Err(summary)
    }
}

/// `alfred --figma-test`.
pub(crate) fn run_test() -> ExitCode {
    match test() {
        Ok(text) => {
            print(&format!("figma-test: {text}"));
            ExitCode::SUCCESS
        }
        Err(why) => {
            print(&format!("figma-test: не вышло: {why}"));
            ExitCode::FAILURE
        }
    }
}
