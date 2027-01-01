//! Документ Word на столе: абзацы карты и правки мозга в них.
//!
//! Правка должна менять сам показанный текст. Раньше слова ответа дописывались под прежней картой, и
//! ни судья, ни следующая просьба не видели, какой абзац куда ушёл. Номера в правках означают карту,
//! которую мозг видел, поэтому каждый абзац помнит свой номер до конца ответа, как и настоящие руки.

use std::fmt::Write as _;
use std::ops::Range;

use serde_json::Value;

/// Как стили мозга называются в карте.
const STYLES: [(&str, &str); 9] = [
    ("normal", "Обычный"),
    ("title", "Название"),
    ("subtitle", "Подзаголовок"),
    ("quote", "Цитата"),
    ("heading1", "Заголовок 1"),
    ("heading2", "Заголовок 2"),
    ("heading3", "Заголовок 3"),
    ("bullet", "Маркированный список"),
    ("number", "Нумерованный список"),
];

#[derive(Debug, Clone, Default)]
struct Line {
    /// Номер в карте, которую видел мозг; у нового абзаца его нет.
    number: Option<u64>,
    /// За каким номером абзац вставлен: следующий такой же встаёт после него.
    behind: Option<u64>,
    /// Стиль и вид в скобках карты.
    look: Vec<String>,
    /// Не абзац, а строка о том, что текстом не покажешь: диаграмма, поля, оглавление.
    is_note: bool,
    body: String,
}

/// Открытый документ.
#[derive(Debug, Clone, Default)]
pub(in crate::bench) struct Document(Vec<Line>);

impl Document {
    /// Документ по карте. Без номеров в ней абзац это каждая непустая строка.
    pub(in crate::bench) fn read(map: &str) -> Self {
        let is_numbered = map.lines().any(|line| numbered(line).is_some());
        let mut lines: Vec<Line> = Vec::new();
        for text in map.lines().filter(|line| !line.trim().is_empty()) {
            let (number, rest) = match numbered(text) {
                Some((number, rest)) if is_numbered => (Some(number), rest),
                _ if is_numbered => (None, text),
                _ => (Some(count(&lines) + 1), text),
            };
            let (look, body) = looked(rest.trim());
            lines.push(Line {
                number,
                is_note: number.is_none(),
                look,
                body: body.to_owned(),
                ..Line::default()
            });
        }
        Self(lines)
    }

    /// Карта с номерами по порядку, такую мозг увидит в следующий раз.
    pub(in crate::bench) fn map(&self) -> String {
        let mut out = String::new();
        let mut n = 0;
        for line in &self.0 {
            if line.is_note {
                let _ = writeln!(out, "{}", line.body);
                continue;
            }
            n += 1;
            let look = line.look.join(", ");
            let look = if look.is_empty() {
                look
            } else {
                format!("[{look}] ")
            };
            let _ = writeln!(out, "{n}. {look}{}", line.body);
        }
        out
    }

    /// Исполнить правки ответа по порядку. Возвращает, какие не вышли и почему. `may_delete`: просил ли
    /// хозяин удалять; без этого настоящий Word ничего не стирает.
    pub(in crate::bench) fn apply(&mut self, reply: &str, may_delete: bool) -> Vec<String> {
        let from = reply.find(['{', '[']).unwrap_or(reply.len());
        let mut ops = Vec::new();
        let all = serde_json::Deserializer::from_str(&reply[from..]).into_iter::<Value>();
        for value in all.map_while(Result::ok) {
            gather(value, &mut ops);
        }
        let failed: Vec<String> = ops
            .iter()
            .filter_map(|op| {
                let why = if !may_delete && erases(op) {
                    "удалять не просили".to_owned()
                } else {
                    self.one(op).err()?
                };
                Some(format!("{}: {why}", word(op, "op")))
            })
            .collect();
        // Следующий ответ увидит уже новую карту.
        for (n, line) in (1..).zip(self.0.iter_mut().filter(|line| !line.is_note)) {
            line.number = Some(n);
        }
        for line in &mut self.0 {
            line.behind = None;
        }
        failed
    }

