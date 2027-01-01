//! Свой `claude` Альфреда: программа в папке его данных, рядом с памятью.
//!
//! Новые модели понимает только новая программа, а ту, что стоит у хозяина, без спроса не
//! обновляют. Файл кладёт установка, если он приехал в папке `claude` рядом со сборкой, а без него
//! «Скачать новый Claude», которого запускает сам хозяин. Вход в подписку у обеих программ общий.
//! Нет файла, программа не запустилась или модель отказала: отвечает хозяйская, как раньше.

use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use alfred_brains::ClaudeCliConfig;
use sha2::{Digest as _, Sha256};

/// Её модель. Проба на ПК 24.12 против прежней: снимки верны 17 из 17 у обеих, эта на пятую часть
/// быстрее.
const MODEL: &str = "claude-sonnet-5-6";
/// SHA-256 программы из официального пакета `claude-code-win32-x64` 2.1.357 (склад npm).
const SUM: &str = "3be5ad1bd64cb4da4e88828513d7a91d4e0c554571b70251a68fca162154ce18";
/// Сколько не звать её после отказа: лимит модели сам не вернётся за минуту.
const REST: Duration = Duration::from_mins(30);

/// Копируем кусками: программа занимает 313 МБ.
const PIECE: u64 = 1 << 20;

static RESTS_UNTIL: Mutex<Option<Instant>> = Mutex::new(None);

/// Работа, которую ей могут доверить.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Job {
    /// Сверить снимок окна с просьбой.
    #[cfg_attr(not(windows), allow(dead_code))]
    Check,
    /// Вести ход: ответы и строки плана.
    Plan,
    /// Ответить хозяину по страницам, которые нашла служба поиска.
    Found,
    /// Слушать хозяина в беседе и отвечать ему двумя-тремя фразами.
    #[cfg_attr(not(windows), allow(dead_code))]
    Talk,
    /// Остальное: макеты, рассказ с картиной, уроки.
    Other,
}

/// Настройки своей программы для этой работы; `model` вместо её обычной. `None`: пусть отвечает
/// хозяйская.
pub(crate) fn config(job: Job, model: Option<String>) -> Option<ClaudeCliConfig> {
    let told = std::env::var("ALFRED_OWN_CLAUDE").ok();
    let resting = RESTS_UNTIL.lock().unwrap_or_else(PoisonError::into_inner);
    if !trusted(job, told.as_deref()) || resting.is_some_and(|until| Instant::now() < until) {
        return None;
    }
    let program = place(&crate::setup::data::process_data_dir()?);
    program.is_file().then(|| ClaudeCliConfig {
        program,
        model: model.or_else(|| Some(MODEL.to_owned())),
        ..ClaudeCliConfig::default()
    })
}

/// Отказала: какое-то время отвечает хозяйская.
pub(crate) fn rest() {
    *RESTS_UNTIL.lock().unwrap_or_else(PoisonError::into_inner) = Some(Instant::now() + REST);
}

/// `ALFRED_OWN_CLAUDE=0` не доверяет ей ничего, `looks` только снимки, `all` всё. Без переменной снимки и
/// ход: в двух пробах на ПК 24.12 из 92 просьб верны 86, у прежней 87, а первое слово на четверть
/// раньше. Обе её ошибки были в макетах слайдов, рассказ и уроки не мерились: это остаётся прежней.
/// По найденному в интернете она отвечает на полсекунды раньше: 24 вопроса, 1,4 с вместо 1,9, и верных
/// не меньше. Беседа у неё с 24.12: прежняя отвечала хозяину 5,7 с.
fn trusted(job: Job, told: Option<&str>) -> bool {
    match told {
        Some("0") => false,
        Some("looks") => job == Job::Check,
        Some("all") => true,
        _ => job != Job::Other,
    }
}

/// Положить программу, приехавшую со сборкой в папке `from`, в папку данных. `false`: со сборкой её
/// нет или такая уже лежит. Сумма не та или место занято работающей программой: ошибка, и всё
/// остаётся как было.
pub(crate) fn bring(from: &Path, data: &Path) -> io::Result<bool> {
    bring_known(from, data, SUM)
}

fn bring_known(from: &Path, data: &Path, sum: &str) -> io::Result<bool> {
    let (from, to) = (place(from), place(data));
    let Ok(size) = fs::metadata(&from).map(|m| m.len()) else {
        return Ok(false);
    };
    if fs::metadata(&to).is_ok_and(|m| m.len() == size) {
        return Ok(false);
    }
    if let Some(dir) = to.parent() {
        fs::create_dir_all(dir)?;
    }
    let part = to.with_extension("part");
    let done = copy_known(&from, &part, sum).and_then(|()| fs::rename(&part, &to));
    if done.is_err() {
        let _ = fs::remove_file(&part);
    }
    done.map(|()| true)
}

/// Скопировать файл, сверяя сумму того, что записано.
fn copy_known(from: &Path, to: &Path, sum: &str) -> io::Result<()> {
    let (mut from, mut to) = (File::open(from)?, File::create(to)?);
    let mut seen = Sha256::new();
    let mut piece = Vec::new();
    while (&mut from).take(PIECE).read_to_end(&mut piece)? > 0 {
        seen.update(&piece);
        to.write_all(&piece)?;
        piece.clear();
    }
    let seen = seen.finalize().iter().fold(String::new(), |mut hex, b| {
        let _ = write!(hex, "{b:02x}");
        hex
    });
    if seen == sum {
        Ok(())
    } else {
        Err(io::ErrorKind::InvalidData.into())
    }
}

fn place(data: &Path) -> PathBuf {
    let name = if cfg!(windows) {
        "claude.exe"
    } else {
        "claude"
    };
    data.join("claude").join(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unmeasured_work_waits_for_a_direct_word() {
        let all = [Job::Check, Job::Plan, Job::Found, Job::Talk, Job::Other];
        assert_eq!(
            all.map(|job| trusted(job, None)),
            [true, true, true, true, false]
        );
        assert_eq!(all.map(|job| trusted(job, Some("all"))), [true; 5]);
        assert_eq!(all.map(|job| trusted(job, Some("0"))), [false; 5]);
        let looks = all.map(|job| trusted(job, Some("looks")));
        assert_eq!(looks, [true, false, false, false, false]);
    }

    #[test]
    fn only_the_known_program_is_put_in_place() {
        // sha256("новый")
        const NEW: &str = "da0a315913ce937b3886bb832ebd2d46ff4d9f174d50757716129095f73fe2dd";
        let root = std::env::temp_dir().join(format!("alf-own-claude-{}", std::process::id()));
        let (build, data) = (root.join("build"), root.join("data"));
        let (brought, laid) = (place(&build), place(&data));
        let now = || fs::read_to_string(&laid).ok();
        let bring = || bring_known(&build, &data, NEW);
        assert!(!bring().unwrap() && !data.exists());
        fs::create_dir_all(build.join("claude")).unwrap();
        fs::write(&brought, "чужой файл").unwrap();
        assert_eq!(bring().unwrap_err().kind(), io::ErrorKind::InvalidData);
        assert_eq!(fs::read_dir(data.join("claude")).unwrap().count(), 0);
        fs::write(&brought, "новый").unwrap();
        fs::write(&laid, "прежний").unwrap();
        assert!(bring().unwrap());
        assert_eq!(now().as_deref(), Some("новый"));
        assert!(!bring().unwrap());
        let _ = fs::remove_dir_all(root);
    }
}
