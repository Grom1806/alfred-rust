//! Запуск `winget` без окна и без вопросов.

use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use alfred_domain::{CancelToken, PackSource, Package, Target};

use crate::PackError;
use crate::choose::{Choice, NAMES, close, label, owner, shown, sure};
use crate::table::{Row, is_id, publisher, rows};

/// Первый поиск обновляет каталог, это до полуминуты.
const SEARCH: Duration = Duration::from_secs(45);
/// Дольше установку не ждём; сама она продолжается.
const INSTALL: Duration = Duration::from_mins(45);
const STEP: Duration = Duration::from_millis(100);
/// Потолок вывода поиска.
const MAX_OUTPUT: u64 = 1024 * 1024;
/// Самое длинное имя программы, знаков.
const MAX_NAME: usize = 80;

/// Коды выхода `winget` (`returnCodes.md` проекта winget-cli).
pub(crate) const NO_PACKAGE: i32 = -1_978_335_212;

/// Чем кончилась установка.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// Стоит.
    Installed,
    /// Уже стояла.
    Already,
    /// Программа удаления закончила. Ушла ли сама программа, видно по списку установленных.
    Removed,
    /// Не вышло: почему, словами для хозяина.
    Failed(&'static str),
    /// Не дождались или потеряли из виду.
    Unknown,
}

/// Полный путь: из PATH не берём, чтобы подложенный файл не запустился. Это псевдоним Магазина,
/// обычная проверка «есть ли файл» его не видит.
fn exe() -> Option<PathBuf> {
    let path = PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
        .join("Microsoft")
        .join("WindowsApps")
        .join("winget.exe");
    std::fs::symlink_metadata(&path).ok().map(|_| path)
}

fn start(args: &[&str], out: Stdio) -> Result<Child, PackError> {
    let mut cmd = Command::new(exe().ok_or(PackError::Absent)?);
    cmd.args(args)
        .args(["--accept-source-agreements", "--disable-interactivity"])
        .stdin(Stdio::null())
        .stdout(out)
        .stderr(Stdio::null());
    alfred_env::scrub_all_secrets(&mut cmd);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: никаких мигающих консолей.
        cmd.creation_flags(0x0800_0000);
    }
    cmd.spawn().map_err(|_| PackError::Absent)
}

const fn source_name(source: PackSource) -> &'static str {
    match source {
        PackSource::Winget | PackSource::Listed | PackSource::Packaged => "winget",
        PackSource::Store => "msstore",
    }
}

/// Ответ `winget` текстом. `None`: такого пакета нет.
fn ask(args: &[&str], stop: &CancelToken) -> Result<Option<String>, PackError> {
    let mut child = start(args, Stdio::piped())?;
    let Some(out) = child.stdout.take() else {
        let _ = child.kill();
        return Err(PackError::Closed);
    };
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let read = out.take(MAX_OUTPUT).read_to_end(&mut buf);
        let _ = tx.send(read.map(|_| buf));
    });
    let until = Instant::now() + SEARCH;
    let buf = loop {
        match rx.recv_timeout(STEP) {
            Ok(read) => break read.map_err(|_| PackError::Closed),
            Err(mpsc::RecvTimeoutError::Disconnected) => break Err(PackError::Closed),
            Err(_) if stop.is_cancelled() => break Err(PackError::Cancelled),
            Err(_) if Instant::now() >= until => break Err(PackError::Slow),
            Err(_) => {}
        }
    };
    if buf.is_err() {
        let _ = child.kill();
    }
    let ended = child.wait();
    let buf = buf?;
    match ended.ok().and_then(|s| s.code()) {
        Some(0) => Ok(Some(String::from_utf8_lossy(&buf).into_owned())),
        Some(NO_PACKAGE) => Ok(None),
        _ => Err(PackError::Closed),
    }
}

/// Один поиск. Пустой список: ничего не нашлось.
fn search(what: [&str; 2], source: PackSource, stop: &CancelToken) -> Result<Vec<Row>, PackError> {
    let args = ["search", what[0], what[1], "--source", source_name(source)];
    let text = ask(&args, stop)?;
    Ok(text.map_or_else(Vec::new, |t| rows(&t, source)))
}

/// Издатель пакета. Номер в Магазине ничего о нём не говорит, поэтому там спрашиваем страницу.
fn publisher_of(id: &str, source: PackSource, stop: &CancelToken) -> Option<String> {
    if source == PackSource::Winget {
        return owner(id).map(str::to_owned);
    }
    let args = [
        "show",
        "--id",
        id,
        "--exact",
        "--source",
        source_name(source),
    ];
    let page = ask(&args, stop).ok().flatten()?;
    publisher(&page).map(str::to_owned)
}

