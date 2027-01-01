//! Места документа: какие строки, столбцы, абзацы и слайды затрагивает ответ мозга макета и что в
//! них написано. Места берутся из карты, которую он видел.

use std::collections::BTreeSet;
use std::ops::RangeInclusive;

use serde_json::Value;

use crate::ops::cell_ref;

/// Дальше этого числа строк диапазон не раскладывается: он про всю таблицу.
const MAX_ROWS: u32 = 2000;

/// Что где написано, по карте документа.
#[derive(Default)]
pub(crate) struct Places {
    /// Номера строк листа, абзацев или слайдов и их текст.
    rows: Vec<(RangeInclusive<u32>, String)>,
    /// Столбцы листа и их названия.
    columns: Vec<(u32, String)>,
}

impl Places {
    /// Строки карт: `3: Галеев | 4`, `B "Проект" number`, `6 [Заголовок 1] "Вывод"`,
    /// `12-20 TABLE 1`, `Slide 3`; строки с отступом продолжают прежнее место.
    pub(crate) fn read(map: &str) -> Self {
        let mut places = Self::default();
        for line in map.lines() {
            if line.starts_with("  ") {
                if let Some((_, text)) = places.rows.last_mut() {
                    text.push(' ');
                    text.push_str(line);
                }
            } else if let Some((column, name)) = heading(line) {
                places.columns.push((column, name.to_owned()));
            } else if let Some((rows, text)) = numbered(line) {
                places.rows.push((rows, text.to_owned()));
            }
        }
        places
    }

    /// Документ пуст: спутать в нём нечего.
    pub(crate) fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Последняя занятая строка.
    pub(crate) fn last(&self) -> u32 {
        self.rows.last().map_or(0, |(rows, _)| *rows.end())
    }

    /// Есть ли место, о тексте которого `is` говорит «да».
    pub(crate) fn any_row(&self, is: impl Fn(&str) -> bool) -> bool {
        self.rows.iter().any(|(_, text)| is(text))
    }

    /// Что написано в каждом месте, которое назвал ответ.
    pub(crate) fn texts<'a>(&'a self, touched: &'a Touched) -> impl Iterator<Item = &'a str> {
        let rows = self.rows.iter().filter(|(rows, _)| {
            let mut inside = touched.lines.range(rows.clone());
            inside.next().is_some()
        });
        let columns = self.columns.iter();
        let columns = columns.filter(|(column, _)| touched.headings.contains(column));
        let texts = rows.map(|(_, text)| text.as_str());
        texts.chain(columns.map(|(_, name)| name.as_str()))
    }
}

/// `B "Проект" number` → (2, «Проект»).
fn heading(line: &str) -> Option<(u32, &str)> {
    let (letters, rest) = line.split_once(" \"")?;
    let (column, _) = cell_ref(&format!("{letters}1"))?;
    rest.split_once('"').map(|(name, _)| (column, name))
}

/// `6 "Текст"`, `3: Савин | 4`, `12-20 TABLE 1`, `Slide 3` → номера и остальное.
fn numbered(line: &str) -> Option<(RangeInclusive<u32>, &str)> {
    let line = line.strip_prefix("Slide ").unwrap_or(line);
    let end = line
        .find(|c: char| !c.is_ascii_digit() && c != '-')
        .unwrap_or(line.len());
    let (number, text) = line.split_at(end);
    let (from, to) = number.split_once('-').unwrap_or((number, number));
    let rows = from.parse().ok()?..=to.parse().ok()?;
    (text.is_empty() || text.starts_with([' ', ':', '.'])).then_some((rows, text))
}

/// Какие места называет ответ мозга макета и что он пишет.
#[derive(Default)]
pub(crate) struct Touched {
    /// Строки и столбцы, которые он правит.
    pub(crate) rows: BTreeSet<u32>,
    pub(crate) columns: BTreeSet<u32>,
    /// Строки, названные по одной, и все названные столбцы, в том числе в формулах: по ним видно,
    /// о ком и о чём речь. «A2:A40» никого из строк не называет.
    lines: BTreeSet<u32>,
    headings: BTreeSet<u32>,
    /// Сортирует или подводит итог: это делается со всей таблицей.
    pub(crate) table: bool,
    /// Строки и числа ответа через пробел, кроме названия самого дела.
    pub(crate) written: String,
}

