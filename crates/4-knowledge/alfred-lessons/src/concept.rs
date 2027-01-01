//! Понятия интерфейса: «прямоугольник», `rectangle` и `Rechteck` это одно понятие. По нему умение
//! находит узел в карте любой программы и переносится с одной программы на другую.
//!
//! Черты программы целиком (есть ли в ней кисть, фигуры, слои) остаются в [`crate::skill`]. Здесь
//! более тонкие понятия: нужный узел внутри черты. Основы слов ru/en/de лежат в одном месте.
//! Словарь растёт сам: подпись, под которой способ освоен, записывается синонимом
//! ([`Lexicon::learn`]) и дальше работает в других программах.

use std::io;
use std::path::Path;
use std::sync::Arc;

use alfred_app_maps::AppMap;
use alfred_desktop::{UiRole, Via};
use alfred_knowledge::{Bank, Card, Entry, Shelf};
use serde::{Deserialize, Serialize};

use crate::file;

/// Понятие: короткий id латиницей, одно на все языки и программы.
pub type Concept = &'static str;

/// Основы слов одного понятия.
struct Seed {
    concept: Concept,
    /// Подпись начинается со слова с такой основы. Короткая основа (до трёх знаков) должна быть
    /// словом целиком: «rot» не «rotate».
    stems: &'static [&'static str],
    /// Подпись целиком равна одной из них (после нормализации): «Вставка», но не «Вставка таблицы».
    exact: &'static [&'static str],
    /// Основы, из-за которых подпись уже другое понятие: «Rounded rectangle» не прямоугольник.
    not: &'static [&'static str],
}

const fn seed(concept: Concept, stems: &'static [&'static str]) -> Seed {
    Seed {
        concept,
        stems,
        exact: &[],
        not: &[],
    }
}

const fn whole(concept: Concept, exact: &'static [&'static str]) -> Seed {
    Seed {
        concept,
        stems: &[],
        exact,
        not: &[],
    }
}

/// Посевные слова ru/en/de. Один список на все руки, планы и уроки.
const SEEDS: &[Seed] = &[
    Seed {
        concept: "rectangle",
        stems: &["прямоугольник", "rectangle", "rechteck"],
        exact: &[],
        not: &["скругл", "закругл", "rounded", "abgerundet", "rund"],
    },
    seed("bold", &["полужирн", "жирн", "bold", "fett"]),
    Seed {
        concept: "fill",
        stems: &["заливк", "fill", "füllung", "füllfarbe"],
        exact: &[],
        not: &["контур", "outline", "umriss"],
    },
    seed("red", &["красн", "red", "rot"]),
    seed("width", &["ширин", "width", "breite"]),
    seed("height", &["высот", "height", "höhe"]),
    seed(
        "left",
        &["слева", "горизонтал", "left", "horizontal", "links", "x"],
    ),
    seed(
        "top",
        &[
            "сверху",
            "вертикал",
            "top",
            "vertical",
            "vertikal",
            "oben",
            "senkrecht",
            "y",
        ],
    ),
    seed(
        "new_layer",
        &[
            "новый слой",
            "добавить слой",
            "new layer",
            "add layer",
            "neue ebene",
            "ebene hinzu",
        ],
    ),
    seed(
        "brush",
        &["кист", "карандаш", "brush", "pencil", "pinsel", "bleistift"],
    ),
    seed(
        "new_document",
        &[
            "пустой документ",
            "новый документ",
            "пустая книга",
            "blank document",
            "new document",
            "blank workbook",
            "leeres dokument",
            "neues dokument",
            "leere arbeitsmappe",
        ],
    ),
    whole("insert", &["вставка", "insert", "einfügen"]),
    whole("table", &["таблица", "table", "tabelle"]),
    seed(
        "insert_table",
        &["вставить таблицу", "insert table", "tabelle einfügen"],
    ),
    seed(
        "columns",
        &[
            "число столбцов",
            "столбцов",
            "number of columns",
            "columns",
            "spalten",
        ],
    ),
    seed(
        "rows",
        &["число строк", "строк", "number of rows", "rows", "zeilen"],
    ),
    seed("heading1", &["заголовок 1", "heading 1", "überschrift 1"]),
    seed(
        "table_layout",
        &["макет таблицы", "table layout", "tabellenlayout"],
    ),
    seed(
        "column_width",
        &["ширина столбца", "column width", "spaltenbreite"],
    ),
    seed(
        "recommended_charts",
        &[
            "рекомендуемые диаграммы",
            "recommended charts",
            "empfohlene diagramme",
        ],
    ),
    whole("ok", &["ок", "ok"]),
    seed(
        "chart_design",
        &[
            "конструктор диаграмм",
            "chart design",
            "diagrammentwurf",
            "diagrammdesign",
        ],
    ),
];

/// Есть ли в подписи слово, начинающееся с основы (короткая основа это слово целиком, а номер
/// в конце основы это всё число: «заголовок 1» не «заголовок 10»).
fn word_hit(low: &str, stem: &str) -> bool {
    let whole = stem.chars().count() <= 3;
    low.match_indices(stem).any(|(at, _)| {
        let before = !low[..at].ends_with(char::is_alphanumeric);
        let rest = &low[at + stem.len()..];
        let numbered = stem.ends_with(|c: char| c.is_ascii_digit());
        let after = !(whole && rest.starts_with(char::is_alphanumeric)
            || numbered && rest.starts_with(|c: char| c.is_ascii_digit()));
        before && after
    })
}