    fn one(&mut self, op: &Value) -> Result<(), String> {
        match word(op, "op") {
            "edit_paragraph" => self.edit(op),
            "insert_paragraphs" => self.insert(op),
            "delete_paragraphs" => {
                let span = self.span(op)?;
                self.0.drain(span);
                Ok(())
            }
            "move_paragraphs" => self.relocate(op),
            "replace_text" => self.replace(word(op, "find"), word(op, "with")),
            "heading" => {
                let level = op.get("level").and_then(Value::as_u64).unwrap_or(1);
                self.add(word(op, "text"), &format!("heading{level}"), op);
                Ok(())
            }
            "paragraph" => {
                self.add(word(op, "text"), word(op, "style"), op);
                Ok(())
            }
            "bullets" => {
                let is_numbered = op.get("numbered").and_then(Value::as_bool) == Some(true);
                let style = if is_numbered { "number" } else { "bullet" };
                for item in strings(op, "items") {
                    self.add(item, style, &Value::Null);
                }
                Ok(())
            }
            "table" => {
                // У настоящей карты каждая ячейка тоже абзац со своим номером.
                for row in op
                    .get("data")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    for cell in row.as_array().into_iter().flatten() {
                        self.add(cell.as_str().unwrap_or_default(), "", &Value::Null);
                    }
                }
                Ok(())
            }
            _ => {
                self.0.push(Line {
                    is_note: true,
                    body: format!("({op})"),
                    ..Line::default()
                });
                Ok(())
            }
        }
    }

    /// Где сейчас абзац с этим номером карты.
    fn at(&self, number: u64) -> Result<usize, String> {
        let found = self.0.iter().position(|l| l.number == Some(number));
        found.ok_or_else(|| format!("абзаца {number} нет"))
    }

    /// Абзацы от `n` до `to` сплошным куском.
    fn span(&self, op: &Value) -> Result<Range<usize>, String> {
        let from = number(op, "n").ok_or("не назван абзац")?;
        let to = number(op, "to").unwrap_or(from);
        let (first, last) = (self.at(from)?, self.at(to)?);
        let count = usize::try_from(to.saturating_sub(from)).unwrap_or(usize::MAX);
        if last.checked_sub(first) != Some(count) {
            return Err(format!("абзацы {from}-{to} не идут подряд"));
        }
        Ok(first..last + 1)
    }

    /// Место сразу за абзацем `after` и за тем, что уже вставлено после него.
    fn gap(&self, op: &Value) -> Result<(usize, u64), String> {
        let after = number(op, "after").ok_or("не названо место")?;
        let start = if after == 0 { 0 } else { self.at(after)? + 1 };
        let added = self.0[start..]
            .iter()
            .take_while(|l| l.behind == Some(after))
            .count();
        Ok((start + added, after))
    }

    fn edit(&mut self, op: &Value) -> Result<(), String> {
        let span = self.span(op)?;
        let look = op.get("look").unwrap_or(&Value::Null);
        let part = word(op, "part");
        if let Some(text) = op.get("text").and_then(Value::as_str) {
            self.0[span.start].body = flat(text);
        }
        // Слова ищутся уже в новом тексте, как у настоящих рук.
        if !part.is_empty() && !self.0[span.start].body.contains(part) {
            return Err(format!("слов «{part}» в абзаце нет"));
        }
        for line in &mut self.0[span] {
            dress(line, look, part);
        }
        Ok(())
    }

    fn insert(&mut self, op: &Value) -> Result<(), String> {
        let (at, after) = self.gap(op)?;
        // Вид у нового абзаца соседский, но обычный текст после заголовка заголовком не становится.
        let neighbour = if after == 0 { 0 } else { self.at(after)? };
        let mut taken = self.0.get(neighbour).map_or_default(|l| l.look.clone());
        if after != 0 && taken.first().is_some_and(|s| s.starts_with("Заголовок")) {
            taken.clear();
        }
        let look = op.get("look").unwrap_or(&Value::Null);
        let new: Vec<Line> = strings(op, "texts")
            .map(|text| {
                let mut line = Line {
                    behind: Some(after),
                    look: taken.clone(),
                    body: flat(text),
                    ..Line::default()
                };
                dress(&mut line, look, "");
                line
            })
            .collect();
        self.0.splice(at..at, new);
        Ok(())
    }

    fn relocate(&mut self, op: &Value) -> Result<(), String> {
        let span = self.span(op)?;
        let (at, _) = self.gap(op)?;
        if span.start < at && at < span.end {
            return Err("место внутри самого куска".to_owned());
        }
        let moved: Vec<Line> = self.0.drain(span.clone()).collect();
        let at = if at >= span.end { at - span.len() } else { at };
        self.0.splice(at..at, moved);
        Ok(())
    }

    fn replace(&mut self, find: &str, with: &str) -> Result<(), String> {
        let mut is_found = false;
        for line in self.0.iter_mut().filter(|line| !line.is_note) {
            if let Some(new) = replaced(&line.body, find, with) {
                line.body = new;
                is_found = true;
            }
        }
        if is_found {
            Ok(())
        } else {
            Err(format!("слова «{find}» нет"))
        }
    }

    /// Новый абзац в конце.
    fn add(&mut self, text: &str, style: &str, look: &Value) {
        let mut line = Line {
            body: flat(text),
            ..Line::default()
        };
        set_style(&mut line, style);
        dress(&mut line, look, "");
        self.0.push(line);
    }
}

/// Стирает ли правка написанное.
fn erases(op: &Value) -> bool {
    match word(op, "op") {
        "delete_paragraphs" => true,
        "replace_text" => word(op, "with").is_empty(),
        "edit_paragraph" => op
            .get("text")
            .and_then(Value::as_str)
            .is_some_and(|t| t.trim().is_empty()),
        _ => false,
    }
}

