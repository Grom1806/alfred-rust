//! Вопросы о папке: сколько весит и что в ней появилось. Только чтение.

use serde::{Deserialize, Serialize};

/// Что хозяин спросил о папке.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FolderAsk {
    /// Сколько весит вместе со всем, что внутри.
    Size,
    /// Какие файлы в ней появились за срок.
    Fresh(Period),
}

/// Календарный день.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Day {
    /// Год.
    pub year: u16,
    /// Месяц `1..=12`.
    pub month: u8,
    /// Число `1..=31`.
    pub day: u8,
}

/// Срок, за который спрашивают.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Period {
    /// Сегодня.
    Today,
    /// Вчера.
    Yesterday,
    /// Последние N суток.
    LastDays(u16),
    /// С одного дня по другой, оба включительно.
    Between(Day, Day),
    /// За всё время: что вообще лежит в папке.
    Ever,
}

impl Day {
    /// `YYYY-MM-DD`; дня, которого в месяце нет, не бывает.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = text.splitn(3, '-');
        let year: u16 = parts.next()?.parse().ok()?;
        let month: u8 = parts.next()?.parse().ok()?;
        let day: u8 = parts.next()?.parse().ok()?;
        let day = Self { year, month, day };
        ((1970..=9999).contains(&year) && day.exists()).then_some(day)
    }
}

impl Period {
    /// Срок из плана: `today`, `yesterday`, `7d`, `week`, `month`, `all`, день или `день..день`.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let low = text.trim().to_ascii_lowercase();
        Some(match low.as_str() {
            "today" => Self::Today,
            "yesterday" => Self::Yesterday,
            "week" => Self::LastDays(7),
            "month" => Self::LastDays(30),
            "all" => Self::Ever,
            _ => {
                if let Some(n) = low.strip_suffix('d') {
                    return n.parse().ok().filter(|n| *n > 0).map(Self::LastDays);
                }
                let (from, to) = low.split_once("..").unwrap_or((&low, &low));
                let (from, to) = (Day::parse(from.trim())?, Day::parse(to.trim())?);
                if from > to {
                    return None;
                }
                Self::Between(from, to)
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_period_is_a_word_days_or_real_dates() {
        let day = |month, day| Day {
            year: 2026,
            month,
            day,
        };
        assert_eq!(Period::parse(" Today "), Some(Period::Today));
        assert_eq!(Period::parse("all"), Some(Period::Ever));
        assert_eq!(Period::parse("3d"), Some(Period::LastDays(3)));
        let one = Period::Between(day(12, 5), day(12, 5));
        assert_eq!(Period::parse("2026-12-05"), Some(one));
        let many = Period::Between(day(11, 30), day(12, 5));
        assert_eq!(Period::parse("2026-11-30..2026-12-05"), Some(many));
        for no in ["", "0d", "сегодня", "2026-02-30", "2026-12-05..2026-12-01"] {
            assert_eq!(Period::parse(no), None, "{no}");
        }
    }
}