impl Seed {
    /// Длина самой длинной подошедшей основы; `None`: подпись не об этом понятии.
    fn fit(&self, low: &str) -> Option<usize> {
        if self.not.iter().any(|w| word_hit(low, w)) {
            return None;
        }
        let exact = self.exact.iter().filter(|w| **w == low);
        let stems = self.stems.iter().filter(|w| word_hit(low, w));
        exact.chain(stems).map(|w| w.len()).max()
    }
}

fn seeded(concept: &str, low: &str) -> bool {
    SEEDS
        .iter()
        .any(|s| s.concept == concept && s.fit(low).is_some())
}

/// Известное понятие по id; `None`: такого в [`SEEDS`] нет.
#[must_use]
pub fn known(id: &str) -> Option<Concept> {
    SEEDS.iter().map(|s| s.concept).find(|c| *c == id)
}

#[derive(Serialize, Deserialize)]
struct Line {
    concept: String,
    label: String,
}

/// Основы всех языков для понятия подписи; пусто, если понятие незнакомо.
pub(crate) fn stems_of(label: &str) -> &'static [&'static str] {
    let concept = Lexicon::default().concept_of(label);
    SEEDS
        .iter()
        .find(|s| Some(s.concept) == concept)
        .map_or(&[], |s| if s.stems.is_empty() { s.exact } else { s.stems })
}

fn entry(line: &Line) -> io::Result<Entry> {
    let key = format!("{}/{}", line.concept, line.label);
    Entry::new(Shelf::Words, &key, Card::default(), line)
}

/// Словарь понятий: посевные основы и выученные синонимы.
#[derive(Debug, Default)]
pub struct Lexicon {
    bank: Option<Arc<Bank>>,
    learned: Vec<(Concept, String)>,
}

impl Lexicon {
    /// Словарь из банка папки, где лежит `path`; сам `path` это словарь прежних сборок, он один
    /// раз переезжает в банк. Пусто: только посевные слова.
    ///
    /// # Errors
    /// Банк или прежний словарь есть, но не читаются.
    pub fn open(path: &Path) -> io::Result<Self> {
        let bank = Bank::at(file::dir_of(path))?;
        bank.import(Shelf::Words, path, |l: Line| entry(&l))?;
        let learned = bank
            .all::<Line>(Shelf::Words)
            .into_iter()
            .filter_map(|l| Some((known(&l.concept)?, l.label)))
            .collect();
        Ok(Self {
            bank: Some(bank),
            learned,
        })
    }

    /// Подходит ли подпись под понятие.
    #[must_use]
    pub fn is(&self, concept: &str, label: &str) -> bool {
        let low = alfred_desktop::normalize(label);
        seeded(concept, &low) || self.learned.iter().any(|(c, l)| *c == concept && *l == low)
    }

    /// Понятие подписи, если известно: самое точное, «ширина столбца» это не просто «ширина».
    #[must_use]
    pub fn concept_of(&self, label: &str) -> Option<Concept> {
        let low = alfred_desktop::normalize(label);
        if let Some((c, _)) = self.learned.iter().find(|(_, l)| *l == low) {
            return Some(c);
        }
        SEEDS
            .iter()
            .filter_map(|s| Some((s.fit(&low)?, s.concept)))
            .max_by_key(|(fit, _)| *fit)
            .map(|(_, c)| c)
    }

    /// Запомнить подпись как синоним понятия. Звать только после того, как способ с этой подписью
    /// освоен: случайная подпись словарь не портит. Неизвестное понятие игнорируется.
    ///
    /// # Errors
    /// Файл не записался; в памяти синоним остаётся.
    pub fn learn(&mut self, concept: &str, label: &str) -> io::Result<()> {
        let (Some(concept), low) = (known(concept), alfred_desktop::normalize(label)) else {
            return Ok(());
        };
        if low.is_empty() || self.is(concept, label) {
            return Ok(());
        }
        let line = Line {
            concept: concept.to_owned(),
            label: low.clone(),
        };
        self.learned.push((concept, low));
        self.bank
            .as_ref()
            .map_or(Ok(()), |b| b.store(entry(&line)?))
    }
}

/// Лучший узел карты для понятия среди узлов нужных ролей (пусто: всё, что можно нажать, то есть
/// не текст, не документ и не поле ввода): виден сразу, путь короче. Опасные подписи отсекает вызывающий.
#[must_use]
pub fn find(map: &AppMap, lex: &Lexicon, concept: &str, roles: &[UiRole]) -> Option<usize> {
    map.nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| {
            if roles.is_empty() {
                !matches!(n.role, UiRole::Text | UiRole::Document | UiRole::Edit)
            } else {
                roles.contains(&n.role)
            }
        })
        .filter(|(_, n)| lex.is(concept, &n.name))
        .min_by_key(|(i, n)| (n.via != Via::Direct, map.trail(*i).len()))
        .map(|(i, _)| i)
}
