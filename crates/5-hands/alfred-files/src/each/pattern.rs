//! Образец нового имени или папки: слова хозяина и то, что у каждого файла своё.
//!
//! `{name}`, `{n:3}`, `{taken:YYYY-MM}`, `{modified:YYYY}`, `{name:что>чем}`. Из файла в имя идут
//! только его прежнее имя, номер и даты: текст документа сюда попасть не может.

use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::error::FilesError;

const UNKNOWN: FilesError =
    FilesError::Rule("не понял образец: в скобках бывают name, n, taken и modified");
const NO_WORD: FilesError = FilesError::Rule("не понял дату в образце: пишите YYYY-MM-DD");
const NOT_CLOSED: FilesError = FilesError::Rule("в образце не закрыта скобка");
const EMPTY: FilesError = FilesError::Rule("образец пуст");
/// Больше нулей впереди номера не бывает нужно.
const MAX_WIDTH: usize = 9;

const MONTHS: [&str; 12] = [
    "январь",
    "февраль",
    "март",
    "апрель",
    "май",
    "июнь",
    "июль",
    "август",
    "сентябрь",
    "октябрь",
    "ноябрь",
    "декабрь",
];

/// День и время по часам хозяина.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Moment {
    /// Год.
    pub year: u16,
    /// Месяц `1..=12`.
    pub month: u8,
    /// Число `1..=31`.
    pub day: u8,
    /// Час.
    pub hour: u8,
    /// Минута.
    pub minute: u8,
    /// Секунда.
    pub second: u8,
}

/// Какая дата нужна образцу.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum When {
    /// Когда снято: из самого снимка.
    Taken,
    /// Когда файл изменён.
    Modified,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Piece {
    Words(String),
    Name(Option<(String, String)>),
    Number(usize),
    Date(When, String),
}

/// Разобранный образец.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pattern(Vec<Piece>);

/// Чем образец заполняется для одного файла.
pub(super) struct Facts<'a> {
    /// Прежнее имя без расширения.
    pub(super) stem: &'a str,
    pub(super) number: usize,
    pub(super) taken: Option<Moment>,
    pub(super) modified: Option<Moment>,
}

impl Pattern {
    /// Разобрать образец.
    ///
    /// # Errors
    /// Непонятное слово в скобках, незакрытая скобка или пусто.
    pub fn parse(text: &str) -> Result<Self, FilesError> {
        let mut pieces = Vec::new();
        let mut rest = text.trim();
        while !rest.is_empty() {
            let (words, tail) = rest.split_at(rest.find('{').unwrap_or(rest.len()));
            if words.contains('}') {
                return Err(NOT_CLOSED);
            }
            if !words.is_empty() {
                pieces.push(Piece::Words(words.to_owned()));
            }
            let Some(tail) = tail.strip_prefix('{') else {
                break;
            };
            let (inner, tail) = tail.split_once('}').ok_or(NOT_CLOSED)?;
            pieces.push(piece(inner)?);
            rest = tail;
        }
        if pieces.is_empty() {
            return Err(EMPTY);
        }
        Ok(Self(pieces))
    }

    /// Какая дата решает и имя, и порядок номеров.
    pub(super) fn date(&self) -> Option<When> {
        self.0.iter().find_map(|p| match p {
            Piece::Date(when, _) => Some(*when),
            _ => None,
        })
    }

    /// Нужна ли дата съёмки.
    #[must_use]
    pub fn wants_taken(&self) -> bool {
        let taken = |p: &Piece| matches!(p, Piece::Date(When::Taken, _));
        self.0.iter().any(taken)
    }

    /// Различает ли образец файлы между собой.
    pub(super) fn varies(&self) -> bool {
        self.0.iter().any(|p| !matches!(p, Piece::Words(_)))
    }

    pub(super) fn counts(&self) -> bool {
        self.0.iter().any(|p| matches!(p, Piece::Number(_)))
    }

