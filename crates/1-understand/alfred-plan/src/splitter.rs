//! Инкрементальное разбиение потока кусков текста на строки.

use std::borrow::Cow;

use crate::several;

/// Наибольшая длина строки в символах. Длиннее: вместо строки в план встаёт [`OVERLONG`].
pub const MAX_LINE_CHARS: usize = 8192;

/// Этим знаком (ASCII CAN, «отменить предыдущее») источник говорит, что ответ оборвался: строка
/// перед ним недописана, и исполнять её нельзя: «`delete_file` отчёт» могло быть началом
/// «`delete_file` отчёт старый».
pub const CUT: &str = "\u{18}";

/// Что встаёт на место слишком длинной строки: шаг пропал, и план должен об этом знать.
const OVERLONG: &str = "overlong line, write it in several shorter ones";

/// Режет поток кусков на строки по `\n`. Хвост без перевода строки копится
/// в переиспользуемом буфере; целая строка внутри одного куска буфер не трогает. Строка, в которой
/// несколько нажатий, выходит несколькими строками.
#[derive(Debug, Default)]
pub struct LineSplitter {
    buf: String,
    /// Символов в `buf`.
    chars: usize,
    /// Текущая строка слишком длинная: пропускаем до ближайшего `\n`.
    skipping: bool,
    /// Чем был занят набор до этой строки.
    typed: Typed,
    dropped: u32,
}

/// Что печатала прошлая строка: от этого зависит, чьим будет пункт списка («- хлеб») под ней.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Typed {
    /// Ничего: пункты здесь только слова вокруг плана.
    #[default]
    No,
    /// Обычный текст. Продолжает ли его пункт или мозг пишет о сделанном, не видно.
    Text,
    /// Список: пункты его продолжают. Перед пунктом ставятся эти знаки: `\n` или ничего, если новую
    /// строку мозг уже начал сам.
    List(&'static str),
}

impl Typed {
    /// Что стало с набором после шага `line`.
    fn after(self, line: &str) -> Self {
        let (word, text) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        match word.to_ascii_lowercase().as_str() {
            "type" => {
                let begun = text.trim_end_matches("\\n");
                let end = begun.rsplit("\\n").next().unwrap_or_default();
                let item = |l: &str| several::item(l.trim()).is_some();
                let goes_on = end.trim_end().ends_with(':')
                    || item(end)
                    || item(begun.trim_start_matches("\\n"));
                if goes_on && begun.len() < text.len() {
                    Self::List("")
                } else if goes_on {
                    Self::List("\\n")
                } else {
                    Self::Text
                }
            }
            "key" | "wait" | "untyped" if self != Self::No => Self::Text,
            _ => Self::No,
        }
    }
}

impl LineSplitter {
    /// Пустой разделитель.
    pub fn new() -> Self {
        Self::default()
    }

    /// Сколько строк выброшено за длину.
    pub const fn dropped(&self) -> u32 {
        self.dropped
    }

    /// Добавить кусок: законченные строки (обрезанные, непустые) дописываются в `out`.
    pub fn push(&mut self, chunk: &str, out: &mut Vec<Box<str>>) {
        let mut pieces = chunk.split('\n');
        // `split` всегда даёт хотя бы один элемент; последний — хвост без перевода строки.
        let Some(mut piece) = pieces.next() else {
            return;
        };
        for next in pieces {
            self.end_line(piece, out);
            piece = next;
        }
        self.append(piece);
    }

    /// Конец потока: хвост без перевода строки тоже считается строкой, если его не отменил [`CUT`].
    pub fn finish(&mut self, out: &mut Vec<Box<str>>) {
        self.end_line("", out);
    }

    /// Строка закончилась на `\n`: `piece` — её последний кусок.
    fn end_line(&mut self, piece: &str, out: &mut Vec<Box<str>>) {
        if self.skipping {
            self.reset();
            out.push(OVERLONG.into());
            return;
        }
        if self.buf.is_empty() && piece.chars().count() <= MAX_LINE_CHARS {
            self.emit(piece, out);
            return;
        }
        self.append(piece);
        if self.skipping {
            out.push(OVERLONG.into());
        } else {
            let line = std::mem::take(&mut self.buf);
            self.emit(&line, out);
            self.buf = line;
        }
        self.reset();
    }

    /// Обрезать строку (в том числе `\r`) и отдать по шагам, если не пуста и не отменена. Пункт
    /// списка под `type` печатается, только если список начат: «- Напечатал приветствие» после
    /// «type Привет» это слова мозга. Такой пункт выходит строкой `untyped`, и мозг о нём узнаёт.
    fn emit(&mut self, line: &str, out: &mut Vec<Box<str>>) {
        let line = line.trim();
        if line.ends_with(CUT) {
            return;
        }
        if line.is_empty() {
            // Пустая строка кончает список: дальше мозг говорит уже о другом.
            if self.typed != Typed::No {
                self.typed = Typed::Text;
            }
            return;
        }
        let step = match several::item(line) {
            None => Cow::Borrowed(line),
            Some(inside) => match (several::command(inside), self.typed) {
                (Some(command), _) => command.into(),
                (None, Typed::List(start)) => format!("type {start}{line}").into(),
                (None, Typed::Text) => format!("untyped {line}").into(),
                (None, Typed::No) => Cow::Borrowed(line),
            },
        };
        self.typed = self.typed.after(&step);
        out.extend(several::steps(&step));
    }

