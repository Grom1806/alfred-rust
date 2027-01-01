//! Условие удаления и то, что показывает ячейка.

use super::super::{Res, Val};
use super::refuse;
use crate::ops::FilterRule;

/// Что показывает ячейка: в самой ячейке дата — число дней, а 10 % — 0,1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::drive) enum Shown {
    Plain,
    Percent,
    Date,
}

impl Shown {
    pub(in crate::drive) fn of(format: &str) -> Self {
        // Слова в кавычках, скобках и знаки после `\`, `_`, `*` — не коды формата.
        let mut chars = format.chars();
        let mut codes = String::new();
        while let Some(c) = chars.next() {
            match c {
                '"' => while chars.next().is_some_and(|c| c != '"') {},
                '[' => while chars.next().is_some_and(|c| c != ']') {},
                '\\' | '_' | '*' => {
                    chars.next();
                }
                c => codes.push(c.to_ascii_lowercase()),
            }
        }
        if codes != "general" && codes.contains(['y', 'd', 'h', 's', 'm']) {
            Self::Date
        } else if codes.contains('%') {
            Self::Percent
        } else {
            Self::Plain
        }
    }
}

/// Условие удаления, разобранное до первой ячейки.
pub(super) struct Wanted {
    rule: FilterRule,
    text: String,
    number: Option<f64>,
    percent: bool,
}

impl Wanted {
    pub(super) fn new(rule: FilterRule, value: Option<&str>) -> Res<Self> {
        let text = value.unwrap_or_default().trim().to_lowercase();
        let plain: String = text.chars().filter(|c| !c.is_whitespace()).collect();
        let percent = plain.ends_with('%');
        let number = plain
            .trim_end_matches('%')
            .replace(',', ".")
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite());
        let compares = matches!(
            rule,
            FilterRule::Greater | FilterRule::Less | FilterRule::AtLeast | FilterRule::AtMost
        );
        if (compares && number.is_none()) || (rule != FilterRule::Empty && text.is_empty()) {
            return Err(refuse("не понял условие удаления"));
        }
        Ok(Self {
            rule,
            text,
            number,
            percent,
        })
    }

    pub(super) fn matches<O>(&self, cell: Option<&Val<O>>, shown: Shown) -> Res<bool> {
        let found = match cell {
            Some(Val::Num(n)) => Some(*n),
            Some(Val::Int(n)) => Some(f64::from(*n)),
            _ => None,
        };
        let written = match cell {
            Some(Val::Str(t)) => t.trim().to_lowercase(),
            _ => found.map_or_else(String::new, |n| n.to_string()),
        };
        if self.rule == FilterRule::Empty {
            return Ok(matches!(cell, Some(Val::Str(_) | Val::Empty)) && written.is_empty());
        }
        let number = match (found, shown) {
            (Some(_), Shown::Date) => {
                return Err(refuse("не удаляю по датам: назовите номера строк"));
            }
            // Без знака «%» неясно, доля это или проценты: мозг видит 10 % как 0.1.
            (Some(_), Shown::Percent) if self.percent && self.rule != FilterRule::Contains => {
                self.number.map(|n| n / 100.0)
            }
            (Some(_), Shown::Percent) => return Err(refuse("не понял условие удаления")),
            (Some(_), Shown::Plain) if self.percent => {
                return Err(refuse("не понял условие удаления"));
            }
            _ => self.number,
        };
        Ok(match self.rule {
            FilterRule::Contains => written.contains(&self.text),
            FilterRule::Equals => match (found, number) {
                (Some(a), Some(b)) => (a - b).abs() < 1e-9,
                _ => written == self.text,
            },
            // Больше и меньше сравнивают только числа.
            FilterRule::Greater => found.zip(number).is_some_and(|(a, b)| a > b),
            FilterRule::Less => found.zip(number).is_some_and(|(a, b)| a < b),
            FilterRule::AtLeast => found.zip(number).is_some_and(|(a, b)| a >= b),
            FilterRule::AtMost => found.zip(number).is_some_and(|(a, b)| a <= b),
            FilterRule::Empty => false,
        })
    }
}
