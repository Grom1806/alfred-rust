//! Деление длинного ответа: у Телеграма предел 4096 символов на сообщение.

/// Безопасный размер куска в символах (с запасом до предела).
pub const CHUNK: usize = 4000;

/// Делит `text` на куски не длиннее `max` символов, предпочитая границу строки.
/// Пустой и пробельный текст даёт пустой список.
#[must_use]
pub fn chunks(text: &str, max: usize) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = text.trim();
    while !rest.is_empty() {
        if rest.chars().count() <= max {
            out.push(rest);
            break;
        }
        // Байтовая граница `max`-го символа.
        let hard = rest.char_indices().nth(max).map_or(rest.len(), |(i, _)| i);
        // Перевод строки сразу после куска тоже годится как граница.
        let window = rest[hard..]
            .chars()
            .next()
            .map_or(hard, |c| hard + c.len_utf8());
        let cut = rest[..window]
            .rfind('\n')
            .filter(|&i| i > 0)
            .unwrap_or(hard);
        out.push(rest[..cut].trim_end());
        rest = rest[cut..].trim_start();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuts_on_lines_and_chars_and_loses_nothing() {
        assert!(chunks("  \n ", 10).is_empty());
        assert_eq!(chunks("коротко", 10), ["коротко"]);
        assert_eq!(chunks("aaaa\nbbbb\ncccc", 9), ["aaaa\nbbbb", "cccc"]);
        // Длинное слово без переводов строк режется по символам, не посреди буквы.
        let long = "я".repeat(25);
        let parts = chunks(&long, 10);
        assert_eq!(
            parts.iter().map(|p| p.chars().count()).collect::<Vec<_>>(),
            [10, 10, 5]
        );
    }
}
