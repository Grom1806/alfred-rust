//! Чистка таблицы хозяина: столбец к настоящим числам, датам и одинаково написанным словам,
//! повторы строк. Значения разбирает код, мозг только называет столбец.

use std::collections::{HashMap, HashSet};

use super::excel::Sheet;
use super::excel_data::missing;
use super::excel_edit::{Shown, letters, refuse};
use super::{Com, ComError, Res, Session, Val, literal};
use crate::ops::CleanAs;
use crate::{calendar, numbers};

/// Столько неразобранных ячеек называется по адресам.
const NAMED: usize = 8;

/// Слова без лишних пробелов.
fn tidy(text: &str) -> String {
    text.split(|c: char| c.is_whitespace() || c == '\u{a0}')
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Одно и то же слово, как бы его ни набрали.
fn same(text: &str) -> String {
    tidy(text).to_lowercase().replace('ё', "е")
}

/// Лучшее написание для каждого слова: обычное, а не ЗАГЛАВНЫМИ и не строчными, затем самое
/// частое, затем первое.
fn spellings<'a>(texts: impl Iterator<Item = &'a str>) -> HashMap<String, String> {
    let mut seen: HashMap<String, Vec<(String, usize)>> = HashMap::new();
    for text in texts {
        let clean = tidy(text);
        let kinds = seen.entry(same(text)).or_default();
        match kinds.iter_mut().find(|(known, _)| *known == clean) {
            Some((_, n)) => *n += 1,
            None => kinds.push((clean, 1)),
        }
    }
    let usual =
        |text: &str| text.chars().any(char::is_uppercase) && text.chars().any(char::is_lowercase);
    seen.into_iter()
        .filter_map(|(key, kinds)| {
            let mut best: Option<(String, usize)> = None;
            for (text, n) in kinds {
                let better = best
                    .as_ref()
                    .is_none_or(|(b, m)| (usual(&text), n) > (usual(b), *m));
                if better {
                    best = Some((text, n));
                }
            }
            Some((key, best?.0))
        })
        .collect()
}

/// Ячейка для сравнения строк. Текст равен только тексту: «00123» не 123, а длинные номера
/// счетов как числа слились бы. Набранные текстом числа сначала приводит `clean`.
fn compared<O>(value: &Val<O>) -> String {
    match value {
        Val::Num(n) => format!("{n:?}\u{1}"),
        Val::Int(n) => format!("{:?}\u{1}", f64::from(*n)),
        Val::Str(t) => same(t),
        Val::Bool(yes) => format!("{yes}\u{1}"),
        _ => String::new(),
    }
}

/// Слово для ячейки: похожее на число, дату или «да/нет» программы остаётся словом.
fn as_words(text: &str) -> String {
    let logical = ["истина", "ложь", "true", "false"].contains(&text.to_lowercase().as_str());
    if logical || text.contains(|c: char| c.is_ascii_digit()) {
        format!("'{text}")
    } else {
        literal(text)
    }
}

/// Прочитанный столбец: строка, число и свой вид ячейки; и строки, которые не разобрались.
type Read = (Vec<(u32, f64, Option<String>)>, Vec<u32>);

/// Даты столбца. Американский порядок в одной ячейке делает неясными «03/04» и в остальных.
fn as_dates(typed: &[(u32, &str)]) -> Read {
    let (mut good, mut unread) = (Vec::new(), Vec::new());
    let american = typed.iter().any(|(_, t)| calendar::month_first(t));
    for (row, text) in typed {
        match calendar::date(text).filter(|_| !(american && calendar::either_order(text))) {
            Some(day) => good.push((*row, day, None)),
            None => unread.push(*row),
        }
    }
    (good, unread)
}

