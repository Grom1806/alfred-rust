//! Инкрементальная нарезка текста на предложения для речи.

use crate::aloud::opens_date;

/// Минимум символов до раннего (по запятой/тире/двоеточию) первого куска.
pub const FIRST_MIN: usize = 40;
/// Жёсткий предел длины куска в символах.
pub const MAX_CHUNK: usize = 220;

/// Сокращения, после точки которых предложение не кончается (строчными буквами).
const ABBREVIATIONS: [&str; 7] = ["т.е.", "т.д.", "т.п.", "др.", "г.", "ул.", "e.g."];

/// Готовый кусок речи.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chunk {
    /// Его слова.
    pub text: Box<str>,
    /// С него в тексте начата новая строка. Первый кусок хода не в счёт.
    pub new_line: bool,
}

/// Режет поток дельт на куски по предложениям. Буфер переиспользуется.
#[derive(Debug, Default)]
pub struct SentenceChunker {
    buf: String,
    first_emitted: bool,
    /// После последнего куска строка кончилась.
    line_ended: bool,
}

/// Где кончается кусок: `end` — конец текста куска, `consume` — сколько байт съесть.
struct Cut {
    end: usize,
    consume: usize,
}

impl SentenceChunker {
    /// Пустой нарезчик.
    pub fn new() -> Self {
        Self::default()
    }

    /// Добавить дельту; готовые куски дописываются в `out`.
    pub fn push(&mut self, delta: &str, out: &mut Vec<Chunk>) {
        self.buf.push_str(delta);
        self.drain(out, false);
    }

    /// Конец хода: отдать всё, что осталось, и подготовиться к новому ходу.
    pub fn finish(&mut self, out: &mut Vec<Chunk>) {
        self.drain(out, true);
        self.reset();
    }

    /// Забыть накопленное (отмена хода).
    pub fn reset(&mut self) {
        self.buf.clear();
        self.first_emitted = false;
        self.line_ended = false;
    }

    /// Сколько байт текста ещё ждёт конца куска.
    pub const fn held(&self) -> usize {
        self.buf.len()
    }

    fn drain(&mut self, out: &mut Vec<Chunk>, last: bool) {
        while let Some(cut) = self.find_cut(last) {
            let text = self.buf[..cut.end].trim();
            if !text.is_empty() {
                out.push(Chunk {
                    text: text.into(),
                    new_line: self.first_emitted && self.line_ended,
                });
                self.first_emitted = true;
                self.line_ended = false;
            }
            self.line_ended |= self.buf[cut.end..cut.consume].contains('\n');
            self.buf.drain(..cut.consume);
        }
    }

    /// Первая граница в буфере. При `last` остаток тоже считается куском.
    fn find_cut(&self, last: bool) -> Option<Cut> {
        let buf = &self.buf;
        let mut count = 0usize;
        let mut it = buf.char_indices().peekable();
        while let Some((i, c)) = it.next() {
            count += 1;
            let after = i + c.len_utf8();
            let cut = Cut {
                end: after,
                consume: after,
            };
            if c == '\n' {
                return Some(Cut {
                    end: i,
                    consume: after,
                });
            }
            let sentence_end = matches!(c, '.' | '!' | '?' | '…');
            let early = !self.first_emitted
                && count >= FIRST_MIN
                && matches!(c, ',' | ':' | ';' | '—' | '–' | '-');
            if !(sentence_end || early) {
                continue;
            }
            let Some(&(_, next)) = it.peek() else {
                // Нужен следующий символ, чтобы отличить «3.5» от конца предложения.
                if last && sentence_end {
                    return Some(cut);
                }
                break;
            };
            if !next.is_whitespace() {
                continue;
            }
            if c == '.' {
                if is_abbreviation(&buf[..after]) || is_number(&buf[..i]) {
                    continue;
                }
                match goes_on(&buf[..i], &buf[after..]) {
                    Some(true) => continue,
                    None if !last => break,
                    _ => {}
                }
            }
            let cut = if early && !sentence_end && matches!(c, '—' | '–' | '-') {
                Cut {
                    end: i,
                    consume: after,
                }
            } else {
                cut
            };
            return Some(self.cap(cut, count));
        }
        let total = buf.chars().count();
        if total > MAX_CHUNK {
            return Some(self.cap_split());
        }
        if last && !buf.trim().is_empty() {
            return Some(Cut {
                end: buf.len(),
                consume: buf.len(),
            });
        }
        None
    }

    /// Если найденный кусок длиннее предела, режем по пределу.
    fn cap(&self, cut: Cut, count: usize) -> Cut {
        if count > MAX_CHUNK {
            self.cap_split()
        } else {
            cut
        }
    }

    /// Резать по последнему пробелу в пределах `MAX_CHUNK` символов.
    fn cap_split(&self) -> Cut {
        let limit = self
            .buf
            .char_indices()
            .nth(MAX_CHUNK)
            .map_or(self.buf.len(), |(i, _)| i);
        match self.buf[..limit].rfind(' ') {
            Some(sp) if sp > 0 => Cut {
                end: sp,
                consume: sp + 1,
            },
            _ => Cut {
                end: limit,
                consume: limit,
            },
        }
    }
}

