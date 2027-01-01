//! Метки: их видит и называет мозг вместо значений.

use std::fmt;

use crate::Site;

/// Одно данное хозяина. Карты и паспорта здесь нет намеренно.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// Имя.
    FirstName,
    /// Фамилия.
    LastName,
    /// Улица.
    Street,
    /// Номер дома и квартиры.
    House,
    /// Индекс.
    PostCode,
    /// Город.
    City,
    /// Страна.
    Country,
    /// Телефон.
    Phone,
    /// Электронная почта.
    Email,
    /// Дата рождения.
    BirthDate,
}

impl Part {
    /// Все данные в порядке окна «Мои данные».
    pub const ALL: [Self; 10] = [
        Self::FirstName,
        Self::LastName,
        Self::Street,
        Self::House,
        Self::PostCode,
        Self::City,
        Self::Country,
        Self::Phone,
        Self::Email,
        Self::BirthDate,
    ];

    /// Имя записи на полке. Не менять: под ним лежит сохранённое.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::FirstName => "first-name",
            Self::LastName => "last-name",
            Self::Street => "street",
            Self::House => "house",
            Self::PostCode => "post-code",
            Self::City => "city",
            Self::Country => "country",
            Self::Phone => "phone",
            Self::Email => "email",
            Self::BirthDate => "birth-date",
        }
    }

    /// Название для хозяина и для метки.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::FirstName => "моё имя",
            Self::LastName => "моя фамилия",
            Self::Street => "моя улица",
            Self::House => "мой дом",
            Self::PostCode => "мой индекс",
            Self::City => "мой город",
            Self::Country => "моя страна",
            Self::Phone => "мой телефон",
            Self::Email => "моя почта",
            Self::BirthDate => "моя дата рождения",
        }
    }
}

/// Что из данных хозяина поставить в поле: одно или собранное из нескольких.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mine {
    /// Одно данное.
    One(Part),
    /// Имя и фамилия в одном поле.
    FullName,
    /// Фамилия и имя: в таком порядке их просят «ФИО» и «Name, Vorname».
    LastFirst,
    /// Улица с домом в одном поле.
    StreetHouse,
    /// Индекс с городом в одном поле.
    PostCity,
    /// Весь адрес в одном поле, без страны.
    Address,
}

impl Mine {
    /// Собранное из нескольких данных.
    const WHOLE: [Self; 5] = [
        Self::FullName,
        Self::LastFirst,
        Self::StreetHouse,
        Self::PostCity,
        Self::Address,
    ];

    /// Название для хозяина и для метки.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::One(part) => part.title(),
            Self::FullName => "мои имя и фамилия",
            Self::LastFirst => "мои фамилия и имя",
            Self::StreetHouse => "мои улица и дом",
            Self::PostCity => "мои индекс и город",
            Self::Address => "мой адрес",
        }
    }

    /// Входит ли `other` в это целиком: улица и индекс входят в адрес.
    pub fn has(self, other: Self) -> bool {
        other.parts().all(|p| self.parts().any(|own| own == p))
    }

    /// Какие данные в нём.
    pub fn parts(self) -> impl Iterator<Item = Part> {
        self.pieces().iter().map(|(part, _)| *part)
    }

    /// Из чего собрано: данное и знак перед ним.
    pub(crate) const fn pieces(self) -> &'static [(Part, &'static str)] {
        match self {
            Self::One(Part::FirstName) => &[(Part::FirstName, "")],
            Self::One(Part::LastName) => &[(Part::LastName, "")],
            Self::One(Part::Street) => &[(Part::Street, "")],
            Self::One(Part::House) => &[(Part::House, "")],
            Self::One(Part::PostCode) => &[(Part::PostCode, "")],
            Self::One(Part::City) => &[(Part::City, "")],
            Self::One(Part::Country) => &[(Part::Country, "")],
            Self::One(Part::Phone) => &[(Part::Phone, "")],
            Self::One(Part::Email) => &[(Part::Email, "")],
            Self::One(Part::BirthDate) => &[(Part::BirthDate, "")],
            Self::FullName => &[(Part::FirstName, ""), (Part::LastName, " ")],
            Self::LastFirst => &[(Part::LastName, ""), (Part::FirstName, " ")],
            Self::StreetHouse => &[(Part::Street, ""), (Part::House, " ")],
            Self::PostCity => &[(Part::PostCode, ""), (Part::City, " ")],
            Self::Address => &[
                (Part::Street, ""),
                (Part::House, " "),
                (Part::PostCode, ", "),
                (Part::City, " "),
            ],
        }
    }
}

/// Метка, которую мозг видит вместо значения.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Label {
    /// Данные хозяина: `[мой телефон]`.
    Mine(Mine),
    /// Код входа: `[код от github.com]`.
    Code(Site),
    /// Код из письма, адреса которого не видно: `[код из письма]`. Имя отправителя пишет кто угодно,
    /// мозгу его не отдаём.
    LetterCode,
}

