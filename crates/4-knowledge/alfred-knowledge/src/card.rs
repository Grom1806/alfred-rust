//! Карточка знания: где лежит и как искать.

/// Полка банка. Имя пишется в файл, поэтому готовые имена не меняются.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Shelf {
    /// Умения программ и сайтов: чем закончилась учёба и лучший способ.
    Skills,
    /// Опыт настоящей работы: какие команды получаются.
    Trails,
    /// Синонимы понятий: какой подписью что зовётся.
    Words,
    /// Что помогает от препятствий.
    Cures,
    /// Цели из просьб, на которых Альфред застрял: без личного, не больше двадцати.
    Wishes,
    /// Листки программ и сайтов: порядок действий, ловушки, чего не пробовали.
    Leaves,
}

impl Shelf {
    /// Все полки.
    pub const ALL: [Self; 6] = [
        Self::Skills,
        Self::Trails,
        Self::Words,
        Self::Cures,
        Self::Wishes,
        Self::Leaves,
    ];

    /// Имя в файле.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Skills => "skills",
            Self::Trails => "trails",
            Self::Words => "words",
            Self::Cures => "cures",
            Self::Wishes => "wishes",
            Self::Leaves => "leaves",
        }
    }

    /// Полка по имени; `None`: её добавила более новая сборка.
    pub(crate) fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.name() == name)
    }

    /// Знание, которое жалко потерять при сбое питания: пишется с подтверждением диска. Счёт
    /// мелких удач подождёт системной записи, иначе каждая команда платила бы за диск.
    pub(crate) const fn durable(self) -> bool {
        matches!(self, Self::Skills | Self::Leaves)
    }
}

/// Как искать знание. Пустая программа: знание общее для всех.
#[derive(Debug, Clone, Copy, Default)]
pub struct Card<'a> {
    /// Программа или сайт.
    pub app: &'a str,
    /// Версия программы, на которой знание получено.
    pub version: &'a str,
    /// Слова для поиска на любых языках. Пусто: знание берут только по ключу.
    pub words: &'a str,
}