impl Touched {
    /// По ответу мозга макета. Неразобранный ответ не затрагивает ничего.
    pub(crate) fn by(reply: &str) -> Self {
        let mut touched = Self::default();
        let json = reply
            .find('{')
            .zip(reply.rfind('}'))
            .and_then(|(from, to)| reply.get(from..=to));
        if let Some(Value::Object(fields)) = json.and_then(|json| serde_json::from_str(json).ok()) {
            let deed = fields.iter().filter(|(field, _)| *field != "name");
            deed.for_each(|(_, value)| touched.walk(value));
        }
        touched
    }

    fn walk(&mut self, value: &Value) {
        match value {
            Value::Object(fields) => {
                self.numbered(fields);
                self.block(fields);
                let op = fields.get("op").and_then(Value::as_str);
                self.table |= matches!(op, Some("sort" | "total"));
                fields.values().for_each(|v| self.walk(v));
            }
            Value::Array(items) => items.iter().for_each(|v| self.walk(v)),
            Value::String(text) => {
                self.write(text);
                self.addresses(text);
            }
            Value::Number(number) => self.write(&number.to_string()),
            Value::Bool(_) | Value::Null => {}
        }
    }

    fn write(&mut self, text: &str) {
        self.written.push_str(text);
        self.written.push(' ');
    }

    /// `n`, `to` и `after` абзаца, `row` и `count` листа, `slide` презентации.
    fn numbered(&mut self, fields: &serde_json::Map<String, Value>) {
        let number = |name: &str| {
            let number = fields.get(name).and_then(Value::as_u64)?;
            u32::try_from(number).ok()
        };
        for place in [number("after"), number("slide")].into_iter().flatten() {
            self.each(place, place);
        }
        if let Some(n) = number("n") {
            self.each(n, number("to").unwrap_or(n));
        }
        // В ячейке таблицы на слайде `row` считается внутри этой таблицы.
        if let Some(row) = number("row").filter(|_| !fields.contains_key("slide")) {
            let count = number("count").unwrap_or(1).max(1);
            self.each(row, row.saturating_add(count - 1));
        }
    }

    /// `at` и `values`: значения ложатся вправо и вниз от ячейки.
    fn block(&mut self, fields: &serde_json::Map<String, Value>) {
        let at = fields.get("at").and_then(Value::as_str).and_then(cell_ref);
        let values = fields.get("values").and_then(Value::as_array);
        let Some(((column, row), values)) = at.zip(values) else {
            return;
        };
        let size = |n: usize| u32::try_from(n.max(1) - 1).unwrap_or(0);
        let wide = values.iter().filter_map(Value::as_array).map(Vec::len);
        let right = column.saturating_add(size(wide.max().unwrap_or(1)));
        self.columns.extend(column..=right);
        self.headings.extend(column..=right);
        self.each(row, row.saturating_add(size(values.len())));
    }

    /// Адреса в строке ответа. Формула читает их, а меняется та ячейка, в которой она стоит.
    fn addresses(&mut self, text: &str) {
        for word in text.split(|c: char| !c.is_alphanumeric() && c != ':') {
            let (from, to) = word.split_once(':').unwrap_or((word, word));
            let Some((from, to)) = cell_ref(from).zip(cell_ref(to)) else {
                continue;
            };
            let columns = from.0.min(to.0)..=from.0.max(to.0);
            let (first, last) = (from.1.min(to.1), from.1.max(to.1));
            if !text.starts_with('=') {
                self.columns.extend(columns.clone());
                self.rows.extend(rows(first, last));
            }
            self.headings.extend(columns);
            if first == last {
                self.lines.insert(first);
            }
        }
    }

    /// Каждая из этих строк названа сама.
    fn each(&mut self, from: u32, to: u32) {
        self.rows.extend(rows(from, to));
        self.lines.extend(rows(from, to));
    }
}