    /// Папки образца и новое имя самого файла: «Архив/{name} старый», «{name} копия». Имя это кусок
    /// после последней черты, если в нём есть прежнее имя или номер: своя папка на каждый файл не
    /// нужна никому. Имени нет («2026/07»): файл ложится в папку под прежним.
    pub(super) fn parted(&self) -> (Option<Self>, Option<Self>) {
        let cut = self.0.iter().enumerate().rev().find_map(|(i, p)| match p {
            Piece::Words(words) => words.rsplit_once(['/', '\\']).map(|halves| (i, halves)),
            _ => None,
        });
        let (folders, name) = cut.map_or_else(
            || (Vec::new(), self.0.clone()),
            |(i, (before, after))| {
                let words = |w: &str| (!w.is_empty()).then(|| Piece::Words(w.to_owned()));
                let folders = self.0[..i].iter().cloned().chain(words(before));
                let name = words(after)
                    .into_iter()
                    .chain(self.0[i + 1..].iter().cloned());
                (folders.collect(), name.collect())
            },
        );
        let own = |p: &Piece| matches!(p, Piece::Name(_) | Piece::Number(_));
        if name.iter().any(own) {
            (
                (!folders.is_empty()).then_some(Self(folders)),
                Some(Self(name)),
            )
        } else {
            (Some(self.clone()), None)
        }
    }

    /// Заполнить для одного файла. `None`: нужной даты у него нет.
    pub(super) fn fill(&self, facts: &Facts<'_>) -> Option<String> {
        let mut out = String::new();
        for piece in &self.0 {
            match piece {
                Piece::Words(words) => out.push_str(words),
                Piece::Name(None) => out.push_str(facts.stem),
                Piece::Name(Some((old, new))) => out.push_str(&facts.stem.replace(old, new)),
                Piece::Number(width) => {
                    let number = facts.number;
                    let _ = write!(out, "{number:0width$}");
                }
                Piece::Date(when, format) => {
                    let at = match when {
                        When::Taken => facts.taken,
                        When::Modified => facts.modified,
                    };
                    out.push_str(&dated(format, at?));
                }
            }
        }
        Some(out.trim().to_owned())
    }
}

fn piece(inner: &str) -> Result<Piece, FilesError> {
    let (word, how) = inner.split_once(':').unwrap_or((inner, ""));
    let date = |when| {
        let format = if how.trim().is_empty() {
            "YYYY-MM-DD"
        } else {
            how.trim()
        };
        // Без года, месяца или часа это не дата, а слова.
        if ["YY", "MM", "DD", "HH"].iter().any(|w| format.contains(w)) {
            Ok(Piece::Date(when, format.to_owned()))
        } else {
            Err(NO_WORD)
        }
    };
    match word.trim().to_ascii_lowercase().as_str() {
        "name" if how.is_empty() => Ok(Piece::Name(None)),
        "name" => match how.split_once('>') {
            Some((old, new)) if !old.is_empty() => {
                Ok(Piece::Name(Some((old.to_owned(), new.to_owned()))))
            }
            _ => Err(UNKNOWN),
        },
        "n" if how.trim().is_empty() => Ok(Piece::Number(1)),
        "n" => match how.trim().parse() {
            Ok(width) if (1..=MAX_WIDTH).contains(&width) => Ok(Piece::Number(width)),
            _ => Err(UNKNOWN),
        },
        "taken" => date(When::Taken),
        "modified" => date(When::Modified),
        _ => Err(UNKNOWN),
    }
}

/// `YYYY`, `YY`, `MMMM` (словом), `MM`, `DD`, `HH`, `mm`, `ss`; остальное как есть.
fn dated(format: &str, at: Moment) -> String {
    let month = MONTHS
        .get(usize::from(at.month).saturating_sub(1))
        .copied()
        .unwrap_or_default();
    let two = |n: u8| format!("{n:02}");
    let words = [
        ("YYYY", format!("{:04}", at.year)),
        ("YY", format!("{:02}", at.year % 100)),
        ("MMMM", month.to_owned()),
        ("MM", two(at.month)),
        ("DD", two(at.day)),
        ("HH", two(at.hour)),
        ("mm", two(at.minute)),
        ("ss", two(at.second)),
    ];
    let mut out = String::new();
    let mut rest = format;
    while let Some(first) = rest.chars().next() {
        if let Some((word, value)) = words.iter().find(|(w, _)| rest.starts_with(w)) {
            out.push_str(value);
            rest = &rest[word.len()..];
        } else {
            out.push(first);
            rest = &rest[first.len_utf8()..];
        }
    }
    out
}
