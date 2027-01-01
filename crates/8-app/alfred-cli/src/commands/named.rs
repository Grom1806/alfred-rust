//! Назвал ли хозяин что-то из открытой таблицы: столбец, имя, товар.
//!
//! «Сколько заказов у Сафиной» по словам не отличить от вопроса о чём угодно, а по самой таблице
//! видно: в ней есть «Заказы» и «Сафина». Сверка идёт здесь, на компьютере, мозгу до неё ничего
//! не уходит. Только для Excel: в связном тексте обычные слова есть всегда и ничего не значат.

/// Короче не сверяется: «год» и «еда» находятся где угодно.
const LETTERS: usize = 4;

/// Служебные слова и меры: в документе они есть всегда и ни на что в нём не указывают.
const EMPTY: [&str; 34] = [
    "сколько",
    "когда",
    "какой",
    "какая",
    "какое",
    "какие",
    "какую",
    "если",
    "чтобы",
    "после",
    "перед",
    "через",
    "между",
    "больше",
    "меньше",
    "очень",
    "можно",
    "нужно",
    "надо",
    "будет",
    "есть",
    "этот",
    "этого",
    "этой",
    "сегодня",
    "завтра",
    "вчера",
    "новый",
    "новая",
    "новое",
    "новой",
    "только",
    "всего",
    "также",
];
/// Начала слов: меры.
const UNITS: [&str; 9] = [
    "минут",
    "секунд",
    "часов",
    "часа",
    "день",
    "недел",
    "года",
    "рубл",
    "процент",
];

fn words(text: &str) -> impl Iterator<Item = String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= LETTERS && w.chars().all(char::is_alphabetic))
        .map(|w| w.to_lowercase().replace('ё', "е"))
        .collect::<Vec<_>>()
        .into_iter()
}

/// Одно слово в разных формах: «Сафиной» и «Сафина», «мастеров» и «Мастер». Различаться могут
/// только окончания, а они начинаются с гласной: «заказ» и «закат» это разное.
fn same_word(a: &str, b: &str) -> bool {
    let common = a.chars().zip(b.chars()).take_while(|(a, b)| a == b).count();
    let ending = |w: &str| {
        let mut rest = w.chars().skip(common);
        rest.clone().count() <= 3 && rest.next().is_none_or(|c| "аеиоуыэюяйь".contains(c))
    };
    common >= LETTERS && ending(a) && ending(b)
}

/// То же с названием столбца: оно бывает короче, «цены» и «Цена».
fn same_heading(asked: &str, heading: &str) -> bool {
    let short = |w: &str| w.chars().count() == LETTERS;
    same_word(asked, heading)
        || (short(asked)
            && short(heading)
            && asked.chars().take(3).eq(heading.chars().take(3))
            && [asked, heading]
                .iter()
                .all(|w| w.ends_with(['а', 'ы', 'у', 'е', 'и'])))
}

/// Названия столбцов из карты: «B "Клиент" text».
fn headings(map: &str) -> impl Iterator<Item = &str> {
    map.lines().filter_map(|line| {
        let (column, rest) = line.split_once(" \"")?;
        (!column.is_empty() && column.bytes().all(|b| b.is_ascii_uppercase()))
            .then(|| rest.split_once('"').map(|(name, _)| name))?
    })
}

/// Текст самой таблицы без служебных слов карты: подписи в кавычках и строки «5: Савин | тормоза».
fn cells(map: &str) -> impl Iterator<Item = &str> {
    map.lines().flat_map(|line| {
        let row = line
            .trim_start()
            .split_once(": ")
            .filter(|(at, _)| !at.is_empty() && at.bytes().all(|b| b.is_ascii_digit()));
        let (row, quoted) = row.map_or((None, line), |(_, cells)| (Some(cells), ""));
        row.into_iter().chain(quoted.split('"').skip(1).step_by(2))
    })
}

/// Есть ли в карте листа `map` слово из просьбы `phrase`.
pub(crate) fn names_part(phrase: &str, map: &str) -> bool {
    let asked: Vec<String> = words(phrase)
        .filter(|w| {
            !EMPTY.contains(&w.as_str())
                && !UNITS.iter().any(|u| w.starts_with(u))
                && alfred_intent::numbers_said(w).is_empty()
        })
        .collect();
    let named = |of: fn(&str, &str) -> bool, m: String| asked.iter().any(|a| of(a, &m));
    !asked.is_empty()
        && (cells(map).flat_map(words).any(|m| named(same_word, m))
            || headings(map)
                .flat_map(words)
                .any(|m| named(same_heading, m)))
}

#[cfg(test)]
mod tests {
    use super::names_part;

    #[test]
    fn a_request_is_about_the_sheet_when_it_names_something_in_it() {
        let map = "OPEN SHEET \"Заказы\", used A1:G31.\nB \"Клиент\" text\nD \"Мастер\" text\n\
                   F \"Цена\" number\n\
                   2: 101 | Сафина | тормоза | Егор | 1200 рублей | двадцать минут";
        for about in [
            "сколько заказов у Сафиной",
            "кто из мастеров заработал больше остальных",
            "скидку десять процентов на все тормоза",
            "сделай цены с двумя знаками после запятой",
        ] {
            assert!(names_part(about, map), "{about}");
        }
        for other in [
            "во сколько сегодня закат",
            "сколько рублей в двадцати долларах",
            "через двадцать минут выключи компьютер",
            "какая завтра погода",
            "send a text about the open sheet",
            "",
        ] {
            assert!(!names_part(other, map), "{other}");
        }
    }
}