fn rows(from: u32, to: u32) -> RangeInclusive<u32> {
    from..=to.min(from.saturating_add(MAX_ROWS))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_map_tells_what_stands_where() {
        let sheet = "OPEN SHEET \"Лига\", used A1:C3.\nTABLE A1:C3, header in row 1, data rows 2-3.\n\
                     Columns:\nA \"Команда\" text\nC \"Очки\" number; C2: =B2*2\nRows:\n2: Кедр | 4 | 8\n\
                     3: Сокол | 1 | 2\nSelected: A1";
        let places = Places::read(sheet);
        let headings: Vec<_> = places
            .columns
            .iter()
            .map(|(c, n)| (*c, n.as_str()))
            .collect();
        assert_eq!(headings, [(1, "Команда"), (3, "Очки")]);
        assert_eq!((places.rows.len(), places.last()), (2, 3));

        let text = "Document: 9 paragraphs, 40 words. Cursor in paragraph 2.\n1 [Заголовок 1] \"Мёд\"\n\
                    2 \"Пчёлы\" bold\n3-8 TABLE 1, 2 rows x 3 columns\n  3 \"Улей\" | 4 \"Вес\"\n9 empty\n";
        let places = Places::read(text);
        let rows: Vec<_> = places.rows.iter().map(|(at, _)| at.clone()).collect();
        assert_eq!(rows, [1..=1, 2..=2, 3..=8, 9..=9]);
        assert!(places.rows[2].1.contains("Улей"));

        let deck = "Slides: 2; the slide is 960x540.\nSlide 1 background #FFFFFF\n  shape 2 text \"План\"\n\
                    Slide 2\n  shape 3 text \"Сроки\"\n";
        let places = Places::read(deck);
        assert_eq!(places.rows[1].0, 2..=2);
        assert!(places.rows[1].1.contains("Сроки"));
    }

    #[test]
    fn a_reply_tells_what_it_touches() {
        let rows = |reply: &str| Touched::by(reply).rows.into_iter().collect::<Vec<_>>();
        let columns = |reply: &str| Touched::by(reply).columns.into_iter().collect::<Vec<_>>();
        let block =
            r#"{"ops":[{"op":"range","at":"A7","values":[["Сокол",1,"=B9*2+D9"],["Кедр",2]]}]}"#;
        assert_eq!((rows(block), columns(block)), (vec![7, 8], vec![1, 2, 3]));
        let fill = r#"{"ops":[{"op":"fill","range":"E2:E4","formula":"=SUM(B2:D2)"}]}"#;
        assert_eq!((rows(fill), columns(fill)), (vec![2, 3, 4], vec![5]));
        let asked = r#"{"name":"answer","answer":"Всего {{SUM(C2:C3)}}"}"#;
        assert_eq!((rows(asked), columns(asked)), (vec![2, 3], vec![3]));
        assert_eq!(
            rows(r#"{"ops":[{"op":"delete_rows","row":5,"count":2}]}"#),
            [5, 6]
        );
        assert_eq!(
            rows(r#"{"ops":[{"op":"move_paragraphs","n":7,"to":8,"after":4}]}"#),
            [4, 7, 8]
        );
        assert_eq!(
            rows(r#"{"ops":[{"op":"edit","slide":2,"shape":5,"row":9}]}"#),
            [2]
        );
        assert_eq!(rows("не вышло"), [0; 0]);
    }

    /// Имена берутся из строк, названных по одной: «A2:A3» никого не называет.
    #[test]
    fn a_range_names_its_columns_but_not_everyone_in_it() {
        let places = Places::read(
            "Лига\nA \"Команда\" text\nB \"Очки\" number\n2: Кедр | 4\n3: Сокол | 1\n",
        );
        let texts = |reply: &str| {
            let touched = Touched::by(reply);
            places
                .texts(&touched)
                .map(str::trim)
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };
        assert_eq!(texts(r#"{"answer":"{{SUM(B2:B3)}}"}"#), ["Очки"]);
        assert_eq!(
            texts(r#"{"ops":[{"at":"C3","values":[["=B3*2"]]}]}"#),
            [": Сокол | 1", "Очки"]
        );
    }
}
