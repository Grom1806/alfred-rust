//! XML документов Office: текст абзацев и таблиц, связи между частями.

use quick_xml::events::{BytesRef, BytesStart, Event};
use quick_xml::{Reader, XmlVersion};

use crate::PaperError;

/// Стоит между ячейками одной строки.
pub(crate) const CELL: &str = " | ";

/// Свойства абзаца и запасной вид рисунка: в первых есть «табуляции», которых нет в тексте, во
/// втором тот же текст ещё раз.
const SKIPPED: &[&str] = &["pPr", "sectPr", "Fallback"];

/// Связь части документа с другой: `rId5` это «slides/slide1.xml».
#[derive(Debug)]
pub(crate) struct Link {
    pub(crate) id: String,
    /// Чем она приходится: последнее слово адреса, `slide`.
    pub(crate) kind: String,
    pub(crate) target: String,
}

/// Собираемый текст: пустых строк и хвостов пустых ячеек в нём нет.
#[derive(Default)]
struct Lines {
    text: String,
    /// Во сколько ячеек мы вошли: таблица бывает и внутри ячейки.
    cells: usize,
}

impl Lines {
    /// Конец абзаца. Внутри ячейки это пробел: строка таблицы остаётся одной строкой.
    fn end_line(&mut self) {
        if self.cells > 0 {
            self.space();
            return;
        }
        while self.text.ends_with([' ', '\t', '|']) {
            self.text.pop();
        }
        if !self.text.is_empty() && !self.text.ends_with('\n') {
            self.text.push('\n');
        }
    }

    fn space(&mut self) {
        if !self.text.is_empty() && !self.text.ends_with([' ', '\n']) {
            self.text.push(' ');
        }
    }

    fn end_cell(&mut self) {
        self.cells = self.cells.saturating_sub(1);
        if self.cells > 0 {
            self.space();
            return;
        }
        while self.text.ends_with(' ') && !self.text.ends_with(CELL) {
            self.text.pop();
        }
        self.text.push_str(CELL);
    }

    /// Пустой знак внутри строки или разрыв.
    fn sign(&mut self, tag: &str) {
        match tag {
            "tab" => self.text.push('\t'),
            "br" | "cr" => self.end_line(),
            "noBreakHyphen" => self.text.push('-'),
            _ => {}
        }
    }
}

fn entity(name: &BytesRef<'_>) -> Option<char> {
    if let Ok(Some(sign)) = name.resolve_char_ref() {
        return Some(sign);
    }
    match &**name {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        _ => None,
    }
}

/// Текст части Word или `PowerPoint`: у обоих абзац это `p`, кусок текста `t`, строка таблицы `tr`.
pub(crate) fn text(xml: &str) -> Result<String, PaperError> {
    let mut reader = Reader::from_str(xml);
    let mut lines = Lines::default();
    let mut words = false;
    loop {
        match reader.read_event().map_err(|_| PaperError::Broken)? {
            Event::Eof => break,
            Event::Start(tag) => match tag.local_name().into_inner() {
                skipped if SKIPPED.contains(&skipped) => {
                    let end = reader.read_to_end(tag.name());
                    end.map_err(|_| PaperError::Broken)?;
                }
                "t" => words = true,
                "tc" => lines.cells += 1,
                other => lines.sign(other),
            },
            Event::Empty(tag) => lines.sign(tag.local_name().into_inner()),
            Event::End(tag) => match tag.local_name().into_inner() {
                "t" => words = false,
                "p" | "tr" => lines.end_line(),
                "tc" => lines.end_cell(),
                _ => {}
            },
            Event::Text(part) if words => lines.text.push_str(&part),
            Event::CData(part) if words => lines.text.push_str(&part),
            Event::GeneralRef(name) if words => lines.text.extend(entity(&name)),
            _ => {}
        }
    }
    lines.cells = 0;
    lines.end_line();
    lines.text.truncate(lines.text.trim_end().len());
    Ok(lines.text)
}

/// Свойство метки; имя с приставкой, как оно записано: `r:id`.
fn attribute(tag: &BytesStart<'_>, name: &str) -> Option<String> {
    let found = tag.try_get_attribute(name).ok().flatten()?;
    let value = found.normalized_value(XmlVersion::Implicit1_0).ok()?;
    Some(value.into_owned())
}

/// Имя первой метки: `document`, `workbook` или `presentation`.
pub(crate) fn root(xml: &str) -> Option<String> {
    let mut reader = Reader::from_str(xml);
    loop {
        match reader.read_event().ok()? {
            Event::Start(tag) | Event::Empty(tag) => {
                return Some(tag.local_name().into_inner().to_owned());
            }
            Event::Eof => return None,
            _ => {}
        }
    }
}

/// Значения свойства `name` у всех меток `tag` по порядку.
pub(crate) fn values(xml: &str, tag: &str, name: &str) -> Vec<String> {
    let mut reader = Reader::from_str(xml);
    let mut out = Vec::new();
    while let Ok(event) = reader.read_event() {
        match event {
            Event::Start(at) | Event::Empty(at) if at.local_name().into_inner() == tag => {
                out.extend(attribute(&at, name));
            }
            Event::Eof => break,
            _ => {}
        }
    }
    out
}

/// Связи из файла `.rels`; ссылки наружу, в интернет и на диск, сюда не входят.
pub(crate) fn links(xml: &str) -> Vec<Link> {
    let mut reader = Reader::from_str(xml);
    let mut out = Vec::new();
    while let Ok(event) = reader.read_event() {
        match event {
            Event::Start(at) | Event::Empty(at)
                if at.local_name().into_inner() == "Relationship" =>
            {
                let outside = attribute(&at, "TargetMode").is_some_and(|m| m == "External");
                let kind = attribute(&at, "Type").unwrap_or_default();
                if let (false, Some(id), Some(target)) =
                    (outside, attribute(&at, "Id"), attribute(&at, "Target"))
                {
                    let kind = kind.rsplit('/').next().unwrap_or_default().to_owned();
                    out.push(Link { id, kind, target });
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    out
}
