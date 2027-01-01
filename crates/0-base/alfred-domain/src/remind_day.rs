//! На какой день поставить напоминание. Сам календарный день считает тот, кто знает «сегодня».

use serde::{Deserialize, Serialize};

use crate::Day;

/// «В пятницу», «в эту пятницу» или «в следующую».
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WhichWeek {
    /// Просто день недели.
    Plain,
    /// «Эту», «ближайшую».
    This,
    /// «Следующую»: ближайшая это или через неделю, понятно не всегда.
    Next,
}

/// День напоминания.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RemindDay {
    /// Не назван: ближайшее такое время.
    Nearest,
    /// Завтра.
    Tomorrow,
    /// Через столько дней.
    InDays(u16),
    /// Через столько месяцев, в то же число.
    InMonths(u16),
    /// День недели, 0 - понедельник.
    Weekday(u8, WhichWeek),
    /// Число; неназванные месяц и год ближайшие.
    Date {
        /// Число месяца.
        day: u8,
        /// Месяц `1..=12`.
        month: Option<u8>,
        /// Год.
        year: Option<u16>,
    },
    /// Каждую неделю по этим дням: бит 0 - понедельник.
    Every(u8),
}

impl RemindDay {
    /// Все дни недели.
    pub const ALL: u8 = 0x7F;
    /// Понедельник-пятница.
    pub const WORKDAYS: u8 = 0x1F;

    /// Повтор словами: «каждый день», «по будням», «по средам и пятницам».
    #[must_use]
    pub fn every_words(mask: u8) -> String {
        const DAYS: [&str; 7] = [
            "понедельникам",
            "вторникам",
            "средам",
            "четвергам",
            "пятницам",
            "субботам",
            "воскресеньям",
        ];
        match mask {
            Self::ALL => return "каждый день".to_owned(),
            Self::WORKDAYS => return "по будням".to_owned(),
            _ => {}
        }
        let days = DAYS.iter().enumerate().filter(|(i, _)| mask >> i & 1 == 1);
        let names: Vec<&str> = days.map(|(_, d)| *d).collect();
        match names.split_last() {
            Some((last, rest)) if !rest.is_empty() => {
                format!("по {} и {last}", rest.join(", "))
            }
            _ => format!("по {}", names.concat()),
        }
    }

    /// Не противоречит ли этот день тому, что назвал хозяин: «в пятницу» и пятница 25 декабря.
    #[must_use]
    pub fn fits(self, said: Self) -> bool {
        match (self, said) {
            (a, b) if a == b => true,
            // «Через месяц» и «завтра» без часов не сверить: день прозвучит в ответе.
            (Self::Date { .. }, Self::InDays(_) | Self::InMonths(_) | Self::Tomorrow) => true,
            (Self::Date { day, month, year }, Self::Weekday(w, _)) => {
                let (Some(month), Some(year)) = (month, year) else {
                    return false;
                };
                Day { year, month, day }.weekday() == w
            }
            (
                Self::Date { day, month, year },
                Self::Date {
                    day: d,
                    month: m,
                    year: y,
                },
            ) => day == d && (m.is_none() || month == m) && (y.is_none() || year == y),
            _ => false,
        }
    }
}

impl Day {
    /// Номер дня от 1970-01-01 (алгоритм Говарда Хиннанта, григорианский календарь).
    #[must_use]
    pub fn number(self) -> i64 {
        let (m, d) = (i64::from(self.month), i64::from(self.day));
        let y = i64::from(self.year) - i64::from(m <= 2);
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
        era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
    }

    /// День по номеру от 1970-01-01.
    #[must_use]
    pub fn from_number(number: i64) -> Option<Self> {
        let z = number + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let month = if mp < 10 { mp + 3 } else { mp - 9 };
        Some(Self {
            year: u16::try_from(yoe + era * 400 + i64::from(month <= 2)).ok()?,
            month: u8::try_from(month).ok()?,
            day: u8::try_from(doy - (153 * mp + 2) / 5 + 1).ok()?,
        })
    }

    /// То же число через `months` месяцев; нет такого числа, значит последнее в том месяце.
    #[must_use]
    pub fn after_months(self, months: u16) -> Option<Self> {
        let count = u32::from(self.year) * 12 + u32::from(self.month) - 1 + u32::from(months);
        let year = u16::try_from(count / 12).ok()?;
        let month = u8::try_from(count % 12 + 1).ok()?;
        let days = (1..=self.day).rev().map(|day| Self { year, month, day });
        days.into_iter().find(|day| day.exists())
    }

    /// День недели, 0 - понедельник.
    #[must_use]
    pub fn weekday(self) -> u8 {
        // 1970-01-01 четверг.
        u8::try_from((self.number() + 3).rem_euclid(7)).unwrap_or(0)
    }

    /// Есть ли такой день: 30 февраля не бывает.
    #[must_use]
    pub fn exists(self) -> bool {
        Self::from_number(self.number()) == Some(self)
    }
}