/// Числа столбца. Знак дробной части берётся у ячеек, где он ясен; разные валюты это отказ.
fn as_numbers(typed: &[(u32, &str)], format: &str) -> Res<Read> {
    let mut signs = typed.iter().filter_map(|(_, t)| {
        let sign = numbers::decimal_sign(t)?;
        numbers::number(t, None).map(|_| sign)
    });
    let sign = signs.next().filter(|first| signs.all(|s| s == *first));
    let (mut good, mut unread) = (Vec::new(), Vec::new());
    let mut money = numbers::money_of(format);
    let shown = money.is_some();
    for (row, text) in typed {
        let Some(read) = numbers::number(text, sign) else {
            unread.push(*row);
            continue;
        };
        if let Some(now) = read.currency {
            if money.is_some_and(|known| known != now) {
                return Err(refuse("в столбце разные валюты, числами их не свести"));
            }
            money = Some(now);
        }
        good.push((*row, read.value, read.percent.then(|| "0.00%".to_owned())));
    }
    // Знак валюты уходит из текста в вид ячейки.
    if let Some(money) = money.filter(|_| !shown) {
        for (_, _, format) in &mut good {
            format.get_or_insert_with(|| format!("#,##0.00 \"{money}\""));
        }
    }
    Ok((good, unread))
}

impl<O: Clone> Sheet<O> {
    /// Привести столбец. Что не разобралось, остаётся как было и называется в ошибке.
    pub(super) fn clean<C: Com<Obj = O>>(
        &mut self,
        s: &Session<'_, C>,
        column: &str,
        to: CleanAs,
    ) -> Res<()> {
        if self.table.is_none() {
            return Err(refuse("нет открытой таблицы"));
        }
        let table = self.read_table(s, std::iter::once(column))?;
        let at = table
            .column(column)
            .ok_or_else(|| ComError::Failed(missing(column)))?;
        if table.last <= table.top {
            return Err(refuse("в таблице нет строк"));
        }
        let l = letters(at);
        let first = table.top + 1;
        let data = self.range(s, &format!("{l}{first}:{l}{}", table.last))?;
        let formulas = s.grid(&data, "Formula")?;
        let values = s.grid(&data, "Value2")?;
        let typed: Vec<(u32, &str)> = (first..)
            .zip(values.iter().zip(&formulas))
            .filter_map(|(row, (value, formula))| {
                let own = matches!(formula.first(), Some(Val::Str(f)) if f.starts_with('='));
                match value.first() {
                    Some(Val::Str(t)) if !own && !t.trim().is_empty() => Some((row, t.as_str())),
                    _ => None,
                }
            })
            .collect();
        if to == CleanAs::Text {
            let best = spellings(typed.iter().map(|(_, t)| *t));
            for (row, text) in typed {
                let Some(good) = best.get(&same(text)).filter(|good| *good != text) else {
                    continue;
                };
                let good = as_words(good);
                s.put(
                    &self.range(s, &format!("{l}{row}"))?,
                    "Value2",
                    Val::Str(good),
                )?;
            }
            return Ok(());
        }
        // Вид берётся у настоящих значений столбца: текстовый формат оставил бы и число текстом.
        let format = self.shown_as(s, &l, first, &values, to)?;
        let (good, unread) = if to == CleanAs::Date {
            self.usual_days(s)?;
            as_dates(&typed)
        } else {
            as_numbers(&typed, &format)?
        };
        for (row, value, own) in good {
            let cell = self.range(s, &format!("{l}{row}"))?;
            let format = own.unwrap_or_else(|| format.clone());
            s.put(&cell, "NumberFormat", Val::Str(format))?;
            s.put(&cell, "Value2", Val::Num(value))?;
        }
        if unread.is_empty() {
            return Ok(());
        }
        let count = unread.len();
        let named = unread.iter().take(NAMED).map(|row| format!("{l}{row}"));
        Err(ComError::Failed(format!(
            "«{column}»: не разобрал ячеек {count}: {}",
            named.collect::<Vec<_>>().join(", ")
        )))
    }