/// Продолжается ли предложение после точки: «100 руб. за штуку», «am 24. Dezember». `None`: слово за
/// ней ещё не пришло.
fn goes_on(before: &str, after: &str) -> Option<bool> {
    let next = after.trim_start();
    if next.starts_with(char::is_lowercase) {
        return Some(true);
    }
    opens_date(before, next)
}

/// Перед точкой одно число: это номер шага, и без своих слов он не звучит.
fn is_number(text: &str) -> bool {
    let text = text.trim_start();
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

/// Оканчивается ли `text` известным сокращением (на границе слова).
fn is_abbreviation(text: &str) -> bool {
    ABBREVIATIONS.iter().any(|abbr| {
        let n = abbr.chars().count();
        let Some((start, _)) = text.char_indices().rev().nth(n - 1) else {
            return false;
        };
        let word_start = text[..start]
            .chars()
            .next_back()
            .is_none_or(|p| !p.is_alphanumeric());
        word_start
            && text[start..]
                .chars()
                .flat_map(char::to_lowercase)
                .eq(abbr.chars())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(deltas: &[&str]) -> Vec<String> {
        let mut c = SentenceChunker::new();
        let mut out = Vec::new();
        for d in deltas {
            c.push(d, &mut out);
        }
        c.finish(&mut out);
        out.iter().map(|chunk| chunk.text.to_string()).collect()
    }

    fn by_chars(s: &str) -> Vec<String> {
        let parts: Vec<String> = s.chars().map(String::from).collect();
        run(&parts.iter().map(String::as_str).collect::<Vec<_>>())
    }

    #[test]
    fn russian_split_across_tiny_deltas() {
        let got = by_chars("Привет, хозяин. Открываю Блокнот! Готово?");
        assert_eq!(got, ["Привет, хозяин.", "Открываю Блокнот!", "Готово?"]);
    }

    #[test]
    fn number_not_split() {
        assert_eq!(by_chars("Версия 3.5 вышла."), ["Версия 3.5 вышла."]);
    }

    #[test]
    fn abbreviation_not_split() {
        assert_eq!(
            by_chars("Нужно, т.е. так, сделать."),
            ["Нужно, т.е. так, сделать."]
        );
        assert_eq!(by_chars("Это т.е. так"), ["Это т.е. так"]);
    }

    /// Точка внутри предложения его не рвёт: иначе голос не узнал бы ни дня, ни цены.
    #[test]
    fn a_dot_inside_a_sentence_is_not_its_end() {
        let german = "Ihr Termin ist am 24. Dezember um 9 Uhr. Der 2. Termin folgt.";
        assert_eq!(
            by_chars(german),
            [
                "Ihr Termin ist am 24. Dezember um 9 Uhr.",
                "Der 2. Termin folgt."
            ]
        );
        assert_eq!(run(&["По 100 руб. за штуку. Беру 5. Хватит."]).len(), 3);
        assert_eq!(
            by_chars("Es sind 5. Dann nicht am 7."),
            ["Es sind 5.", "Dann nicht am 7."]
        );
    }

    #[test]
    fn path_not_split() {
        assert_eq!(
            by_chars("Файл C:\\a.b\\c.txt готов."),
            ["Файл C:\\a.b\\c.txt готов."]
        );
    }

    #[test]
    fn a_new_line_ends_the_chunk_and_a_step_keeps_its_number() {
        let mut c = SentenceChunker::new();
        let mut out = Vec::new();
        c.push("\nВот что. Два шага:\n1. Открой", &mut out);
        c.push(" папку.\n\n2. Удали", &mut out);
        c.finish(&mut out);
        let got: Vec<_> = out.iter().map(|c| (&*c.text, c.new_line)).collect();
        assert_eq!(
            got,
            [
                ("Вот что.", false),
                ("Два шага:", false),
                ("1. Открой папку.", true),
                ("2. Удали", true)
            ]
        );
    }

    #[test]
    fn early_first_chunk_at_comma() {
        let text = "Сейчас я открою для вас Блокнот и проверю, что всё в порядке и работает.";
        let mut c = SentenceChunker::new();
        let mut out = Vec::new();
        c.push(&text[..text.find("порядке").unwrap_or(0)], &mut out);
        assert_eq!(out.len(), 1);
        assert!(out[0].text.ends_with("проверю,"));
    }

    #[test]
    fn short_comma_does_not_split() {
        assert_eq!(by_chars("Да, конечно, сейчас."), ["Да, конечно, сейчас."]);
    }

    #[test]
    fn cap_splits_at_last_space() {
        let word = "слово ";
        let text = word.repeat(60);
        let got = run(&[&text]);
        assert!(got.len() >= 2);
        assert!(got.iter().all(|s| s.chars().count() <= MAX_CHUNK));
        assert!(got.iter().all(|s| s.ends_with("слово")));
    }

    #[test]
    fn finish_flushes_tail() {
        assert_eq!(run(&["Без точки в конце"]), ["Без точки в конце"]);
    }

    #[test]
    fn dot_at_end_waits_for_next_char() {
        let mut c = SentenceChunker::new();
        let mut out = Vec::new();
        c.push("Цена 3.", &mut out);
        assert_eq!(out.len(), 0);
        c.push("5 рублей. ", &mut out);
        assert_eq!(&*out[0].text, "Цена 3.5 рублей.");
    }
}
