//! Чистый лист: заголовок, оформленные строки и кнопки.

#[cfg(any(windows, test))]
use crate::script::raised;

/// Чистое окно: заголовок, текст и кнопки.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Page {
    /// Заголовок.
    #[serde(default)]
    pub title: String,
    /// Простой текст под ним.
    #[serde(default)]
    pub text: String,
    /// Оформленные строки под текстом.
    #[serde(skip)]
    pub rows: Vec<Row>,
    /// Кнопки слева направо, первая главная.
    #[serde(default)]
    pub buttons: Vec<String>,
    /// Каких он красок.
    #[serde(skip)]
    pub tone: Tone,
    /// Это ответ, который растёт вслед за речью: вид строки не должен зависеть от следующих.
    #[serde(skip)]
    pub grows: bool,
}

/// Краски листа.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tone {
    /// Светлая бумага.
    #[default]
    Paper,
    /// Та же бумага, а на ней слова собеседника: ровный крупный текст без заголовка.
    Spoken,
    /// Красное предупреждение с двумя кнопками: первая соглашается, вторая оставляет как есть.
    Red,
}

/// Красный цвет предупреждений.
pub const ALARM: [u8; 3] = [184, 45, 16];

/// Оформленная строка листа. Две звёздочки вокруг слов делают их жирными.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// Чем она на листе служит.
    pub kind: RowKind,
    /// Её текст; в таблице клетки разделены чертой `|`.
    pub text: Box<str>,
}

/// Слова так, как они лягут на лист: степени подняты, минус в равенстве настоящий, а двойные
/// звёздочки сняты. Вместе с ними места жирных слов: с какого знака UTF-16 и сколько их.
#[cfg(any(windows, test))]
pub(crate) fn marked(text: &str) -> (String, Vec<(u32, u32)>) {
    let raised = raised(text);
    let is_equation = raised.contains(['=', '<', '>', '≤', '≥']);
    let text = if is_equation {
        raised.replace(" - ", " − ")
    } else {
        raised
    };
    let (mut out, mut strong, mut at) = (String::with_capacity(text.len()), Vec::new(), 0);
    for (i, piece) in text.split("**").enumerate() {
        let long = piece.encode_utf16().count() as u32;
        if i % 2 == 1 && long > 0 {
            strong.push((at, long));
        }
        out.push_str(piece);
        at += long;
    }
    (tied(&out), strong)
}

/// Предлог, союз и число не повисают в конце строки, а едут на следующую вместе со своим словом.
/// Знаков от этого не больше и не меньше.
#[cfg(any(windows, test))]
fn tied(text: &str) -> String {
    let holds = |piece: &str| {
        let word = piece.rsplit('\n').next().unwrap_or(piece);
        let word = word.trim_start_matches(['«', '(', '"']);
        let is_number = word.ends_with(|c: char| c.is_ascii_digit())
            && word.chars().all(|c| c.is_ascii_digit() || c == ',');
        let is_short = (1..=2).contains(&word.chars().count());
        is_number || is_short && word.chars().all(char::is_alphanumeric)
    };
    let mut out = String::with_capacity(text.len());
    for piece in text.split_inclusive(' ') {
        match piece.strip_suffix(' ') {
            Some(word) if holds(word) => {
                out.push_str(word);
                out.push('\u{a0}');
            }
            _ => out.push_str(piece),
        }
    }
    out
}

/// Для каждой строки название из «название: значение», если таких строк подряд три и больше.
#[cfg(any(windows, test))]
pub(crate) fn paired<'a>(lines: impl Iterator<Item = &'a str>) -> Vec<Option<&'a str>> {
    let mut keys: Vec<_> = lines.map(key_of).collect();
    for run in keys.chunk_by_mut(|a, b| a.is_some() == b.is_some()) {
        if run.len() < 3 {
            run.fill(None);
        }
    }
    keys
}

/// Название вместе с двоеточием. Длинное начало это уже фраза, а не название.
#[cfg(any(windows, test))]
fn key_of(line: &str) -> Option<&str> {
    let (name, value) = line.split_once(": ")?;
    let short = name.chars().count() <= 32 && name.split_whitespace().count() <= 4;
    let is_name = short && !name.trim().is_empty() && !name.contains(['.', '!', '?']);
    (is_name && !value.trim().is_empty()).then(|| &line[..=name.len()])
}

