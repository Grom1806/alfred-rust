//! Починка типичных ошибок малых моделей перед `alfred_plan::parse_line`.
//!
//! Малая модель пишет «1. open chrome», оборачивает в кавычки или блок-ограждение из трёх обратных кавычек, ставит точку в конце
//! или отвечает по-русски («открой chrome»). Здесь это приводится к строке протокола. Починка
//! только косметическая: смысл не угадывается, неизвестная строка остаётся как есть и даст
//! `Unknown` в разборе.

/// Русские и английские синонимы первого слова → слово протокола.
const VERBS: &[(&str, &str)] = &[
    ("открой", "open"),
    ("открыть", "open"),
    ("запусти", "open"),
    ("запустить", "open"),
    ("launch", "open"),
    ("start", "open"),
    ("закрой", "close"),
    ("закрыть", "close"),
    ("quit", "close"),
    ("сверни", "minimize"),
    ("свернуть", "minimize"),
    ("разверни", "maximize"),
    ("развернуть", "maximize"),
    ("переключись", "focus"),
    ("покажи", "focus"),
    ("нажми", "press"),
    ("нажать", "press"),
    ("click", "press"),
    ("напиши", "type"),
    ("набери", "type"),
    ("введи", "type"),
    ("скажи", "say"),
    ("отмени", "undo"),
    ("верни", "undo"),
    ("готово", "done"),
    ("всё", "done"),
];

/// Пары обрамляющих символов, которые модель любит вешать вокруг строки.
const WRAPS: &[(char, char)] = &[
    ('`', '`'),
    ('"', '"'),
    ('\'', '\''),
    ('«', '»'),
    ('“', '”'),
    ('*', '*'),
    ('_', '_'),
];

/// Чинит одну строку. `None`: строку надо выбросить (граница блока-ограждения, пустая).
#[must_use]
pub fn repair_line(line: &str) -> Option<String> {
    let mut s = line.trim();
    if s.is_empty() || s.starts_with("```") {
        return None;
    }
    // Приставки списков и цитат, по кругу: «> - 1. open x».
    loop {
        let before = s;
        s = strip_list_prefix(s).trim_start();
        if s.len() == before.len() {
            break;
        }
    }
    s = unwrap_pairs(s).trim();
    if s.is_empty() {
        return None;
    }
    let (word, rest) = s
        .split_once(char::is_whitespace)
        .map_or((s, ""), |(w, r)| (w, r.trim_start()));
    let word_clean = word.trim_end_matches([':', ',']);
    let lower = word_clean.to_lowercase();
    let mapped = VERBS.iter().find(|(k, _)| *k == lower).map(|(_, v)| *v);
    let word_out = mapped.unwrap_or(word_clean);
    // Хвостовая пунктуация срезается везде, кроме `say` и `type`: там это текст хозяина.
    let keeps_text = matches!(word_out.to_ascii_lowercase().as_str(), "say" | "type");
    let rest = if keeps_text {
        unwrap_pairs(rest.trim())
    } else {
        unwrap_pairs(
            rest.trim()
                .trim_end_matches(['.', ';', '!', ','])
                .trim_end(),
        )
    };
    let rest = if keeps_text {
        rest
    } else {
        rest.trim_end_matches(['.', ';']).trim()
    };
    Some(if rest.is_empty() {
        word_out.to_owned()
    } else {
        format!("{word_out} {rest}")
    })
}

/// Чинит многострочный текст: пустые и ограждающие строки уходят.
#[must_use]
pub fn repair_text(text: &str) -> Vec<String> {
    text.lines().filter_map(repair_line).collect()
}

fn strip_list_prefix(s: &str) -> &str {
    if let Some(r) = s.strip_prefix(['>', '•', '–', '—']) {
        return r;
    }
    if let Some(r) = s.strip_prefix(['-', '*']) {
        // «- open», но не «*bold*»: после маркера нужен пробел.
        if r.starts_with(char::is_whitespace) {
            return r;
        }
    }
    let digits = s.chars().take_while(char::is_ascii_digit).count();
    if digits > 0 && digits <= 3 {
        let r = &s[digits..];
        if let Some(r) = r.strip_prefix(['.', ')'])
            && r.starts_with(char::is_whitespace)
        {
            return r;
        }
    }
    s
}

fn unwrap_pairs(mut s: &str) -> &str {
    loop {
        let t = s.trim();
        let Some(&(a, b)) = WRAPS
            .iter()
            .find(|(a, b)| t.chars().count() >= 2 && t.starts_with(*a) && t.ends_with(*b))
        else {
            return t;
        };
        s = &t[a.len_utf8()..t.len() - b.len_utf8()];
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alfred_intent::AppCatalog;
    use alfred_plan::{PlanLine, parse_line};

    fn fixed(s: &str) -> String {
        repair_line(s).unwrap_or_default()
    }

    #[test]
    fn numbering_bullets_quotes_fences() {
        assert_eq!(fixed("1. open chrome"), "open chrome");
        assert_eq!(fixed("12) open chrome"), "open chrome");
        assert_eq!(fixed("- open chrome"), "open chrome");
        assert_eq!(fixed("> * 2. open chrome"), "open chrome");
        assert_eq!(fixed("`open chrome`"), "open chrome");
        assert_eq!(fixed("\"open chrome\""), "open chrome");
        assert_eq!(fixed("**open chrome**"), "open chrome");
        assert_eq!(fixed("«open chrome»"), "open chrome");
        assert_eq!(repair_line("```"), None);
        assert_eq!(repair_line("```text"), None);
        assert_eq!(repair_line("   "), None);
    }

    #[test]
    fn trailing_punctuation_but_not_in_texts() {
        assert_eq!(fixed("open chrome."), "open chrome");
        assert_eq!(fixed("open chrome;"), "open chrome");
        assert_eq!(fixed("say Opened it."), "say Opened it.");
        assert_eq!(fixed("type Hello, world."), "type Hello, world.");
    }

    #[test]
    fn russian_verbs() {
        assert_eq!(fixed("открой chrome"), "open chrome");
        assert_eq!(fixed("Закрой блокнот."), "close блокнот");
        assert_eq!(fixed("сверни telegram"), "minimize telegram");
        assert_eq!(
            fixed("нажми Сохранить @ notepad"),
            "press Сохранить @ notepad"
        );
        assert_eq!(fixed("скажи Готово."), "say Готово.");
        assert_eq!(fixed("готово"), "done");
        assert_eq!(fixed("open: notepad"), "open notepad");
    }

    #[test]
    fn plain_protocol_lines_are_untouched() {
        for l in [
            "open notepad",
            "menu File > Save as @ notepad",
            "set volume 30",
            "undo",
            "done",
        ] {
            assert_eq!(fixed(l), l);
        }
    }

    #[test]
    fn repaired_lines_parse_like_clean_ones() {
        let cat = AppCatalog::builtin();
        let clean = parse_line("open notepad", &cat);
        assert_ne!(clean, PlanLine::Unknown);
        for messy in [
            "1. open notepad.",
            "`open notepad`",
            "- \"open notepad\"",
            "Open notepad;",
        ] {
            assert_eq!(parse_line(&fixed(messy), &cat), clean, "{messy}");
        }
        assert_eq!(parse_line(&fixed("готово"), &cat), PlanLine::Done);
        assert_eq!(repair_text("```\n1. open notepad\n2. done\n```").len(), 2);
    }
}
