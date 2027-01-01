//! Можно ли произнести название вкладки вслух. Проверка строже, чем [`private_title`] для чтения
//! страницы: названное слышат все в комнате, а лишняя скрытая вкладка только посчитана.

use std::collections::HashSet;
use std::sync::LazyLock;

use super::private_hosts::{HOSTS, PATHS};
use super::rules::{private_title, title_tokens};

/// Слова целиком (и пары слов), начала слов из `private_tabs.txt`.
static WORDS: LazyLock<(HashSet<&str>, Vec<&str>)> = LazyLock::new(|| {
    let lines = include_str!("private_tabs.txt")
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'));
    let (starts, whole): (Vec<&str>, Vec<&str>) = lines.partition(|l| l.ends_with('*'));
    let starts = starts.iter().map(|s| s.trim_end_matches('*')).collect();
    (whole.into_iter().collect(), starts)
});

/// Имена личных сайтов словом: `instagram.com` в названии стоит как «Instagram». Короткие имена
/// (`x`, `ok`, `ing`) бывают обычными словами, а с цифрой внутри (`n26`) нет.
static SITES: LazyLock<HashSet<&str>> = LazyLock::new(|| {
    HOSTS
        .keys()
        .filter_map(|h| match h.split_once('.') {
            None => Some(*h),
            Some((name, zone)) => {
                let telling = name.len() >= 4 || name.bytes().any(|b| b.is_ascii_digit());
                (!zone.contains('.') && telling).then_some(name)
            }
        })
        .collect()
});

/// Личное ли название вкладки: почта, переписка, деньги, здоровье, учётная запись. Имя человека
/// из переписки по одному названию узнать нельзя.
#[must_use]
pub fn private_tab(name: &str) -> bool {
    let low = name.to_lowercase().replace('ё', "е");
    let (whole, starts) = &*WORDS;
    let word = |w: &String| {
        let w = w.as_str();
        whole.contains(w)
            || starts.iter().any(|s| w.starts_with(s))
            || SITES.contains(w)
            || PATHS.contains_key(w)
    };
    let words = title_tokens(&low);
    // «Код подтверждения 482913».
    let code = words.iter().any(|w| w == "код" || w.ends_with("code"))
        && words
            .iter()
            .any(|w| w.len() >= 4 && w.bytes().all(|b| b.is_ascii_digit()));
    low.contains('@')
        || code
        || private_title(name)
        // «Чат» и `mail` бывают в любом отрезке: каждый проверяется как имя сайта.
        || low
            .split([' ', '\u{a0}'])
            .collect::<Vec<_>>()
            .split(|w| matches!(*w, "-" | "–" | "—" | "|" | "•" | "·" | "/" | "::"))
            .any(|part| private_title(&part.join(" ")))
        || words.iter().any(word)
        || words
            .windows(2)
            // `traderepublic.com` в названии стоит как «Trade Republic».
            .any(|p| {
                whole.contains(format!("{} {}", p[0], p[1]).as_str())
                    || SITES.contains(format!("{}{}", p[0], p[1]).as_str())
            })
}

#[cfg(test)]
mod tests {
    use super::private_tab;

    #[test]
    fn personal_tabs_are_not_named_and_lessons_are() {
        for t in [
            "Запись к врачу - Госуслуги",
            "Результаты анализов - Лаборатория",
            "ivan@example.com - Личный кабинет",
            "Мои заказы - Магазин",
            "Meine Rechnungen - Telefon",
            "Direct • Instagram",
            "Chat | Microsoft Teams",
            "Мессенджер",
            "Кредит одобрен: ваша заявка",
            "Mail: 3 new - Portal",
            "Счёт на оплату",
            "Анализ крови - Расшифровка",
            "Lohnabrechnung November.pdf",
            "Код подтверждения 482913",
            "N26: Startseite",
            "Trade Republic",
            "GMX: E-Mail, FreeMail",
            "WEB.DE - Freemail",
            "Terminvereinbarung Hautarzt Dr. Weber",
            "Симптомы диабета",
        ] {
            assert!(private_tab(t), "{t}");
        }
        for t in [
            "Дроби - Урок 5",
            "Анализ стихотворения «Парус» - Литература",
            "Bruchrechnen - Aufgabe 3",
            "Photosynthesis | Biology course",
            "Полисахариды - Химия",
            "Генетический код - Биология",
            "The republic of Rome - Trade routes",
            "Web design - Lesson 2",
        ] {
            assert!(!private_tab(t), "{t}");
        }
    }
}