impl Label {
    /// Метка данных из слов мозга. Код так не назвать: его ставит только согласие хозяина.
    #[must_use]
    pub fn mine(text: &str) -> Option<Mine> {
        let name = text.trim().trim_start_matches('[').trim_end_matches(']');
        let name = name.trim().to_lowercase();
        let ones = Part::ALL.into_iter().map(Mine::One);
        let named = ones.chain(Mine::WHOLE).find(|m| m.title() == name);
        // «[мой номер телефона]», «[мой email]»: то же другими словами.
        named.or_else(|| match Part::named_in(&name)[..] {
            [one] => Some(Mine::One(one)),
            [Part::FirstName, Part::LastName] => Some(Mine::FullName),
            [
                Part::Street,
                Part::House,
                Part::PostCode,
                Part::City,
                Part::Country,
            ] => Some(Mine::Address),
            _ => None,
        })
    }
}

/// Кусок того, что мозг просит вписать: его слова или метка.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece {
    /// Слова мозга: печатаются как есть.
    Said(Box<str>),
    /// Данное хозяина: значение ставит карман.
    Mine(Mine),
}

/// Что за метки в тексте, который мозг просит вписать.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wanted {
    /// Меток нет, это обычный текст.
    Plain,
    /// `[мои данные]`: вся форма.
    Form,
    /// `[моё имя] [моя фамилия]`: слова и метки по порядку.
    Pieces(Vec<Piece>),
    /// Похоже на метку, а данного такого нет: `[мой паспорт]`, `[код от github.com]`. Печатать такое
    /// буквами в поле незачем.
    Strange,
}

/// Начала слов, с которых начинается метка.
const LABELS: [&str; 6] = ["мой", "моя", "моё", "мое", "мои", "код"];
/// Метка всей формы.
const FORM: &str = "мои данные";

impl Wanted {
    /// Разобрать текст мозга.
    #[must_use]
    pub fn of(text: &str) -> Self {
        let mut pieces = Vec::new();
        let mut rest = text;
        let mut said = String::new();
        while let Some(from) = rest.find('[') {
            let Some(len) = rest[from..].find(']') else {
                break;
            };
            let (before, label) = (&rest[..from], &rest[from + 1..from + len]);
            rest = &rest[from + len + 1..];
            said.push_str(before);
            let low = label.trim().to_lowercase();
            let first = low.split_whitespace().next().unwrap_or("");
            if low == FORM {
                return Self::Form;
            }
            // Скобки бывают и в обычном тексте: «[1]», «[x]».
            if !LABELS.contains(&first) {
                said.push('[');
                said.push_str(label);
                said.push(']');
                continue;
            }
            let Some(mine) = Label::mine(label) else {
                return Self::Strange;
            };
            if !said.is_empty() {
                pieces.push(Piece::Said(std::mem::take(&mut said).into()));
            }
            pieces.push(Piece::Mine(mine));
        }
        if pieces.is_empty() {
            return Self::Plain;
        }
        said.push_str(rest);
        if !said.is_empty() {
            pieces.push(Piece::Said(said.into()));
        }
        Self::Pieces(pieces)
    }
}

impl fmt::Display for Label {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Mine(mine) => write!(f, "[{}]", mine.title()),
            Self::Code(site) => write!(f, "[код от {site}]"),
            Self::LetterCode => f.write_str("[код из письма]"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_are_told_from_plain_text() {
        let mine = |m| Piece::Mine(m);
        let said = |t: &str| Piece::Said(t.into());
        let (first, last) = (Mine::One(Part::FirstName), Mine::One(Part::LastName));
        for (text, want) in [
            ("привет [1] и [x]", Wanted::Plain),
            ("[моя почта", Wanted::Plain),
            ("[мои данные]", Wanted::Form),
            ("[мой паспорт]", Wanted::Strange),
            ("[код от github.com]", Wanted::Strange),
            (
                "[Моё имя] [моя фамилия]",
                Wanted::Pieces(vec![mine(first), said(" "), mine(last)]),
            ),
            (
                "см. [1], звоните [мой номер телефона] после 18",
                Wanted::Pieces(vec![
                    said("см. [1], звоните "),
                    mine(Mine::One(Part::Phone)),
                    said(" после 18"),
                ]),
            ),
            (
                "[мой email]",
                Wanted::Pieces(vec![mine(Mine::One(Part::Email))]),
            ),
        ] {
            assert_eq!(Wanted::of(text), want, "{text}");
        }
        // Своя метка читается обратно, какой бы она ни была.
        let ones = Part::ALL.into_iter().map(Mine::One);
        for one in ones.chain(Mine::WHOLE) {
            assert_eq!(Label::mine(&Label::Mine(one).to_string()), Some(one));
        }
    }
}
