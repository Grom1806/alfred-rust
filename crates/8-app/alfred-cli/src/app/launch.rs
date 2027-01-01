//! С чем запускать установленного Альфреда: флаги и настройки окружения одним файлом
//! `start.txt`. Ключи и пароли в файл не пишутся никогда.

use std::io::Write as _;
use std::path::Path;

/// Флаги самой установки и запуска: в сохранённую строку они не идут.
const OWN_FLAGS: [&str; 4] = ["--install", "--rollback", "--start", "--guard"];
/// Флаги, чьё значение это путь: программа стартует из другой папки, путь нужен полный.
const PATH_FLAGS: [&str; 4] = ["--journal", "--gigastt", "--gigastt-models", "--old-alfred"];
/// Переменные одного запуска, а не настройки.
const PASSING: [&str; 2] = ["ALFRED_RUN", super::guard::RAISED];

/// Сохранённый запуск.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Launch {
    pub(crate) args: Vec<String>,
    pub(crate) env: Vec<(String, String)>,
}

/// Строка запуска без флагов установки: их дочернему процессу не передают.
pub(crate) fn work_args(raw: impl Iterator<Item = String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut raw = raw;
    while let Some(arg) = raw.next() {
        if arg == "--autostart" {
            raw.next();
        } else if out.last().is_some_and(|f| PATH_FLAGS.contains(&f.as_str())) {
            let full = std::path::absolute(&arg)
                .ok()
                .and_then(|p| p.into_os_string().into_string().ok());
            out.push(full.unwrap_or(arg));
        } else if !OWN_FLAGS.contains(&arg.as_str()) {
            out.push(arg);
        }
    }
    out
}

impl Launch {
    /// Нынешний запуск и имена переменных, которые в файл не попадут: в них ключи.
    pub(crate) fn current() -> (Self, Vec<String>) {
        Self::of(work_args(std::env::args().skip(1)), std::env::vars_os())
    }

    fn of(
        args: Vec<String>,
        vars: impl Iterator<Item = (std::ffi::OsString, std::ffi::OsString)>,
    ) -> (Self, Vec<String>) {
        let (mut env, mut secret) = (Vec::new(), Vec::new());
        for (k, v) in vars {
            let (Ok(k), Ok(v)) = (k.into_string(), v.into_string()) else {
                continue;
            };
            if !k.starts_with("ALFRED_") || PASSING.contains(&k.as_str()) {
                continue;
            }
            // Пароль бывает и внутри адреса: `http://имя:пароль@хост`.
            if alfred_env::is_alfred_secret(&k) || v.contains('@') {
                secret.push(k);
            } else {
                env.push((k, v));
            }
        }
        env.sort();
        secret.sort();
        (Self { args, env }, secret)
    }

    /// Есть ли в запуске работа, которую держат постоянно.
    pub(crate) fn is_lasting(&self) -> bool {
        self.args
            .iter()
            .any(|a| a == "--voice" || a == "--telegram")
    }

    pub(crate) fn load(app: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(app.join("start.txt")).ok()?;
        let mut out = Self::default();
        for line in text.lines() {
            if let Some(a) = line.strip_prefix("arg=") {
                out.args.push(a.to_owned());
            } else if let Some((k, v)) = line.strip_prefix("env=").and_then(|e| e.split_once('=')) {
                out.env.push((k.to_owned(), v.to_owned()));
            }
        }
        out.is_lasting().then_some(out)
    }

    /// Записать целиком или не тронуть прежний файл.
    pub(crate) fn save(&self, app: &Path) -> std::io::Result<()> {
        let mut text = String::new();
        for a in &self.args {
            text.extend(["arg=", a, "\n"]);
        }
        for (k, v) in &self.env {
            text.extend(["env=", k, "=", v, "\n"]);
        }
        let lines = self.args.len() + self.env.len();
        if text.lines().count() != lines {
            return Err(std::io::ErrorKind::InvalidInput.into());
        }
        std::fs::create_dir_all(app)?;
        let fresh = app.join("start.new");
        let mut f = std::fs::File::create(&fresh)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(fresh, app.join("start.txt"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_launch_survives_the_file_without_keys_and_own_flags() {
        let raw = ["--install", "--voice", "--autostart", "on", "--brain"];
        let args = work_args(raw.iter().map(|s| (*s).to_owned()));
        assert_eq!(args, ["--voice", "--brain"]);
        let vars = [
            ("ALFRED_GIGASTT", r"C:\слух\gigastt.exe"),
            ("ALFRED_ELEVEN_KEY", "секрет"),
            ("ALFRED_WHISPER_URL", "http://a:b@host:1"),
            ("ALFRED_RUN", "test"),
            ("PATH", "x"),
        ];
        let (launch, secret) = Launch::of(args, vars.iter().map(|(k, v)| (k.into(), v.into())));
        assert_eq!(secret, ["ALFRED_ELEVEN_KEY", "ALFRED_WHISPER_URL"]);
        assert_eq!(launch.env.len(), 1);
        let dir = std::env::temp_dir().join(format!("alf-launch-{}", std::process::id()));
        launch.save(&dir).unwrap();
        assert_eq!(Launch::load(&dir), Some(launch));
        let _ = std::fs::remove_dir_all(dir);
    }
}
