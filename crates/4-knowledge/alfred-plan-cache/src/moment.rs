//! Дело, зависящее от минуты: «перейди на последний лист», «выбери размер побольше».
//!
//! Мозг выбрал «Лист5» или «14», глядя на экран. Завтра последним будет другой лист, а готовый
//! способ молча взял бы прежний и сказал «сделал». Такой выбор способом не становится.

/// Место или время, которое каждый раз своё.
const PLACE: [&str; 16] = [
    "послед",
    "предпослед",
    "следующ",
    "предыдущ",
    "перв",
    "верхн",
    "нижн",
    "соседн",
    "текущ",
    "самый",
    "самая",
    "самое",
    "самую",
    "сегодня",
    "вчера",
    "завтра",
];

/// Сравнение с тем, что стоит сейчас.
const COMPARED: [&str; 14] = [
    "больше",
    "побольше",
    "меньше",
    "поменьше",
    "громче",
    "погромче",
    "тише",
    "потише",
    "ярче",
    "поярче",
    "темнее",
    "потемнее",
    "светлее",
    "посветлее",
];

fn plain(s: &str) -> String {
    s.to_lowercase().replace('ё', "е")
}

fn begins(words: &str, stems: &[&str]) -> bool {
    words
        .split(|c: char| !c.is_alphanumeric())
        .any(|w| stems.iter().any(|s| w.starts_with(s)))
}

/// Есть ли в строке число, которого хозяин не называл: названные уже стоят как `{0}`. Сдвиг
/// («+10») от минуты не зависит.
fn own_number(text: &str) -> bool {
    let mut before = ' ';
    for c in text.chars() {
        if c.is_ascii_digit() && !matches!(before, '{' | '+' | '-') && !before.is_alphanumeric() {
            return true;
        }
        before = c;
    }
    false
}

/// Есть ли цифра, которой хозяин не называл, хоть и слитно с буквами («Лист1»).
fn numbered(name: &str) -> bool {
    name.split('{')
        .enumerate()
        .map(|(i, part)| {
            if i == 0 {
                part
            } else {
                part.split_once('}').map_or(part, |p| p.1)
            }
        })
        .any(|part| part.contains(|c: char| c.is_ascii_digit()))
}

/// Выбор с числом, которого хозяин не называл: «увеличь шрифт» и `select 14`, «открой новый
/// лист» и `select Лист5`. Ноль и сто это край («на полную»), а не то, что было на экране.
fn picked_number(verb: &str, name: &str) -> bool {
    match verb {
        "select" => numbered(name),
        "set" => {
            let value = name.rsplit([' ', '=']).next().unwrap_or(name);
            own_number(name) && !matches!(value.trim_end_matches('%'), "0" | "100")
        }
        _ => false,
    }
}

/// Держит ли план выбор, верный только в ту минуту. `phrase` и `lines` уже с местами значений.
///
/// `taught`: способ с урока. Там лист начинается пустым, поэтому «последняя вкладка» на обоих
/// заданиях одна и та же, и проверка итога этого не ловит. Своё на таком листе программа зовёт с
/// номером («new 2», «Лист1»), а кнопка без номера («Полужирный» для первой строки) постоянна.
pub(crate) fn momentary<S: AsRef<str>>(phrase: &str, lines: &[S], taught: bool) -> bool {
    let phrase = plain(phrase);
    let place = begins(&phrase, &PLACE);
    let moving = place || begins(&phrase, &COMPARED);
    lines.iter().any(|line| {
        let line = plain(line.as_ref());
        let Some((verb, rest)) = line.trim().split_once(char::is_whitespace) else {
            return false;
        };
        let name = rest.split(" @ ").next().unwrap_or(rest).trim();
        // Хозяин назвал это сам, или кнопка сама так зовётся («Следующий слайд»).
        let said = phrase.contains(name) || begins(name, &PLACE) || begins(name, &COMPARED);
        if !phrase.contains(name) && picked_number(verb, name) {
            return true;
        }
        moving
            && match verb {
                "select" => !said && (!taught || numbered(name)),
                "press" | "toggle" | "expand" | "menu" => {
                    !said && (place && (!taught || numbered(name)) || own_number(name))
                }
                "set" => own_number(name),
                _ => false,
            }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_choice_made_by_the_screen_is_not_a_way() {
        for (phrase, line, bound) in [
            ("перейди на последний лист", "select Лист5", true),
            ("открой сегодняшний день", "press 23", true),
            ("сделай шрифт побольше", "select 14", true),
            ("сделай звук погромче", "set volume 60", true),
            // Кнопка каждый раз одна и та же.
            (
                "сделай шрифт побольше",
                "press Увеличить размер шрифта",
                false,
            ),
            (
                "покажи следующий слайд",
                "press Следующий слайд @ powerpoint",
                false,
            ),
            ("сделай потише на {0}", "set volume {0}", false),
            ("перейди на последний слайд", "key end", false),
            ("выбери красный", "select Red", false),
            // Слов о сравнении нет, а число выбрано по экрану.
            ("увеличь шрифт", "select 14", true),
            ("прибавь громкость", "set volume 60", true),
            ("открой новый лист", "select Лист5", true),
            ("звук на полную", "set volume 100", false),
            ("поставь шрифт {0}", "select {0}", false),
            ("выбери лист5", "select Лист5", false),
        ] {
            assert_eq!(momentary(phrase, &[line], false), bound, "{phrase}: {line}");
        }
        for (phrase, line, bound) in [
            ("перейди на последнюю вкладку", "press new 2", true),
            ("перейди на последний лист", "select Лист1", true),
            ("сделай шрифт побольше", "set Размер = 14", true),
            ("сделай первую строку жирной", "press Полужирный", false),
            // Номер назвал сам хозяин.
            (
                "сделай первую строку заголовком {0}",
                "press Заголовок {0}",
                false,
            ),
            (
                "сделай первый столбец процентным",
                "select Процентный",
                false,
            ),
            (
                "запиши {0} верхним регистром",
                "menu Edit > UPPERCASE",
                false,
            ),
        ] {
            assert_eq!(
                momentary(phrase, &[line], true),
                bound,
                "урок, {phrase}: {line}"
            );
        }
    }
}
