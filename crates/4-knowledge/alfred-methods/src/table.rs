//! Таблица глазами приёма: где шапка и строки, как зовутся столбцы. Значений ячеек нет.

use crate::phrase::{same, words};

/// Что лежит в столбце.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Числа.
    Number,
    /// Даты и время: в листе это тоже числа, но складывать их нельзя.
    Date,
    /// Слова.
    Text,
    /// Пусто.
    Empty,
}

impl Kind {
    /// Вид с учётом формата чисел из карты листа: дату от числа отличает только он.
    #[must_use]
    pub fn formatted(self, format: &str) -> Self {
        let mut plain = String::new();
        let mut skip = None;
        for c in format.to_lowercase().chars() {
            match (skip, c) {
                (Some(end), _) if c == end => skip = None,
                (Some(_), _) => {}
                (None, '"') => skip = Some('"'),
                (None, '[') => skip = Some(']'),
                _ => plain.push(c),
            }
        }
        let date = plain.contains(['y', 'd', 'h', 'г', 'д', 'ч']) || plain.contains("mm");
        if self == Self::Number && date {
            Self::Date
        } else {
            self
        }
    }
}

/// Слова шапок, под которыми числа не складывают: это обозначения, а не количества.
const MARKS: [&str; 22] = [
    "дата",
    "год",
    "месяц",
    "день",
    "время",
    "срок",
    "номер",
    "код",
    "телефон",
    "индекс",
    "артикул",
    "инн",
    "счет",
    "id",
    "no",
    "date",
    "year",
    "month",
    "day",
    "number",
    "code",
    "phone",
];

/// Столбец таблицы.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    /// Номер столбца на листе с единицы.
    pub index: u32,
    /// Слова шапки.
    pub name: String,
    /// Что в нём лежит.
    pub kind: Kind,
}

/// Одна таблица листа.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    /// Строка шапки.
    pub head: u32,
    /// Первая строка данных.
    pub first: u32,
    /// Последняя строка данных без итогов.
    pub last: u32,
    /// Последняя занятая строка вместе с итогами.
    pub end: u32,
    /// Столбцы подряд слева направо.
    pub columns: Vec<Column>,
}

impl Table {
    /// Строки и столбцы идут по порядку и без дыр: иначе «следующий столбец» ничего не значит.
    pub(crate) fn sound(&self) -> bool {
        self.head >= 1
            && self.head < self.first
            && self.first <= self.last
            && self.last <= self.end
            && !self.columns.is_empty()
            && self
                .columns
                .windows(2)
                .all(|w| w[1].index == w[0].index + 1)
    }

    pub(crate) fn left(&self) -> u32 {
        self.columns.first().map_or(1, |c| c.index)
    }

    pub(crate) fn right(&self) -> u32 {
        self.columns.last().map_or(1, |c| c.index)
    }

    /// Диапазон диаграммы одного столбца с подписями из первого; рядом стоящие одним куском.
    /// `None`: первый столбец не слова, подписывать нечем.
    pub(crate) fn plotted(&self, column: u32) -> Option<String> {
        let left = self.left();
        if column <= left || self.at(left)?.kind != Kind::Text {
            return None;
        }
        let (a, c) = (letters(left), letters(self.at(column)?.index));
        let (head, last) = (self.head, self.last);
        Some(if column == left + 1 {
            format!("{a}{head}:{c}{last}")
        } else {
            format!("{a}{head}:{a}{last},{c}{head}:{c}{last}")
        })
    }

    pub(crate) fn at(&self, index: u32) -> Option<&Column> {
        self.columns.iter().find(|c| c.index == index)
    }

    /// Столбец с точно такой шапкой; двух одинаковых шапок не различить.
    pub(crate) fn titled(&self, name: &str) -> Option<&Column> {
        let name = low(name);
        let mut found = self.columns.iter().filter(|c| low(&c.name) == name);
        let one = found.next()?;
        found.next().is_none().then_some(one)
    }

    /// Столбцы для «всех чисел». `None`: среди них даты, годы, номера или коды, и что из этого
    /// считать, решает мозг.
    pub(crate) fn numbers(&self) -> Option<Vec<&Column>> {
        let mark = |c: &Column| {
            c.kind == Kind::Date
                || c.kind == Kind::Number
                    && (c.name.contains('№')
                        || words(&c.name)
                            .iter()
                            .any(|w| MARKS.iter().any(|m| same(m, &w.low))))
        };
        if self.columns.iter().any(mark) {
            return None;
        }
        let number = |c: &&Column| c.kind == Kind::Number;
        Some(self.columns.iter().filter(number).collect())
    }
}

/// Без регистра, «ё» и лишних пробелов.
pub(crate) fn low(text: &str) -> String {
    text.trim().to_lowercase().replace('ё', "е")
}

/// Буквы столбца по номеру.
pub(crate) fn letters(mut n: u32) -> String {
    let mut out = Vec::new();
    while n > 0 {
        let r = u8::try_from((n - 1) % 26).unwrap_or(0);
        out.push(char::from(b'A' + r));
        n = (n - 1) / 26;
    }
    out.iter().rev().collect()
}

/// Номер столбца по буквам; `None`, если это не столбец.
pub(crate) fn number(letters: &str) -> Option<u32> {
    if letters.is_empty() || letters.len() > 3 {
        return None;
    }
    letters.bytes().try_fold(0, |n, b| {
        b.is_ascii_uppercase()
            .then(|| n * 26 + u32::from(b - b'A') + 1)
    })
}
