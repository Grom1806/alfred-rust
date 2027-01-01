//! Дни таблицы Excel и обычные даты; даты, набранные словами.

/// День 1 января 1970 года в счёте Excel.
const EPOCH: i64 = 25_569;

/// Номер дня в Excel; `None`: такой даты нет или она раньше марта 1900 года, где счёт Excel сбит.
pub(crate) fn serial(year: i64, month: i64, day: i64) -> Option<f64> {
    if !(1901..=2199).contains(&year) || !(1..=12).contains(&month) || day < 1 {
        return None;
    }
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let of_era = y.rem_euclid(400);
    let of_year = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
    let days = era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468;
    let number = i32::try_from(days + EPOCH).map(f64::from).ok()?;
    // 31 февраля ушло бы в март.
    (civil(number)? == (year, month, day)).then_some(number)
}

/// Год, месяц и число дня Excel.
pub(crate) fn civil(number: f64) -> Option<(i64, i64, i64)> {
    if !(367.0..110_000.0).contains(&number) {
        return None;
    }
    #[allow(clippy::cast_possible_truncation)]
    let z = number.floor() as i64 - EPOCH + 719_468;
    let era = z.div_euclid(146_097);
    let of_era = z.rem_euclid(146_097);
    let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let shifted = (5 * of_year + 2) / 153;
    let day = of_year - (153 * shifted + 2) / 5 + 1;
    let month = if shifted < 10 {
        shifted + 3
    } else {
        shifted - 9
    };
    Some((year + era * 400 + i64::from(month <= 2), month, day))
}

/// Дата, набранная текстом: «05.03.2026», «5/3/26», «2026-03-05», «5 марта 2026 г.». Сначала
/// день, потом месяц; чего не понять наверняка, то `None`.
pub(crate) fn date(text: &str) -> Option<f64> {
    let text = text.trim().to_lowercase();
    let text = text
        .trim_end_matches("года")
        .trim_end_matches("г.")
        .trim_end_matches('г');
    let pieces: Vec<&str> = text
        .split(|c: char| c.is_whitespace() || matches!(c, '.' | '/' | '-' | ',' | '\u{a0}'))
        .filter(|p| !p.is_empty())
        .collect();
    let [first, middle, last] = pieces.as_slice() else {
        return None;
    };
    let number = |t: &str| {
        (t.len() <= 4 && t.bytes().all(|b| b.is_ascii_digit()))
            .then(|| t.parse::<i64>().ok())
            .flatten()
    };
    let month = number(middle).or_else(|| month(middle))?;
    if first.len() == 4 {
        return serial(number(first)?, month, number(last)?);
    }
    let year = match last.len() {
        4 => number(last)?,
        2 => match number(last)? {
            short @ 0..30 => 2000 + short,
            short => 1900 + short,
        },
        _ => return None,
    };
    serial(year, month, number(first)?)
}

/// Первые два числа даты без слов: «03/15/2026» это 3 и 15. Год впереди сюда не входит.
fn numeric(text: &str) -> Option<(u32, u32)> {
    let mut pieces = text.trim().split(['/', '-', '.']).map(str::trim);
    let short = |piece: Option<&str>| piece.filter(|p| p.len() <= 2)?.parse::<u32>().ok();
    Some((short(pieces.next())?, short(pieces.next())?))
}

/// Дата, которая бывает только американской: сначала месяц.
pub(crate) fn month_first(text: &str) -> bool {
    numeric(text).is_some_and(|(a, b)| (1..=12).contains(&a) && (13..=31).contains(&b))
}

/// Дата, где день и месяц можно спутать.
pub(crate) fn either_order(text: &str) -> bool {
    numeric(text).is_some_and(|(a, b)| a <= 12 && b <= 12)
}

fn month(word: &str) -> Option<i64> {
    const STEMS: [&str; 12] = [
        "янв", "фев", "мар", "апр", "ма", "июн", "июл", "авг", "сен", "окт", "ноя", "дек",
    ];
    let known = STEMS.iter().position(|stem| word.starts_with(stem))?;
    i64::try_from(known + 1).ok()
}

#[cfg(test)]
mod tests {
    use super::{civil, date, month_first, serial};

    #[test]
    fn typed_dates_are_read_and_doubtful_ones_are_not() {
        assert_eq!(serial(2026, 3, 1), Some(46_082.0));
        assert_eq!(civil(46_082.5), Some((2026, 3, 1)));
        for same in [
            "01.03.2026",
            "1/3/26",
            "2026-03-01",
            "1 марта 2026 г.",
            "1 мар 2026",
        ] {
            assert_eq!(date(same), Some(46_082.0), "{same}");
        }
        for not in ["31.02.2026", "13.13.2026", "март 2026", "итого", "1.3"] {
            assert_eq!(date(not), None, "{not}");
        }
        // Двузначный год как в самом Excel: до 29 это 2000-е.
        assert_eq!(date("01.05.85").and_then(civil), Some((1985, 5, 1)));
        assert!(
            month_first("03-15-2026") && !month_first("2026-03-15") && !month_first("15/03/2026")
        );
    }
}
