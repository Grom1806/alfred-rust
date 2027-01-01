//! Имя вкладки без приписок браузера.
//!
//! Полоса называет вкладку для чтения вслух: «Вкладка "Мост" использует 120 МБ памяти», «"Мост" –
//! элемент группы "Работа"». По такому имени «закрой всё про работу» закрыло бы всю группу, а две
//! одинаковые страницы казались бы разными.

/// Приписки по строке: `{}` страница, `*` любые слова.
const NOTES: &str = include_str!("tab_notes.txt");

/// Название страницы из имени вкладки. Приписок бывает несколько, одна в другой.
pub(crate) fn page_name(tab: &str) -> &str {
    let mut name = tab.trim();
    // Перед тире у него то обычный пробел, то неразрывный.
    while let Some(page) = NOTES.lines().find_map(|note| {
        within(name, note).or_else(|| within(name, &note.replace(" –", "\u{a0}–")))
    }) {
        name = page;
    }
    name
}

/// Что стоит в `name` на месте страницы, если оно сложено по образцу `note`.
fn within<'n>(name: &'n str, note: &str) -> Option<&'n str> {
    let (before, after) = note.split_once("{}")?;
    let rest = name.strip_prefix(before)?;
    let page = match after.split_once('*') {
        None => rest.strip_suffix(after)?,
        Some((middle, end)) => rest.strip_suffix(end)?.rsplit_once(middle)?.0,
    };
    (!page.trim().is_empty()).then_some(page)
}

#[cfg(test)]
mod tests {
    use super::page_name;

    #[test]
    fn the_notes_of_the_browser_are_not_the_page() {
        for tab in [
            "Дроби - Урок 5",
            "Дроби - Урок 5 - Memory usage - 120 MB",
            "Вкладка \"Дроби - Урок 5\" использует 120 МБ памяти",
            "Вкладка \"\"Дроби - Урок 5\" – элемент группы \"Работа\"\" использует 1,2 ГБ памяти",
            "Дроби - Урок 5: воспроизводится аудио",
            "Дроби - Урок 5\u{a0}– Teil der Gruppe Arbeit\u{a0}– Arbeitsspeichernutzung – 88 MB",
        ] {
            assert_eq!(page_name(tab), "Дроби - Урок 5", "{tab}");
        }
        for page in ["Вкладка \"Файл\"", "Память - обзор", "\"Мост\" – роман", ""]
        {
            assert_eq!(page_name(page), page);
        }
    }
}