/// Вид строки листа.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    /// Подзаголовок.
    Head,
    /// Простой текст.
    Text,
    /// Пункт списка.
    Item,
    /// Шаг с номером.
    Step,
    /// Ряд таблицы; первый ряд подряд это её шапка.
    Cells,
    /// Формула.
    Math,
}

impl RowKind {
    /// Вид по слову, с которого мозг начал строку.
    pub(crate) fn named(word: &str) -> Option<Self> {
        Some(match word {
            "head" => Self::Head,
            "text" => Self::Text,
            "item" => Self::Item,
            "step" => Self::Step,
            "row" => Self::Cells,
            "math" => Self::Math,
            _ => return None,
        })
    }
}

impl Row {
    /// Пункт вида «18:00–19:00 ужин»: время отдельно, дело отдельно.
    #[cfg(any(windows, test))]
    pub(crate) fn clock(&self) -> Option<(&str, &str)> {
        if !matches!(self.kind, RowKind::Item | RowKind::Step) {
            return None;
        }
        let is_time = |c: char| c.is_ascii_digit() || " :.-–—".contains(c);
        let end = self.text.find(|c| !is_time(c))?;
        let (time, rest) = self.text.split_at(end);
        let time = time.trim_end_matches([' ', ':', '.', '-', '–', '—']);
        let mut ends = time.split(['-', '–', '—']).map(str::trim);
        let is_clock = |end: &str| {
            let (hour, minute) = end.split_once([':', '.']).unwrap_or_default();
            let digits = |part: &str| part.bytes().all(|b| b.is_ascii_digit());
            matches!(hour.len(), 1 | 2) && minute.len() == 2 && digits(hour) && digits(minute)
        };
        (ends.clone().count() <= 2 && ends.all(is_clock)).then_some((time, rest))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_become_letters_and_not_signs() {
        let (text, strong) = marked("Итог: x^2 - 1 = **−1**, не 0");
        assert_eq!(text, "Итог: x²~− 1~= −1, не~0".replace('~', "\u{a0}"));
        let bold = text.encode_utf16().skip(strong[0].0 as usize);
        let bold: Vec<u16> = bold.take(strong[0].1 as usize).collect();
        assert_eq!(String::from_utf16_lossy(&bold), "−1");
        // Дефис в обычной фразе остаётся дефисом, а незакрытые звёздочки не видны.
        assert_eq!(marked("Рейс Москва - **Казань").0, "Рейс Москва - Казань");
    }

    #[test]
    fn a_short_word_goes_to_the_next_line_with_its_own() {
        let (text, _) = marked("Понимаю. С чего «в 5 минут»? Да, 4,2 ГБ\nи всё в 18:30 сегодня");
        let tied = "Понимаю. С~чего «в~5~минут»? Да, 4,2~ГБ\nи~всё в~18:30 сегодня";
        assert_eq!(text, tied.replace('~', "\u{a0}"));
    }

    #[test]
    fn only_three_pairs_in_a_row_make_a_table() {
        let keys = |text: &'static str| paired(text.lines()).into_iter().flatten().count();
        assert_eq!(keys("Вес: 2 кг\nЦвет: белый"), 0);
        assert_eq!(keys("Вес: 2 кг\nЦвет: белый\nЦена: 5"), 3);
        assert_eq!(keys("Вес: 2 кг\nЦвет: белый\nА вот и всё.\nЦена: 5"), 0);
        assert_eq!(keys("Я подумал и решил вот что: да\nВ 9:00\nИтог:"), 0);
    }

    #[test]
    fn a_plan_of_the_day_is_told_from_a_list() {
        let row = |text: &str| Row {
            kind: RowKind::Item,
            text: text.into(),
        };
        let clock = |text: &str| {
            let row = row(text);
            row.clock().map(|(a, b)| (a.to_owned(), b.to_owned()))
        };
        let pair = |a: &str, b: &str| Some((a.to_owned(), b.to_owned()));
        assert_eq!(clock("9:00 Созвон"), pair("9:00", "Созвон"));
        assert_eq!(clock("18:00–19:00 ужин"), pair("18:00–19:00", "ужин"));
        for text in [
            "3 яблока",
            "12.5 кг муки",
            "2026 год",
            "Созвон в 9:00",
            "9:00",
        ] {
            assert_eq!(clock(text), None, "{text}");
        }
    }
}
