//! Ссылки на элементы экрана в строках плана: `press #12`, `set #5 = текст`.
//!
//! Номера выдаёт снимок экрана, который мозг получил вместе с фразой. Здесь только текстовая
//! подстановка: номер заменяется именем элемента до разбора строки, поэтому защита видит настоящее
//! имя кнопки («Оплатить») и решает по нему, а не по номеру.

/// Номер, которого нет в снимке или который устарел.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StaleRef(pub u32);

/// Слова, у которых цель - элемент сразу после слова.
const TARGET_FIRST: [&str; 9] = [
    "press",
    "toggle",
    "select",
    "expand",
    "collapse",
    "read",
    "right",
    "right_click",
    "hover",
];

/// Номер из слова `#12`; всё остальное — `None`.
fn ref_no(word: &str) -> Option<u32> {
    let digits = word.strip_prefix('#')?;
    if digits.is_empty() || digits.len() > 4 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// Подставить имя вместо `#N` в строке плана. `Ok(None)` — ссылок в строке нет.
///
/// `name_of(n)` отдаёт имя элемента или `None`, если номер неизвестен или снимок устарел.
///
/// # Errors
/// [`StaleRef`], если ссылка есть, а имени для неё нет.
pub fn substitute_refs(
    line: &str,
    name_of: &mut dyn FnMut(u32) -> Option<String>,
) -> Result<Option<String>, StaleRef> {
    let line = line.trim();
    let Some((verb, rest)) = line.split_once(char::is_whitespace) else {
        return Ok(None);
    };
    let verb = verb.to_ascii_lowercase();
    let rest = rest.trim_start();
    // Где в `rest` стоит слово-цель.
    let (skip_words, needs_eq) = if TARGET_FIRST.contains(&verb.as_str()) {
        (0, false)
    } else if verb == "scroll" {
        (1, false)
    } else if verb == "set" && rest.contains(" = ") {
        (0, true)
    } else {
        return Ok(None);
    };
    let mut start = 0;
    for _ in 0..skip_words {
        let Some(i) = rest[start..].find(char::is_whitespace) else {
            return Ok(None);
        };
        start += i;
        start += rest[start..].len() - rest[start..].trim_start().len();
    }
    let word_end = rest[start..]
        .find(char::is_whitespace)
        .map_or(rest.len(), |i| start + i);
    let word = &rest[start..word_end];
    let Some(n) = ref_no(word) else {
        return Ok(None);
    };
    if needs_eq && !rest[word_end..].trim_start().starts_with('=') {
        return Ok(None);
    }
    let name = match name_of(n) {
        Some(name) => name,
        // Номера, которого нет в списке, мог прочитать со снимка: там его и сверят.
        None if ["right", "right_click", "hover"].contains(&&*verb) => return Ok(None),
        None => return Err(StaleRef(n)),
    };
    if name.is_empty() || name.chars().any(char::is_control) {
        return Err(StaleRef(n));
    }
    let head_len = line.len() - rest.len();
    // Одно `right` перед именем читалось бы словом, а не командой.
    let head = if verb == "right" {
        "right_click "
    } else {
        &line[..head_len]
    };
    Ok(Some(format!(
        "{head}{}{}{}",
        &rest[..start],
        name,
        &rest[word_end..]
    )))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn names(n: u32) -> Option<String> {
        match n {
            3 => Some("Сохранить".to_owned()),
            5 => Some("Имя файла".to_owned()),
            9 => Some("Список".to_owned()),
            _ => None,
        }
    }

    fn sub(line: &str) -> Result<Option<String>, StaleRef> {
        substitute_refs(line, &mut names)
    }

    #[test]
    fn press_and_set_get_real_names() {
        assert_eq!(sub("press #3").unwrap().as_deref(), Some("press Сохранить"));
        assert_eq!(
            sub("PRESS #3 @ notepad").unwrap().as_deref(),
            Some("PRESS Сохранить @ notepad")
        );
        assert_eq!(
            sub("set #5 = привет #3").unwrap().as_deref(),
            Some("set Имя файла = привет #3")
        );
        assert_eq!(
            sub("toggle #3 = on").unwrap().as_deref(),
            Some("toggle Сохранить = on")
        );
        assert_eq!(
            sub("scroll down #9 @ chrome").unwrap().as_deref(),
            Some("scroll down Список @ chrome")
        );
    }

    #[test]
    fn lines_without_a_target_ref_are_left_alone() {
        for l in [
            "press Сохранить",
            "type #3",
            "say нажми #3",
            "press Кнопка #3",
            "set volume 30",
            "set dark on",
            "open notepad",
            "press",
            "done",
            "set Имя = #3",
        ] {
            assert_eq!(sub(l).unwrap(), None, "{l}");
        }
    }

    #[test]
    fn unknown_or_stale_number_is_an_error() {
        assert_eq!(sub("press #4"), Err(StaleRef(4)));
        assert_eq!(sub("set #77 = x"), Err(StaleRef(77)));
        assert_eq!(
            substitute_refs("press #3", &mut |_| Some("a\nopen x".to_owned())),
            Err(StaleRef(3))
        );
    }

    #[test]
    fn malformed_refs_are_not_refs() {
        for l in ["press #", "press #1a", "press ##3", "press #123456"] {
            assert_eq!(sub(l).unwrap(), None, "{l}");
        }
    }
}