    /// Формат первой настоящей ячейки столбца; без неё обычный для чисел или дат.
    fn shown_as<C: Com<Obj = O>>(
        &self,
        s: &Session<'_, C>,
        l: &str,
        first: u32,
        values: &[Vec<Val<O>>],
        to: CleanAs,
    ) -> Res<String> {
        let usual = if to == CleanAs::Date {
            "dd.mm.yyyy"
        } else {
            "General"
        };
        let real = values
            .iter()
            .position(|line| matches!(line.first(), Some(Val::Num(_) | Val::Int(_))));
        let Some(row) = real.and_then(|i| u32::try_from(i).ok()) else {
            return Ok(usual.to_owned());
        };
        let format = s.text(
            &self.range(s, &format!("{l}{}", first + row))?,
            "NumberFormat",
        )?;
        let fits = match (Shown::of(&format), to) {
            (Shown::Date, CleanAs::Date) => true,
            (Shown::Plain, CleanAs::Number) => !format.is_empty() && format != "@",
            _ => false,
        };
        Ok(if fits { format } else { usual.to_owned() })
    }

    /// Убрать строки, повторяющие одну из строк выше: целиком или по названным столбцам.
    pub(super) fn remove_duplicates<C: Com<Obj = O>>(
        &mut self,
        s: &Session<'_, C>,
        columns: &[String],
    ) -> Res<()> {
        self.removable(s)?;
        let table = self.read_table(s, columns.iter().map(String::as_str))?;
        let mut compare = Vec::new();
        for name in columns {
            let at = table
                .column(name)
                .ok_or_else(|| ComError::Failed(missing(name)))?;
            compare.push(at);
        }
        if columns.is_empty() {
            compare.extend(table.left..=table.right());
        }
        if table.last <= table.top {
            return Err(refuse("в таблице нет строк"));
        }
        let span = format!(
            "{}{}:{}{}",
            letters(table.left),
            table.top + 1,
            letters(table.right()),
            table.last
        );
        let mut seen = HashSet::new();
        let mut twice = Vec::new();
        for (row, line) in (table.top + 1..).zip(s.grid(&self.range(s, &span)?, "Value2")?) {
            let key: Vec<String> = compare
                .iter()
                .map(|at| {
                    let value = line.get((at - table.left) as usize);
                    value.map_or_else(String::new, compared)
                })
                .collect();
            // Пустые строки повторами друг друга не считаются.
            if key.iter().any(|v| !v.is_empty()) && !seen.insert(key) {
                twice.push(row);
            }
        }
        if twice.is_empty() {
            return Err(refuse("повторов нет"));
        }
        self.delete_these(s, &twice)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::{as_numbers, as_words, compared, same, spellings};
    use crate::drive::Val;

    /// Похожие коды и счета не повторы, а слова-числа не превращаются в даты.
    #[test]
    fn codes_accounts_and_money_are_not_mixed_up() {
        let text = |t: &str| compared(&Val::<()>::Str(t.to_owned()));
        for (a, b) in [
            ("40817810099910004312", "40817810099910004313"),
            ("00123", "123"),
            ("1.10", "1.1"),
            ("100 €", "100 ₽"),
        ] {
            assert_ne!(text(a), text(b), "{a}");
        }
        assert_ne!(text("5.0"), compared(&Val::<()>::Num(5.0)));
        assert_eq!(as_words("10-12"), "'10-12");
        assert!(as_numbers(&[(2, "100 €"), (3, "100 ₽")], "General").is_err());
        // У настоящих чисел столбца евро, а набраны рубли.
        assert!(as_numbers(&[(3, "100 ₽")], "[$€-407] #,##0.00").is_err());
        // «1.200» рядом с «12,50» это тысяча двести, а само по себе неясно.
        let (good, unread) = as_numbers(&[(2, "12,50"), (3, "1.200"), (4, "007")], "0").unwrap();
        assert_eq!((good[1].1.to_bits(), unread), (1200f64.to_bits(), vec![4]));
        let (good, unread) = as_numbers(&[(2, "1.200")], "0").unwrap();
        assert_eq!((good.len(), unread), (0, vec![2]));
    }

    #[test]
    fn one_name_gets_one_usual_spelling() {
        let names = [
            " Иванов",
            "ИВАНОВ",
            "ИВАНОВ",
            "иванов",
            "Петров  А.",
            "Петров А.",
        ];
        let best = spellings(names.into_iter());
        assert_eq!(best[&same("иванов ")], "Иванов");
        assert_eq!(best[&same("Петров\u{a0}А.")], "Петров А.");
    }
}