    /// Дописать кусок к хвосту; при переполнении строка выбрасывается.
    fn append(&mut self, piece: &str) {
        if self.skipping {
            return;
        }
        let n = piece.chars().count();
        if self.chars + n > MAX_LINE_CHARS {
            self.skipping = true;
            self.dropped += 1;
            self.buf.clear();
            self.chars = 0;
            return;
        }
        self.buf.push_str(piece);
        self.chars += n;
    }

    fn reset(&mut self) {
        self.buf.clear();
        self.chars = 0;
        self.skipping = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(chunks: &[&str]) -> (Vec<String>, u32) {
        let mut s = LineSplitter::new();
        let mut out = Vec::new();
        for c in chunks {
            s.push(c, &mut out);
        }
        s.finish(&mut out);
        (out.iter().map(ToString::to_string).collect(), s.dropped())
    }

    #[test]
    fn line_split_across_three_chunks() {
        let mut s = LineSplitter::new();
        let mut out = Vec::new();
        s.push("op", &mut out);
        s.push("en note", &mut out);
        assert_eq!(out, []);
        s.push("pad\nsay hi\n", &mut out);
        assert_eq!(out, vec!["open notepad".into(), "say hi".into()]);
    }

    /// Печатается только начатый список; слова мозга о сделанном в документ не идут, а команда с
    /// маркером исполняется.
    #[test]
    fn only_a_started_list_goes_on_under_typed_text() {
        for (plan, want) in [
            (
                "type Дела:\n- хлеб\n2. сыр\nkey down 2",
                &[
                    "type Дела:",
                    "type \\n- хлеб",
                    "type \\n2. сыр",
                    "key down",
                    "key down",
                ][..],
            ),
            ("type 1. хлеб\n2. сыр", &["type 1. хлеб", "type \\n2. сыр"]),
            ("type Дела:\\n\n- хлеб", &["type Дела:\\n", "type - хлеб"]),
            (
                "type Привет\n- Напечатал приветствие\n- Сохранил файл\n- нажми Сохранить",
                &[
                    "type Привет",
                    "untyped - Напечатал приветствие",
                    "untyped - Сохранил файл",
                    "untyped - нажми Сохранить",
                ],
            ),
            (
                "type Дела:\n- хлеб\n\n- Напечатал список",
                &["type Дела:", "type \\n- хлеб", "untyped - Напечатал список"],
            ),
            (
                "type Дела:\n- copy\n- launch notepad\n- открыл Блокнот",
                &["type Дела:", "cmd copy", "open notepad", "- открыл Блокнот"],
            ),
        ] {
            assert_eq!(run(&[plan]).0, want, "{plan}");
        }
    }

    #[test]
    fn crlf_and_empty_lines() {
        let (lines, dropped) = run(&["open a\r\n\r\n  \nsay b\r\n"]);
        assert_eq!(lines, ["open a", "say b"]);
        assert_eq!(dropped, 0);
    }

    #[test]
    fn finish_flushes_tail_unless_it_was_cut() {
        let (lines, _) = run(&["open a\ndone"]);
        assert_eq!(lines, ["open a", "done"]);
        let (lines, _) = run(&["open a\ndelete_file отчёт", CUT]);
        assert_eq!(lines, ["open a"]);
        let (lines, _) = run(&["open a\ndelete_file отчёт", "\u{18}\nlook\n", "\u{18}\n"]);
        assert_eq!(lines, ["open a", "look"]);
    }

    #[test]
    fn overlong_line_dropped_whole() {
        let long = "x".repeat(MAX_LINE_CHARS + 1);
        let (lines, dropped) = run(&["say ok\n", &long[..100], &long[100..], "\nsay next\n"]);
        assert_eq!(lines, ["say ok", OVERLONG, "say next"]);
        assert_eq!(dropped, 1);
    }

    #[test]
    fn overlong_line_in_one_chunk_and_unfinished() {
        let long = "y".repeat(MAX_LINE_CHARS + 5);
        let text = format!("{long}\nsay a\n{long}");
        let (lines, dropped) = run(&[&text]);
        assert_eq!(lines, [OVERLONG, "say a", OVERLONG]);
        assert_eq!(dropped, 2);
    }

    #[test]
    fn exact_limit_is_kept_and_counts_chars_not_bytes() {
        let line = "я".repeat(MAX_LINE_CHARS);
        let (lines, dropped) = run(&[&line, "\n"]);
        assert_eq!(lines.len(), 1);
        assert_eq!(dropped, 0);
    }
}
