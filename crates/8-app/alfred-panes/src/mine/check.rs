//! Мягкая проверка вписанного: понятно ли оно Альфреду. Запретов нет, есть подсказка словами.

/// Почему записать пока нельзя, словами для хозяина.
pub(super) type Why = &'static str;

/// Почта: хоть что-то по обе стороны знака «@».
pub(super) fn email(text: &str) -> Result<String, Why> {
    let sides = text.split_once('@');
    if sides.is_some_and(|(name, place)| !name.is_empty() && !place.is_empty()) {
        Ok(text.to_owned())
    } else {
        Err("Не записано: в почте нужен знак @")
    }
}

/// День, месяц и год в любом обычном виде; отвечает всегда одинаково, как `01.02.1999`.
pub(super) fn date(text: &str, this_year: u32) -> Result<String, Why> {
    let [day, month, year] =
        parts_of(text, this_year).ok_or("Не записано: нужны день, месяц и год")?;
    let real = (1..=12).contains(&month) && (1..=days_in(month, year)).contains(&day);
    if !real || year < 1900 {
        return Err("Не записано: такого дня не было");
    }
    if year > this_year {
        return Err("Не записано: этот день ещё не наступил");
    }
    Ok(format!("{day:02}.{month:02}.{year:04}"))
}

/// Кусок записи: число с количеством цифр в нём или месяц словом.
#[derive(Clone, Copy)]
enum Piece {
    Number(u32, usize),
    Month(u32),
}

fn parts_of(text: &str, this_year: u32) -> Option<[u32; 3]> {
    let pieces = pieces_of(text)?;
    // Две цифры года: наступивший век или прошлый.
    let whole = |year: u32, digits: usize| match digits {
        2 if year > this_year % 100 => Some(this_year / 100 * 100 - 100 + year),
        2 => Some(this_year / 100 * 100 + year),
        4 => Some(year),
        _ => None,
    };
    match *pieces {
        [
            Piece::Number(year, 4),
            Piece::Number(month, _),
            Piece::Number(day, _),
        ] => Some([day, month, year]),
        [
            Piece::Number(day, _),
            Piece::Number(month, _) | Piece::Month(month),
            Piece::Number(year, n),
        ] => Some([day, month, whole(year, n)?]),
        // Восемь цифр подряд.
        [Piece::Number(all, 8)] => Some([all / 1_000_000, all / 10_000 % 100, all % 10_000]),
        _ => None,
    }
}

fn pieces_of(text: &str) -> Option<Vec<Piece>> {
    let mut pieces = Vec::new();
    for word in text.split(|c: char| !c.is_alphanumeric()) {
        // Число и слово бывают написаны слитно: «1999г».
        let edge = word.find(|c: char| !c.is_ascii_digit());
        let (digits, letters) = word.split_at(edge.unwrap_or(word.len()));
        if !digits.is_empty() {
            pieces.push(Piece::Number(digits.parse().ok()?, digits.len()));
        }
        match letters.to_lowercase().as_str() {
            "" | "г" | "год" | "года" | "го" | "е" => {}
            letters => pieces.push(Piece::Month(month_of(letters)?)),
        }
    }
    Some(pieces)
}

/// Месяц по первым буквам: их хватает и для «фев», и для «февраля».
fn month_of(letters: &str) -> Option<u32> {
    const NAMES: [&str; 12] = [
        "янв", "фев", "мар", "апр", "ма", "июн", "июл", "авг", "сен", "окт", "ноя", "дек",
    ];
    let found = NAMES.iter().position(|name| letters.starts_with(name))?;
    Some(found as u32 + 1)
}

fn days_in(month: u32, year: u32) -> u32 {
    let leap = year.is_multiple_of(4) && !year.is_multiple_of(100) || year.is_multiple_of(400);
    match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_date_is_understood_in_any_usual_form() {
        for text in [
            "1.2.1999",
            "01/02/1999",
            "1 февраля 1999",
            "1 февраля 1999 г.",
            "1-е февраля 1999г",
            "01.02.99",
            "1999-02-01",
            "01021999",
            " 1 фев. 1999 года ",
        ] {
            assert_eq!(date(text, 2026).as_deref(), Ok("01.02.1999"), "{text}");
        }
        assert_eq!(date("9 мая 05", 2026).as_deref(), Ok("09.05.2005"));
        assert_eq!(date("3 марта 27", 2026).as_deref(), Ok("03.03.1927"));
        assert_eq!(date("29.2.2000", 2026).as_deref(), Ok("29.02.2000"));
    }

    #[test]
    fn what_is_not_a_date_gets_a_hint_and_not_a_guess() {
        for text in [
            "1999",
            "февраль",
            "1.2",
            "2/13/1999",
            "31.02.1999",
            "29.2.1900",
            "0.1.1999",
            "1.2.199",
            "1.2.2199",
            "1.2.1999 утром",
            "1.2.3.1999",
            "99999999999.1.1999",
            "٣.٢.١٩٩٩",
        ] {
            assert!(date(text, 2026).is_err(), "{text}");
        }
    }

    #[test]
    fn mail_needs_both_sides_of_the_sign() {
        assert!(email("anna@mail.com").is_ok() && email("анна@почта.рф").is_ok());
        assert!(
            ["anna", "@", "anna@", "@mail.com"]
                .iter()
                .all(|text| email(text).is_err())
        );
    }
}
