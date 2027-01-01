//! Какие файлы папки берутся: виды, расширения, маски, слова имени, давность.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use super::MAX_EACH;
use super::pattern::Moment;
use crate::error::FilesError;
use crate::folder::in_cloud;
use crate::kind::Kind;
use crate::ops::FileOps;
use crate::pathutil::fs_path;
use crate::query::{civil_from_days, utc_offset_at};
use crate::safety::Scope;
use crate::shell::Shell;
use crate::tidy::{hidden, kinds_named, unfinished};

const DAY: u64 = 86_400;
const BAD_AGE: FilesError =
    FilesError::Rule("не понял давность: пишите older 30d или newer 7d, число в днях");
const TOO_MANY: FilesError =
    FilesError::Rule("файлов больше двух тысяч, за один раз столько не беру: сузьте условие");

/// Отбор. Виды, расширения и маски складываются («картинки, *.pdf»), слова имени и давность его
/// сужают.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Which {
    kinds: Vec<Kind>,
    masks: Vec<String>,
    words: Vec<String>,
    older: Option<u64>,
    newer: Option<u64>,
    /// Давность считать и по тому, когда файл появился в папке.
    arrival: bool,
}

/// Отобранный файл.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// Где лежит.
    pub path: PathBuf,
    /// Имя без расширения.
    pub(super) stem: String,
    /// Расширение как есть.
    pub(super) ext: Option<String>,
    /// Когда изменён, по часам хозяина.
    pub(super) modified: Option<Moment>,
    /// Когда снят; узнаёт тот, кто умеет читать снимки.
    pub taken: Option<Moment>,
}

/// Что отобрано.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Picked {
    /// Файлы по порядку имён.
    pub items: Vec<Item>,
    /// Подходящие, которые не берутся: качаются или лежат только в облаке.
    pub skipped: usize,
}

/// Имя для порядка: «скан 2» раньше «скан 10».
#[must_use]
pub fn natural(path: &Path) -> Vec<(u64, String)> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let name = plain(&name);
    let digit = |c: char| c.is_ascii_digit();
    let mut out = Vec::new();
    let mut rest = name.as_str();
    while !rest.is_empty() {
        let (text, tail) = rest.split_at(rest.find(digit).unwrap_or(rest.len()));
        let (number, tail) = tail.split_at(tail.find(|c| !digit(c)).unwrap_or(tail.len()));
        out.push((0, text.to_owned()));
        out.push((number.parse().unwrap_or(u64::MAX), String::new()));
        rest = tail;
    }
    out
}

/// Для сравнения: без регистра, «ё» и лишних пробелов.
fn plain(s: &str) -> String {
    let words: Vec<&str> = s.split_whitespace().collect();
    words.join(" ").to_lowercase().replace('ё', "е")
}

/// Подходит ли имя под маску: `*` сколько угодно знаков, `?` один.
fn fits(mask: &str, name: &str) -> bool {
    let (mask, name): (Vec<char>, Vec<char>) = (mask.chars().collect(), name.chars().collect());
    let (mut m, mut n) = (0, 0);
    let mut back = None;
    while n < name.len() {
        match mask.get(m) {
            Some('*') => {
                back = Some((m, n));
                m += 1;
            }
            Some(c) if *c == '?' || *c == name[n] => {
                m += 1;
                n += 1;
            }
            _ => match back {
                Some((star, from)) => {
                    back = Some((star, from + 1));
                    m = star + 1;
                    n = from + 1;
                }
                None => return false,
            },
        }
    }
    mask[m..].iter().all(|c| *c == '*')
}

impl Which {
    /// `*.jpg, картинки, older 30d, отпуск`; пусто или «все» это все файлы, кроме программ.
    ///
    /// # Errors
    /// Давность без числа дней.
    pub fn parse(text: &str) -> Result<Self, FilesError> {
        let mut which = Self::default();
        for term in text.split([',', ';']).map(plain) {
            let age = |rest: &str| {
                let days = rest.trim().trim_end_matches('d').trim();
                days.parse::<u64>().ok().filter(|d| *d > 0).ok_or(BAD_AGE)
            };
            if matches!(
                term.as_str(),
                "" | "all" | "*" | "*.*" | "все" | "все файлы" | "файлы" | "files" | "all files"
            ) {
            } else if let Some(rest) = term.strip_prefix("older ") {
                which.older = Some(age(rest)?);
            } else if let Some(rest) = term.strip_prefix("newer ") {
                which.newer = Some(age(rest)?);
            } else if term.contains(['*', '?']) {
                which.masks.push(term);
            } else if term.starts_with('.') && !term.contains(' ') {
                which.masks.push(format!("*{term}"));
            } else if let Some(kinds) = kinds_named(&term) {
                which.kinds.extend(kinds);
            } else {
                which.words.push(term);
            }
        }
        Ok(which)
    }

    /// Скачанный вчера файл бывает собран год назад: старым он считается, только если и лежит
    /// давно. Для дел, после которых файла на месте не будет.
    #[must_use]
    pub const fn by_arrival(mut self) -> Self {
        self.arrival = true;
        self
    }

