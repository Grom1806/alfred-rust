//! Листок «о хозяине»: то, что важно и без подсказки. «Рецепт пирога» и «аллергия на орехи» не
//! имеют ни одного общего слова, поэтому поиском ([`Memory::recall`]) такое не находится.

use alfred_fuzzy::edge_fold as norm;

use crate::extract::MINE;
use crate::fact::{Fact, Source, Subject};
use crate::memory::Memory;
use crate::secret::is_sensitive;
use crate::when::day_bound;

/// Здоровье и то, чего нельзя: начала слов. Ошибка здесь дороже всего, поэтому раздел первый.
const HEALTH: &[&str] = &[
    "аллерг",
    "непереносим",
    "диабет",
    "астм",
    "эпилеп",
    "болею",
    "болезн",
    "лекарств",
    "беремен",
    "вегетариан",
    "веган",
    "халял",
    "нельзя",
    "пощус",
    "дальтон",
];
/// Как обращаться.
const NAMES: &[&str] = &["зовут", "называй", "обращайся"];
/// Что любит и не любит.
const TASTE: &[&str] = &["люб", "предпочита", "ненавиж", "нравит"];
/// Где живёт и чем занят.
const LIFE: &[&str] = &["живу", "живет", "работа", "учусь", "учится"];

/// Раздел листка по порядку важности; `None`: такое вспоминается по словам.
fn rank(f: &Fact) -> Option<u8> {
    let words: Vec<String> = f.text.split_whitespace().map(norm).collect();
    let has = |starts: &[&str]| {
        words
            .iter()
            .any(|w| starts.iter().any(|s| w.starts_with(s)))
    };
    let not_eat = words
        .windows(2)
        .any(|p| p[0] == "не" && matches!(p[1].as_str(), "ем" | "ест" | "пью" | "пьет"));
    let kin = matches!(f.subject, Subject::Person(_))
        || words.windows(2).any(|p| {
            matches!(p[0].as_str(), "мой" | "моя" | "мое" | "мои") && MINE.contains(&p[1].as_str())
        });
    if has(HEALTH) || not_eat {
        Some(0)
    } else if has(NAMES) && !kin {
        Some(1)
    } else if f.subject == Subject::Preference || has(TASTE) {
        Some(2)
    } else if kin {
        Some(3)
    } else if has(LIFE) {
        Some(4)
    } else {
        None
    }
}

/// Что с листком: включён ли и пора ли сказать о нём хозяину.
pub(crate) struct AboutOwner {
    on: bool,
    /// Записан первый факт о здоровье, а хозяин ещё не знает, что он идёт в каждый разговор.
    pub(crate) news: bool,
}

impl Default for AboutOwner {
    fn default() -> Self {
        Self {
            on: true,
            news: false,
        }
    }
}

/// Место факта в листке; `None`: в листок не идёт.
fn place(f: &Fact) -> Option<u8> {
    // «Завтра к врачу» завтра уже неверно, а код или пароль в листке ни к чему.
    if f.source != Source::OwnerSaid || day_bound(&f.text) || is_sensitive(&f.text) {
        return None;
    }
    rank(f)
}

impl Memory {
    /// Включить или выключить листок: выбор хозяина.
    pub const fn keep_in_mind(&mut self, on: bool) {
        self.about.on = on;
    }

    fn knows_health(&self) -> bool {
        (self.facts.iter()).any(|e| self.alive(&e.fact) && place(&e.fact) == Some(0))
    }

    /// Первый ли это факт о здоровье.
    pub(crate) fn first_health(&self, new: &Fact) -> bool {
        place(new) == Some(0) && !self.knows_health()
    }

    /// Записан первый факт о здоровье: один раз `true`, чтобы сказать об этом хозяину.
    pub fn take_health_news(&mut self) -> bool {
        std::mem::take(&mut self.about.news) && self.about.on && self.knows_health()
    }

    /// Листок «о хозяине» не длиннее `budget_chars`: здоровье, обращение, вкусы, близкие, где живёт.
    /// Внутри раздела раньше сказанное стоит первым: новый факт дописывается в конец раздела и не
    /// тасует остальные.
    #[must_use]
    pub fn about_owner(&self, budget_chars: usize) -> Vec<String> {
        if !self.about.on {
            return Vec::new();
        }
        let mut found: Vec<(u8, &Fact)> = self
            .facts
            .iter()
            .map(|e| &e.fact)
            .filter(|f| self.alive(f))
            .filter_map(|f| place(f).map(|r| (r, f)))
            .collect();
        found.sort_by_key(|(r, f)| (*r, f.id));
        let mut left = budget_chars;
        found
            .into_iter()
            .filter_map(|(_, f)| {
                let line = f.text.split_whitespace().collect::<Vec<_>>().join(" ");
                // Факт целиком или никак: обрезанное «не ем…» хуже, чем ничего.
                left = left.checked_sub(line.chars().count() + 3)?;
                Some(line)
            })
            .collect()
    }
}
