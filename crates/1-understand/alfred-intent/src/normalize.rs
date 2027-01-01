//! Нормализация слов хозяина: регистр, «ё», края, пути и `.exe`.
//!
//! Всё построено на посимвольном сравнении без выделений: свёртка символа один к одному,
//! поэтому байтовые индексы исходной строки остаются верными для срезов.

/// Знаки, которые не несут смысла по краям фразы.
fn is_edge(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            '.' | ',' | '!' | '?' | ';' | ':' | '«' | '»' | '"' | '\'' | '…'
        )
}

/// Свёртка одного символа: нижний регистр и `ё` → `е`.
///
/// Берётся первый символ нижнего регистра: свёртка всегда один к одному, и
/// длина в байтах при посимвольном сравнении не «плывёт».
#[must_use]
pub(crate) fn fold_char(c: char) -> char {
    let lower = c.to_lowercase().next().unwrap_or(c);
    if lower == 'ё' { 'е' } else { lower }
}

/// Строка в нижнем регистре, `ё` → `е`, без пробелов и знаков по краям.
#[must_use]
pub(crate) fn fold(s: &str) -> String {
    trim_edges(s).chars().map(fold_char).collect()
}

/// Срез без пробелов и знаков `.,!?;:«»"'` по краям (без копирования).
#[must_use]
pub(crate) fn trim_edges(s: &str) -> &str {
    s.trim_matches(is_edge)
}

/// Равна ли `s` (после свёртки) уже свёрнутой строке `folded`. Без выделений.
#[must_use]
pub(crate) fn eq_fold(s: &str, folded: &str) -> bool {
    s.chars().map(fold_char).eq(folded.chars())
}

/// Имя программы из слова хозяина: последний сегмент пути без `.exe`.
///
/// `C:\Windows\notepad.exe` → `notepad`. Регистр не меняется.
#[must_use]
pub(crate) fn app_token(s: &str) -> &str {
    let s = trim_edges(s);
    // `\` и `/` — ASCII, поэтому `+ 1` всегда попадает на границу символа.
    let s = s.rfind(['\\', '/']).map_or(s, |i| &s[i + 1..]);
    strip_exe(s)
}

/// Убирает хвост `.exe` в любом регистре.
fn strip_exe(s: &str) -> &str {
    let Some(cut) = s.len().checked_sub(4) else {
        return s;
    };
    match s.get(cut..) {
        Some(tail) if tail.eq_ignore_ascii_case(".exe") => &s[..cut],
        _ => s,
    }
}

/// Делит строку на первое слово и остаток (остаток без начальных пробелов).
#[must_use]
pub(crate) fn split_word(s: &str) -> (&str, &str) {
    match s.find(char::is_whitespace) {
        Some(i) => (&s[..i], s[i..].trim_start()),
        None => (s, ""),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fold_lowers_and_replaces_yo() {
        assert_eq!(fold("  Ёлка, БЛОКНОТ! "), "елка, блокнот");
    }

    #[test]
    fn app_token_strips_path_and_exe() {
        assert_eq!(app_token("C:\\Windows\\notepad.exe"), "notepad");
        assert_eq!(app_token("/usr/bin/NOTEPAD.EXE"), "NOTEPAD");
        assert_eq!(app_token("блокнот"), "блокнот");
        assert_eq!(app_token("ёё"), "ёё");
    }

    #[test]
    fn eq_fold_compares_without_allocation() {
        assert!(eq_fold("ПРОВОДНИК", "проводник"));
        assert!(!eq_fold("проводник", "провод"));
    }

    #[test]
    fn split_word_handles_edges() {
        assert_eq!(split_word("открой   блокнот"), ("открой", "блокнот"));
        assert_eq!(split_word("один"), ("один", ""));
    }
}
