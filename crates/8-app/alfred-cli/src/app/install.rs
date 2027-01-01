//! Установка сборки в папку хозяина и откат на прошлую.
//!
//! Работающий Альфред не трогается: Windows не даёт переписать запущенный exe, но даёт его
//! переименовать. Новая сборка сначала целиком ложится рядом и проверяется запуском, потом два
//! переименования меняют имена. Запущенный процесс дорабатывает на прежней сборке.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Программы одной сборки: сам Альфред и его лицо. Ставятся и откатываются вместе: сборка без
/// лица остаётся без лица, а не с чужим.
const PARTS: [&str; 2] = [ALFRED, "alfred-matter"];
const ALFRED: &str = "alfred";

/// Файл программы `part` в папке `app`.
fn exe(app: &Path, part: &str) -> PathBuf {
    app.join(format!("{part}{}", std::env::consts::EXE_SUFFIX))
}

fn prev(app: &Path, part: &str) -> PathBuf {
    app.join(format!("{part}.prev.exe"))
}

fn new(app: &Path, part: &str) -> PathBuf {
    app.join(format!("{part}.new.exe"))
}

/// Начало имени прошлых сборок, которые ещё работают и потому не удаляются сразу.
fn old(part: &str) -> String {
    format!("{part}.old-")
}

/// Сколько ждать ответа новой сборки на `--help`.
const TRY: Duration = Duration::from_secs(20);

/// Папка программы внутри папки данных.
pub(crate) fn app_dir(data: &Path) -> PathBuf {
    data.join("app")
}

/// Установленный exe, если он есть.
pub(crate) fn installed(data: &Path) -> Option<PathBuf> {
    Some(exe(&app_dir(data), ALFRED)).filter(|p| p.is_file())
}

/// Стоит ли рядом с Альфредом его лицо.
pub(crate) fn has_face(data: &Path) -> bool {
    PARTS.iter().all(|part| exe(&app_dir(data), part).is_file())
}

/// Чем кончилась установка.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Installed {
    /// Поставлена; есть ли куда откатываться.
    Fresh { can_roll_back: bool },
    /// Эта же сборка уже стоит.
    Same,
}

/// Почему не вышло, словами для хозяина.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Fail {
    /// Рядом идёт другая установка.
    Busy,
    /// Новая сборка не запустилась.
    Broken,
    /// Откатываться не на что.
    NoPrevious,
    Io(io::ErrorKind),
}

impl From<io::Error> for Fail {
    fn from(e: io::Error) -> Self {
        Self::Io(e.kind())
    }
}

impl Fail {
    pub(crate) fn text(&self) -> String {
        match self {
            Self::Busy => "Уже идёт другая установка.".to_owned(),
            Self::Broken => "Новая сборка не запустилась, прежняя осталась на месте.".to_owned(),
            Self::NoPrevious => "Прошлой сборки нет, откатываться не на что.".to_owned(),
            Self::Io(kind) => format!("Не получилось: {kind}. Прежняя сборка осталась на месте."),
        }
    }
}

/// Замок установки: две сразу перепутали бы имена.
fn alone(app: &Path) -> Result<super::instance::Claim, Fail> {
    match super::instance::claim(app, "install") {
        super::instance::Claim::Taken => Err(Fail::Busy),
        mine => Ok(mine),
    }
}

/// Поставить сборку `source`.
pub(crate) fn install(data: &Path, source: &Path) -> Result<Installed, Fail> {
    install_with(data, source, starts)
}

fn install_with(
    data: &Path,
    source: &Path,
    works: impl Fn(&Path) -> bool,
) -> Result<Installed, Fail> {
    let app = app_dir(data);
    fs::create_dir_all(&app)?;
    let _alone = alone(&app)?;
    sweep(&app);
    let mut build = Vec::new();
    for part in PARTS {
        match read_if_any(&beside(source, part))? {
            None if part == ALFRED => return Err(Fail::Io(io::ErrorKind::NotFound)),
            bytes => build.push((part, bytes)),
        }
    }
    let same = |(part, bytes): &(&str, Option<Vec<u8>>)| {
        read_if_any(&exe(&app, part)).is_ok_and(|now| now == *bytes)
    };
    if build.iter().all(same) {
        return Ok(Installed::Same);
    }
    let had = exe(&app, ALFRED).is_file();
    let done = lay(&app, source, &build, works).and_then(|()| {
        let mut moves = Moves::default();
        swap(&app, had, &build, &mut moves).map_err(|e| {
            moves.undo();
            e.into()
        })
    });
    if done.is_err() {
        // Недописанная копия (диск полон) не остаётся лежать.
        for part in PARTS {
            let _ = fs::remove_file(new(&app, part));
        }
    }
    done.map(|()| Installed::Fresh { can_roll_back: had })
}

/// Программа `part` из сборки, чей Альфред лежит в `source`.
fn beside(source: &Path, part: &str) -> PathBuf {
    if part == ALFRED {
        return source.to_owned();
    }
    source.with_file_name(format!("{part}{}", std::env::consts::EXE_SUFFIX))
}

/// Содержимое файла; `None`: файла нет.
fn read_if_any(file: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(file) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        other => other.map(Some),
    }
}

/// Положить новую сборку рядом целиком и проверить её.
fn lay(
    app: &Path,
    source: &Path,
    build: &[(&str, Option<Vec<u8>>)],
    works: impl Fn(&Path) -> bool,
) -> Result<(), Fail> {
    for (part, bytes) in build {
        let fresh = new(app, part);
        let Some(bytes) = bytes else {
            // Остаток прерванной установки не должен сойти за часть этой сборки.
            if fresh.exists() {
                fs::remove_file(fresh)?;
            }
            continue;
        };
        fs::copy(beside(source, part), &fresh)?;
        if fs::read(&fresh)? != *bytes || (*part == ALFRED && !works(&fresh)) {
            return Err(Fail::Broken);
        }
    }
    Ok(())
}