    /// `name`: имя с расширением для сравнения.
    fn takes(&self, name: &str, ext: &str, age: Option<Duration>) -> bool {
        let sort = if self.kinds.is_empty() && self.masks.is_empty() {
            // Рядом с программой лежат файлы, без которых она не работает.
            !Kind::is_runnable_ext(ext)
        } else {
            self.kinds.contains(&Kind::from_ext(ext)) || self.masks.iter().any(|m| fits(m, name))
        };
        let days = age.map(|a| a.as_secs() / DAY);
        sort && self.words.iter().all(|w| name.contains(w.as_str()))
            && self.older.is_none_or(|d| days.is_some_and(|a| a >= d))
            && self.newer.is_none_or(|d| days.is_some_and(|a| a < d))
    }
}

/// Время файла по часам хозяина.
fn moment(at: SystemTime) -> Option<Moment> {
    let secs = at.duration_since(SystemTime::UNIX_EPOCH).ok()?.as_secs();
    let secs = i64::try_from(secs).ok()?;
    let local = secs + utc_offset_at(secs);
    let (year, month, day) = civil_from_days(local.div_euclid(86_400));
    let left = local.rem_euclid(86_400);
    let small = |n: i64| u8::try_from(n).ok();
    Some(Moment {
        year: u16::try_from(year).ok()?,
        month: small(month)?,
        day: small(day)?,
        hour: small(left / 3600)?,
        minute: small(left / 60 % 60)?,
        second: small(left % 60)?,
    })
}

impl<S: Shell> FileOps<S> {
    /// Отобрать файлы верхнего уровня `dir`. Папка проекта и всё внутри неё не трогаются.
    ///
    /// # Errors
    /// Отказ защиты, папки нет, файлов больше [`MAX_EACH`].
    pub fn pick_each(&self, dir: &Path, which: &Which, scope: Scope) -> Result<Picked, FilesError> {
        let dir = self.free_dir(dir, scope)?;
        let mut picked = Picked::default();
        for e in fs::read_dir(fs_path(&dir)).map_err(FilesError::io("read_dir"))? {
            let e = e.map_err(FilesError::io("read_dir"))?;
            let path = dir.join(e.file_name());
            let Ok(meta) = fs::symlink_metadata(fs_path(&path)) else {
                continue;
            };
            let shown = e.file_name().to_string_lossy().into_owned();
            let name = plain(&shown);
            // «~$отчёт.docx» это отметка Office об открытом документе, а не документ.
            if !meta.is_file() || name.starts_with("~$") || hidden(&name, &meta) {
                continue;
            }
            let ext = name.rsplit_once('.').map_or("", |(_, e)| e);
            if matches!(ext, "lnk" | "url" | "key") {
                continue;
            }
            if unfinished(&name) {
                picked.skipped += usize::from(which.kinds.is_empty() && which.masks.is_empty());
                continue;
            }
            let modified = meta.modified().ok();
            let since = |at: SystemTime| at.elapsed().unwrap_or_default();
            let mut age = modified.map(since);
            if which.arrival && cfg!(windows) {
                // Время появления неизвестно: неизвестна и давность.
                age = age
                    .zip(meta.created().ok().map(since))
                    .map(|(a, b)| a.min(b));
            }
            if !which.takes(&name, ext, age) {
                continue;
            }
            // Имя, которое не записать текстом, не вернуть бы и отменой.
            if in_cloud(&meta) || e.file_name().to_str().is_none() {
                picked.skipped += 1;
                continue;
            }
            let (stem, ext) = match shown.rsplit_once('.') {
                Some((stem, ext)) if !stem.is_empty() => (stem.to_owned(), Some(ext.to_owned())),
                _ => (shown.clone(), None),
            };
            picked.items.push(Item {
                path,
                stem,
                ext,
                modified: modified.and_then(moment),
                taken: None,
            });
            if picked.items.len() > MAX_EACH {
                return Err(TOO_MANY);
            }
        }
        picked.items.sort_by_cached_key(|i| natural(&i.path));
        Ok(picked)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_choice_adds_kinds_and_narrows_by_words_and_age() {
        let day = |n: u64| Some(Duration::from_secs(n * DAY));
        let which = Which::parse("картинки, *.pdf, older 30d, счёт").unwrap();
        assert!(which.takes("счет май.jpg", "jpg", day(31)));
        assert!(which.takes("счет.pdf", "pdf", day(30)));
        assert!(!which.takes("счет.pdf", "pdf", day(29)), "свежий");
        assert!(!which.takes("счет.docx", "docx", day(40)), "не тот вид");
        assert!(!which.takes("кот.jpg", "jpg", day(40)), "нет слова");
        let all = Which::parse("все").unwrap();
        assert!(all.takes("a.txt", "txt", None) && !all.takes("a.exe", "exe", None));
        assert_eq!(Which::parse("older").unwrap().words, ["older"]);
        assert!(Which::parse("older month").is_err());
        assert!(fits("img_*.jp?g", "img_1_2.jpeg") && !fits("img_*.jpg", "xmg_1.jpg"));
    }
}