/// Найти программу по имени. Сначала каталог winget, потом Магазин Microsoft, и там только по
/// точному названию.
///
/// # Errors
/// [`PackError`], если `winget` нет или каталог не ответил.
pub fn find(name: &str, stop: &CancelToken) -> Result<Choice, PackError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME || name.chars().any(char::is_control) {
        return Ok(Choice::Nothing);
    }
    // «obs studio» и «7 zip» в каталоге бывают записаны слитно.
    let glued: String = name.split_whitespace().collect();
    let glued = (glued != name).then_some(&*glued);
    let mut near = None;
    for query in [Some(name), glued].into_iter().flatten() {
        let found = search(["--query", query], PackSource::Winget, stop)?;
        if let Some(choice) = choice(&sure(&found, query, false), PackSource::Winget, stop) {
            return Ok(choice);
        }
        near = near.or_else(|| Some((found, query)).filter(|(f, _)| !f.is_empty()));
    }
    let key = if is_id(name, PackSource::Store) {
        "--id"
    } else {
        "--query"
    };
    let store = match search([key, name], PackSource::Store, stop) {
        Err(PackError::Cancelled) => return Err(PackError::Cancelled),
        // Магазин бывает выключен: каталог winget уже ответил.
        other => other.unwrap_or_default(),
    };
    if let Some(choice) = choice(&sure(&store, name, true), PackSource::Store, stop) {
        return Ok(choice);
    }
    let near = near.and_then(|(f, query)| choice(&close(&f, query), PackSource::Winget, stop));
    Ok(near.unwrap_or(Choice::Nothing))
}

fn choice(rows: &[&Row], source: PackSource, stop: &CancelToken) -> Option<Choice> {
    match rows {
        [] => None,
        [one] => package(one, source, stop),
        many => {
            let first = many.iter().take(NAMES);
            let named = first.map(|r| label(r, publisher_of(&r.id, source, stop).as_deref()));
            Some(Choice::Several(many.len(), named.collect()))
        }
    }
}

/// Пакет с полным названием и номером: обрезанное таблицей спрашивается ещё раз по номеру.
fn package(row: &Row, source: PackSource, stop: &CancelToken) -> Option<Choice> {
    let whole = if row.cut || row.name.ends_with('…') {
        let again = search(["--id", &row.id], source, stop).unwrap_or_default();
        let same = |r: &Row| !r.cut && (r.id == row.id || row.cut && r.id.starts_with(&row.id));
        let mut same = again.into_iter().filter(same);
        // По началу номера нашлось несколько: какой из них тот самый, не узнать.
        same.next().filter(|_| same.next().is_none())
    } else {
        None
    };
    let row = match &whole {
        Some(whole) => whole,
        None if row.cut => return None,
        None => row,
    };
    let Some(publisher) = publisher_of(&row.id, source, stop) else {
        return Some(Choice::Nameless(shown(&row.name).into()));
    };
    Some(Choice::One(Package {
        name: Target::new(&shown(&row.name)),
        id: Target::new(&row.id),
        publisher: Target::new(&shown(&publisher)),
        source,
    }))
}

/// Поставить пакет и дождаться конца. Уже стоящую программу не трогает и не обновляет.
///
/// # Errors
/// [`PackError`], если `winget` не запустился.
pub fn install(id: &str, source: PackSource, stop: &CancelToken) -> Result<Ended, PackError> {
    if source.stands() || !is_id(id, source) {
        return Ok(Ended::Failed("странный номер пакета"));
    }
    let args = [
        "install",
        "--id",
        id,
        "--exact",
        "--source",
        source_name(source),
        "--no-upgrade",
        "--accept-package-agreements",
    ];
    Ok(run(&args, stop)?.map_or(Ended::Unknown, ended))
}

/// Запустить и дождаться кода выхода. `None`: не дождались.
pub(crate) fn run(args: &[&str], stop: &CancelToken) -> Result<Option<i32>, PackError> {
    let mut child = start(args, Stdio::null())?;
    let until = Instant::now() + INSTALL;
    // Начатый установщик не убиваем: программа осталась бы наполовину.
    while !stop.is_cancelled() && Instant::now() < until {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status.code()),
            Ok(None) => std::thread::sleep(STEP),
            Err(_) => break,
        }
    }
    Ok(None)
}

/// Код выхода словами. Перезагрузку «чтобы закончить» `winget` сам считает удачей.
const fn ended(code: i32) -> Ended {
    Ended::Failed(match code {
        0 => return Ended::Installed,
        // PACKAGE_ALREADY_INSTALLED, UPDATE_NOT_APPLICABLE, INSTALL_ALREADY_INSTALLED, DOWNGRADE.
        -1_978_335_135 | -1_978_335_189 | -1_978_334_963 | -1_978_334_962 => {
            return Ended::Already;
        }
        -1_978_334_967 => "для конца установки нужна перезагрузка",
        -1_978_334_966 => "сначала нужна перезагрузка",
        -1_978_335_212 => "этого пакета в каталоге больше нет",
        -1_978_335_224 | -1_978_334_969 | -1_978_335_098 => "не скачалось, проверьте интернет",
        -1_978_335_215 => "скачанный файл не совпал с каталогом, поэтому не запускался",
        -1_978_335_187 | -1_978_335_136 => "файл не прошёл проверку безопасности",
        -1_978_335_216 | -1_978_334_957 => "для этого компьютера такой программы нет",
        -1_978_334_971 => "не хватает места на диске",
        -1_978_334_974 => "сейчас идёт другая установка",
        -1_978_334_975 | -1_978_334_973 | -1_978_334_959 => {
            "программа открыта, закройте её и повторите"
        }
        -1_978_334_964 => "установку отменили",
        -1_978_335_174 | -1_978_334_961 => "установка запрещена правилами Windows",
        _ => "установщик сообщил об ошибке или Windows не получила разрешения",
    })
}