/// Поменять имена: нынешняя сборка становится прошлой, новая нынешней.
fn swap(
    app: &Path,
    had: bool,
    build: &[(&str, Option<Vec<u8>>)],
    moves: &mut Moves,
) -> io::Result<()> {
    for (part, bytes) in build {
        let now = exe(app, part);
        if had || now.is_file() {
            step_aside(app, part)?;
        }
        if now.is_file() {
            moves.go(&now, &prev(app, part))?;
        }
        if bytes.is_some() {
            moves.go(&new(app, part), &now)?;
        }
    }
    Ok(())
}

/// Сделанные переименования: при сбое посередине все возвращаются.
#[derive(Default)]
struct Moves(Vec<(PathBuf, PathBuf)>);

impl Moves {
    fn go(&mut self, from: &Path, to: &Path) -> io::Result<()> {
        fs::rename(from, to)?;
        self.0.push((from.to_owned(), to.to_owned()));
        Ok(())
    }

    fn undo(self) {
        for (from, to) in self.0.into_iter().rev() {
            if let Err(e) = fs::rename(&to, &from) {
                eprintln!("не вернулось на место: {} ({})", from.display(), e.kind());
            }
        }
    }
}

/// Вернуть прошлую сборку. Нынешняя становится прошлой: повторный откат вернёт её.
pub(crate) fn roll_back(data: &Path) -> Result<(), Fail> {
    let app = app_dir(data);
    if !prev(&app, ALFRED).is_file() {
        return Err(Fail::NoPrevious);
    }
    let _alone = alone(&app)?;
    let mut moves = Moves::default();
    trade(&app, &mut moves).map_err(|e| {
        moves.undo();
        e.into()
    })
}

fn trade(app: &Path, moves: &mut Moves) -> io::Result<()> {
    for part in PARTS {
        let (now, before, aside) = (exe(app, part), prev(app, part), new(app, part));
        let had = now.is_file();
        if had {
            let _ = fs::remove_file(&aside);
            moves.go(&now, &aside)?;
        }
        if before.is_file() {
            moves.go(&before, &now)?;
        }
        if had {
            moves.go(&aside, &before)?;
        }
    }
    Ok(())
}

/// Освободить имя прошлой сборки. Ещё работающую удалить нельзя, но можно переименовать.
fn step_aside(app: &Path, part: &str) -> io::Result<()> {
    let prev = prev(app, part);
    if !prev.exists() || fs::remove_file(&prev).is_ok() {
        return Ok(());
    }
    let free = (0..100)
        .map(|n| app.join(format!("{}{n}.exe", old(part))))
        .find(|p| !p.exists())
        .ok_or(io::ErrorKind::AlreadyExists)?;
    fs::rename(prev, free)
}

/// Убрать сборки, которые в прошлый раз ещё работали.
fn sweep(app: &Path) {
    for entry in fs::read_dir(app).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if PARTS.iter().any(|part| name.starts_with(&old(part))) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// Запускается ли сборка вообще: справка без окон и без звука.
fn starts(exe: &Path) -> bool {
    let child = Command::new(exe)
        .arg("--help")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut child) = child else { return false };
    let until = Instant::now() + TRY;
    while Instant::now() < until {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(_) => break,
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_build_is_installed_rolled_back_and_a_broken_one_changes_nothing() {
        let dir = std::env::temp_dir().join(format!("alf-install-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let build = |text: &str| {
            let p = dir.join("build");
            fs::write(&p, text).unwrap();
            p
        };
        let now = || fs::read_to_string(installed(&dir).unwrap()).unwrap();
        let ok = |_: &Path| true;
        assert_eq!(roll_back(&dir), Err(Fail::NoPrevious));
        let fresh = |can_roll_back| Ok(Installed::Fresh { can_roll_back });
        assert_eq!(install_with(&dir, &build("1"), ok), fresh(false));
        assert_eq!(install_with(&dir, &build("2"), ok), fresh(true));
        // Та же сборка ещё раз не съедает прошлую.
        assert_eq!(install_with(&dir, &build("2"), ok), Ok(Installed::Same));
        assert_eq!(
            install_with(&dir, &build("3"), |_| false),
            Err(Fail::Broken)
        );
        assert_eq!(now(), "2");
        roll_back(&dir).unwrap();
        assert_eq!(now(), "1");
        roll_back(&dir).unwrap();
        assert_eq!(now(), "2");
        // Лицо ставится и откатывается вместе с Альфредом.
        let face = exe(&app_dir(&dir), "alfred-matter");
        let source = dir.join(face.file_name().unwrap());
        fs::write(&source, "лицо").unwrap();
        assert_eq!(install_with(&dir, &build("2"), ok), fresh(true));
        assert_eq!(fs::read_to_string(&face).unwrap(), "лицо");
        roll_back(&dir).unwrap();
        assert!(!face.exists());
        roll_back(&dir).unwrap();
        assert!(face.exists());
        // Сбой на второй программе возвращает и первую.
        fs::write(&source, "лицо 2").unwrap();
        fs::remove_file(&face).unwrap();
        fs::create_dir_all(face.join("занято")).unwrap();
        assert!(install_with(&dir, &build("3"), ok).is_err());
        assert_eq!(now(), "2");
        let _ = fs::remove_dir_all(dir);
    }
}