/// Сколько в документе абзацев.
fn count(lines: &[Line]) -> u64 {
    lines.iter().filter(|line| !line.is_note).count() as u64
}

/// `2. текст` из сцены или `2 [Стиль] "текст"` из настоящей карты.
fn numbered(line: &str) -> Option<(u64, &str)> {
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    let (number, rest) = line.split_at(digits);
    let rest = match rest.strip_prefix(". ") {
        Some(rest) => rest,
        None if rest == "." => "",
        None => rest.strip_prefix(' ').filter(|r| r.starts_with('['))?,
    };
    Some((number.parse().ok()?, rest))
}

/// Вид в скобках отдельно от текста. `[1]` в начале это ссылка на источник, а не вид.
fn looked(text: &str) -> (Vec<String>, &str) {
    let cut = text
        .strip_prefix('[')
        .filter(|rest| rest.starts_with(char::is_alphabetic))
        .and_then(|rest| rest.split_once(']'));
    cut.map_or_else(
        || (Vec::new(), text),
        |(look, body)| (look.split(", ").map(str::to_owned).collect(), body.trim()),
    )
}

/// Операции ответа: по одной в строке, списком или внутри общего объекта.
pub(super) fn gather(value: Value, ops: &mut Vec<Value>) {
    match value {
        Value::Object(fields) if fields.get("op").is_some_and(Value::is_string) => {
            ops.push(Value::Object(fields));
        }
        Value::Object(fields) => fields.into_iter().for_each(|(_, one)| gather(one, ops)),
        Value::Array(all) => all.into_iter().for_each(|one| gather(one, ops)),
        _ => {}
    }
}

pub(super) fn word<'a>(op: &'a Value, name: &str) -> &'a str {
    op.get(name).and_then(Value::as_str).unwrap_or_default()
}

pub(super) fn number(op: &Value, name: &str) -> Option<u64> {
    op.get(name).and_then(Value::as_u64)
}

fn strings<'a>(op: &'a Value, name: &str) -> impl Iterator<Item = &'a str> {
    let all = op.get(name).and_then(Value::as_array);
    all.into_iter().flatten().filter_map(Value::as_str)
}

/// Абзац карты всегда одной строкой, иначе его хвост прочёлся бы чужой строкой.
fn flat(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn set_style(line: &mut Line, style: &str) {
    let Some((_, named)) = STYLES.iter().find(|(own, _)| *own == style) else {
        return;
    };
    // Другой стиль снимает и ручное оформление.
    line.look.clear();
    if *named != "Обычный" {
        line.look.push((*named).to_owned());
    }
}

/// Поменять в виде абзаца только названное; `part`: лишь у этих слов.
fn dress(line: &mut Line, look: &Value, part: &str) {
    if part.is_empty() {
        set_style(line, word(look, "style"));
    }
    let whose = if part.is_empty() {
        String::new()
    } else {
        format!(" «{part}»")
    };
    for (name, value) in look.as_object().into_iter().flatten() {
        if matches!(&**name, "op" | "text" | "level" | "style") {
            continue;
        }
        let start = format!("{name}{whose}");
        line.look
            .retain(|own| *own != start && !own.starts_with(&format!("{start}: ")));
        match value {
            Value::Bool(true) => line.look.push(start),
            Value::Bool(false) | Value::Null => {}
            Value::String(text) => line.look.push(format!("{start}: {text}")),
            other => line.look.push(format!("{start}: {other}")),
        }
    }
}

/// Слово целиком, как его меняют настоящие руки: с заглавной остаётся с заглавной, а убранное уходит
/// вместе с одним пробелом. `None`: такого слова нет.
fn replaced(body: &str, find: &str, with: &str) -> Option<String> {
    let text: Vec<char> = body.chars().collect();
    let find: Vec<char> = find.chars().collect();
    let (first, last) = (*find.first()?, *find.last()?);
    let is_edge = |inside: char, outside: Option<&char>| {
        !inside.is_alphanumeric() || outside.is_none_or(|c| !c.is_alphanumeric())
    };
    let mut out = String::new();
    let (mut at, mut is_found) = (0, false);
    while at < text.len() {
        let end = at + find.len();
        let is_here = text.get(at..end).is_some_and(|here| {
            let is_raised = first.is_lowercase() && here[0].to_lowercase().eq([first]);
            (here[0] == first || is_raised)
                && here[1..] == find[1..]
                && is_edge(first, at.checked_sub(1).map(|p| &text[p]))
                && is_edge(last, text.get(end))
        });
        if !is_here {
            out.push(text[at]);
            at += 1;
            continue;
        }
        is_found = true;
        let mut new = with.chars();
        if with.is_empty() {
            if out.ends_with(' ') {
                out.pop();
            } else if out.is_empty() && text.get(end) == Some(&' ') {
                at += 1;
            }
        } else if text[at] != first {
            out.extend(new.next().into_iter().flat_map(char::to_uppercase));
        }
        out.extend(new);
        at += find.len();
    }
    is_found.then_some(out)
}
