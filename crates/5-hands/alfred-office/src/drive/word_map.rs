//! Карта открытого документа Word для мозга: абзацы по номерам со стилем, выравниванием и
//! текстом, таблицы, выделение. Только чтение, программа не запускается. Карта уходит мозгу
//! вместе с просьбой хозяина и никуда не записывается.

use std::fmt::Write as _;
use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::sync::{Mutex, PoisonError};

use super::deck_map::DeckMap;
use super::excel_backup::find_book;
use super::{Com, ComError, Res, Session, Val};
use crate::ops::App;

/// Длиннее карта не бывает: дальше абзацы не перечисляются.
const MAX_CHARS: usize = 16_000;
const MAX_LISTED: usize = 200;
/// Длиннее абзац обрезается, и целиком его уже не переписать.
const MAX_TEXT: usize = 1500;
const MAX_TABLES: i32 = 50;
/// Больше абзацев по одному не читается: это минуты.
const MAX_SLOW: usize = 1500;
/// Слова карты о документе без картинок: просьбу о фотографии, которой нет, исполнить нечем.
pub const NO_PICTURES: &str = "No pictures in it.";

/// Абзац: текст без знака конца.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Par {
    pub(super) body: String,
    /// Последний абзац ячейки или конец строки таблицы.
    pub(super) cell_end: bool,
}

/// Что мозг видел об абзаце.
#[derive(Debug, Clone)]
pub(super) struct Known {
    pub(super) print: u64,
    /// Перечислен целиком: можно переписывать и удалять.
    pub(super) seen: bool,
    /// Номер таблицы, 0 — вне таблиц.
    pub(super) table: usize,
}

/// Какой документ описала последняя карта.
#[derive(Debug, Clone)]
pub(super) struct Pin {
    pub(super) name: String,
    pub(super) lines: Vec<Known>,
}

static PIN: Mutex<(u64, Option<Pin>)> = Mutex::new((0, None));

pub(super) fn pinned(id: u64) -> Option<Pin> {
    let kept = PIN.lock().unwrap_or_else(PoisonError::into_inner);
    kept.1.clone().filter(|_| kept.0 == id)
}

/// Открытый документ с этим полным именем.
pub(super) fn open_named<C: Com>(
    s: &Session<'_, C>,
    application: &C::Obj,
    name: &str,
) -> Option<C::Obj> {
    let documents = s.obj(application, "Documents", &[]).ok()?;
    find_book(s, &documents, name)
}

pub(super) fn print(text: &str) -> u64 {
    let mut hash = DefaultHasher::new();
    text.hash(&mut hash);
    hash.finish()
}

fn whole(n: f64) -> i32 {
    #[allow(clippy::cast_possible_truncation)]
    let n = n as i32;
    n
}

/// Текст документа по абзацам. Абзац кончается `\r`, ячейка — `\r\u{7}`; `breaks`: разрыв
/// раздела `\u{c}` тоже кончает абзац (разрыв страницы пишется тем же знаком и не кончает).
fn split(text: &str, breaks: bool) -> Vec<Par> {
    let mut found = Vec::new();
    let mut body = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\r' || (breaks && c == '\u{c}') {
            let cell_end = c == '\r' && chars.next_if_eq(&'\u{7}').is_some();
            found.push(Par {
                body: std::mem::take(&mut body),
                cell_end,
            });
        } else {
            body.push(c);
        }
    }
    if !body.is_empty() {
        found.push(Par {
            body,
            cell_end: false,
        });
    }
    found
}

/// Все абзацы документа. Текст читается одним обращением; если знаки конца не сошлись с числом
/// абзацев, читается каждый.
pub(super) fn paragraphs<C: Com>(s: &Session<'_, C>, document: &C::Obj) -> Res<Vec<Par>> {
    let text = s.text(&s.obj(document, "Content", &[])?, "Text")?;
    let all = s.obj(document, "Paragraphs", &[])?;
    let count = usize::try_from(whole(s.number(&all, "Count")?)).unwrap_or(0);
    for breaks in [false, true] {
        let found = split(&text, breaks);
        if found.len() == count {
            return Ok(found);
        }
    }
    if count > MAX_SLOW {
        return Err(ComError::Failed("документ слишком велик".to_owned()));
    }
    (1..=count)
        .map(|i| {
            let index = Val::Int(i32::try_from(i).unwrap_or(i32::MAX));
            let one = s.obj(&all, "Item", &[index])?;
            let raw = s.text(&s.obj(&one, "Range", &[])?, "Text")?;
            let body = raw.strip_suffix('\u{7}').unwrap_or(&raw);
            Ok(Par {
                body: body
                    .strip_suffix(['\r', '\u{c}'])
                    .unwrap_or(body)
                    .to_owned(),
                cell_end: raw.ends_with('\u{7}'),
            })
        })
        .collect()
}

/// Номер абзаца (с единицы), в котором стоит знак `position`.
fn number_at<C: Com>(s: &Session<'_, C>, document: &C::Obj, position: i32) -> Res<usize> {
    let before = s.obj(
        document,
        "Range",
        &[Val::Int(0), Val::Int(position.saturating_add(1))],
    )?;
    let count = s.number(&s.obj(&before, "Paragraphs", &[])?, "Count")?;
    usize::try_from(whole(count)).map_err(|_| ComError::Failed("номер абзаца".to_owned()))
}

/// Таблица документа: первый абзац, сколько их и столбцов (0 — строки неровные).
struct Table {
    first: usize,
    count: usize,
    columns: usize,
    rows: usize,
}

fn tables<C: Com>(s: &Session<'_, C>, document: &C::Obj, pars: &[Par]) -> Res<Vec<Table>> {
    let all = s.obj(document, "Tables", &[])?;
    let count = whole(s.number(&all, "Count")?);
    if count > MAX_TABLES {
        return Err(ComError::Failed("слишком много таблиц".to_owned()));
    }
    (1..=count)
        .map(|i| {
            let table = s.obj(&all, "Item", &[Val::Int(i)])?;
            let range = s.obj(&table, "Range", &[])?;
            let first = number_at(s, document, whole(s.number(&range, "Start")?))?;
            let size = |of: &C::Obj, name: &str| -> Res<usize> {
                let n = s.number(&s.obj(of, name, &[])?, "Count")?;
                Ok(usize::try_from(whole(n)).unwrap_or(0))
            };
            let count = size(&range, "Paragraphs")?;
            let (rows, columns) = (size(&table, "Rows")?, size(&table, "Columns")?);
            let cells = pars
                .iter()
                .skip(first.saturating_sub(1))
                .take(count)
                .filter(|p| p.cell_end)
                .count();
            // У каждой строки есть ещё знак её конца; объединённые ячейки счёт ломают.
            let even = cells == rows * (columns + 1);
            Ok(Table {
                first,
                count,
                columns: if even { columns } else { 0 },
                rows,
            })
        })
        .collect()
}

/// Знаки объектов и полей: картинка, сноска, примечание, поле, разрыв страницы.
pub(super) fn holds_object(body: &str) -> bool {
    body.contains(|c| {
        matches!(
            c,
            '\u{1}' | '\u{2}' | '\u{5}' | '\u{8}' | '\u{c}' | '\u{13}' | '\u{14}' | '\u{15}'
        )
    })
}

/// Текст для мозга и обрезан ли он.
fn shown(body: &str) -> (String, bool) {
    let clean: String = body
        .chars()
        .filter_map(|c| match c {
            '\u{b}' => Some('\n'),
            '\u{1e}' => Some('-'),
            '\t' => Some('\t'),
            c if c.is_control() => None,
            c => Some(c),
        })
        .collect();
    match clean.char_indices().nth(MAX_TEXT) {
        Some((at, _)) => (format!("{}…", &clean[..at]), true),
        None => (clean, false),
    }
}

/// Одинаковое по всему документу: у смешанного программа отвечает числом вне пределов.
struct Uniform {
    size: Option<f64>,
    bold: Option<f64>,
    align: Option<f64>,
}

fn size_of<C: Com>(s: &Session<'_, C>, range: &C::Obj) -> Option<f64> {
    let size = s.number(&s.obj(range, "Font", &[]).ok()?, "Size").ok()?;
    (1.0..=1638.0).contains(&size).then_some(size)
}

fn bold_of<C: Com>(s: &Session<'_, C>, range: &C::Obj) -> Option<f64> {
    let bold = s.number(&s.obj(range, "Font", &[]).ok()?, "Bold").ok()?;
    (-1.0..=0.0).contains(&bold).then_some(bold)
}

fn align_of<C: Com>(s: &Session<'_, C>, range: &C::Obj) -> Option<f64> {
    let format = s.obj(range, "ParagraphFormat", &[]).ok()?;
    let align = s.number(&format, "Alignment").ok()?;
    (0.0..=3.0).contains(&align).then_some(align)
}

/// ` [Обычный] right size 14 bold`: то, что отличает абзац.
fn look<C: Com>(s: &Session<'_, C>, document: &C::Obj, index: usize, same: &Uniform) -> String {
    let index = Val::Int(i32::try_from(index).unwrap_or(i32::MAX));
    let mut line = String::new();
    let Ok(one) = s
        .obj(document, "Paragraphs", &[])
        .and_then(|all| s.obj(&all, "Item", &[index]))
    else {
        return line;
    };
    let style = s
        .obj(&one, "Style", &[])
        .and_then(|style| s.text(&style, "NameLocal"));
    if let Ok(style) = style {
        let _ = write!(line, " [{style}]");
    }
    let Ok(range) = s.obj(&one, "Range", &[]) else {
        return line;
    };
    if let Some(align) = same.align.or_else(|| align_of(s, &range)) {
        line.push_str(match whole(align) {
            1 => " center",
            2 => " right",
            3 => " justify",
            _ => "",
        });
    }
    if same.size.is_none()
        && let Some(size) = size_of(s, &range)
    {
        let _ = write!(line, " size {size}");
    }
    if same.bold.or_else(|| bold_of(s, &range)) == Some(-1.0) {
        line.push_str(" bold");
    }
    line
}

/// Где курсор или что выделено; в колонтитуле и примечании — ничего.
fn selection<C: Com>(s: &Session<'_, C>, app: &C::Obj, document: &C::Obj) -> Option<String> {
    let chosen = s.obj(app, "Selection", &[]).ok()?;
    if whole(s.number(&chosen, "StoryType").ok()?) != 1 {
        return None;
    }
    let start = whole(s.number(&chosen, "Start").ok()?);
    let end = whole(s.number(&chosen, "End").ok()?);
    let first = number_at(s, document, start).ok()?;
    if end <= start {
        return Some(format!("Cursor in paragraph {first}."));
    }
    let last = number_at(s, document, end - 1).ok()?;
    let (text, _) = shown(&s.text(&chosen, "Text").ok()?.replace('\r', "\u{b}"));
    let text: String = text.chars().take(200).collect();
    Some(format!("Selected: paragraphs {first}-{last}, {text:?}."))
}

/// Карта активного документа. `None` — описывать нечего: Word не открыт или документ пуст.
///
/// # Errors
/// Документ есть, но не читается.
pub fn document_map<C: Com>(com: &C) -> Result<Option<DeckMap>, ComError> {
    let s = Session { com };
    let Ok(app) = com.attach(App::Word.prog_id()) else {
        return Ok(None);
    };
    let Ok(document) = s.obj(&app, "ActiveDocument", &[]) else {
        return Ok(None);
    };
    let name = s.text(&document, "FullName")?;
    let chosen = || selection(&s, &app, &document);
    let Some((text, lines)) = describe(&s, &document, chosen)? else {
        return Ok(None);
    };
    let mut kept = PIN.lock().unwrap_or_else(PoisonError::into_inner);
    kept.0 += 1;
    kept.1 = Some(Pin { name, lines });
    Ok(Some(DeckMap { text, pin: kept.0 }))
}

/// Тот же документ после дела. Номера прежней карты остаются в силе: их мог уже увидеть мозг.
pub(super) fn reread<C: Com>(s: &Session<'_, C>, document: &C::Obj) -> Option<String> {
    let found = describe(s, document, || None).ok()?;
    Some(found.map_or_else(|| "Document: empty.".to_owned(), |map| map.0))
}

/// Карта документа и что в ней показано; `chosen` — слова о выделении.
fn describe<C: Com>(
    s: &Session<'_, C>,
    document: &C::Obj,
    chosen: impl FnOnce() -> Option<String>,
) -> Res<Option<(String, Vec<Known>)>> {
    let pars = paragraphs(s, document)?;
    let tables = tables(s, document, &pars)?;
    if tables.is_empty() && pars.iter().all(|p| p.body.trim().is_empty()) {
        return Ok(None);
    }
    let words: usize = pars.iter().map(|p| p.body.split_whitespace().count()).sum();
    let mut out = format!("Document: {} paragraphs, {words} words.", pars.len());
    let content = s.obj(document, "Content", &[])?;
    let same = Uniform {
        size: size_of(s, &content),
        bold: bold_of(s, &content),
        align: align_of(s, &content),
    };
    if let Some(size) = same.size {
        let _ = write!(out, " Font size {size} everywhere.");
    }
    let none = |name| -> Res<bool> { Ok(s.number(&s.obj(document, name, &[])?, "Count")? < 1.0) };
    if none("InlineShapes").is_ok_and(|none| none) && none("Shapes").is_ok_and(|none| none) {
        let _ = write!(out, " {NO_PICTURES}");
    }
    if let Some(chosen) = chosen() {
        let _ = write!(out, " {chosen}");
    }
    out.push('\n');
    let mut lines: Vec<Known> = pars
        .iter()
        .map(|p| Known {
            print: print(&p.body),
            seen: false,
            table: 0,
        })
        .collect();
    for (number, table) in (1..).zip(&tables) {
        let from = table.first.saturating_sub(1);
        for line in lines.iter_mut().skip(from).take(table.count) {
            line.table = number;
        }
    }
    let mut at = 0;
    let mut listed = 0;
    while at < pars.len() {
        if out.len() > MAX_CHARS || listed >= MAX_LISTED {
            let _ = writeln!(out, "(paragraphs {}-{} are not listed)", at + 1, pars.len());
            break;
        }
        listed += 1;
        if let Some(table) = lines[at].table.checked_sub(1).map(|t| &tables[t]) {
            let end = (at + table.count.max(1)).min(pars.len());
            let head = (at + 1, end, lines[at].table);
            rows(&mut out, &pars[at..end], &mut lines[at..end], head, table);
            at = end;
            continue;
        }
        let (text, cut) = shown(&pars[at].body);
        let _ = write!(out, "{}", at + 1);
        if text.trim().is_empty() && !holds_object(&pars[at].body) {
            out.push_str(" empty\n");
        } else {
            out.push_str(&look(s, document, at + 1, &same));
            let _ = write!(out, " {text:?}");
            if holds_object(&pars[at].body) {
                out.push_str(" + picture, note or break");
            }
            if cut {
                out.push_str(" CUT");
            }
            out.push('\n');
        }
        lines[at].seen = !cut;
        at += 1;
    }
    Ok(Some((out, lines)))
}

/// Таблица: у каждого абзаца ячейки свой номер, им ячейка и правится.
fn rows(
    out: &mut String,
    pars: &[Par],
    lines: &mut [Known],
    (from, to, number): (usize, usize, usize),
    table: &Table,
) {
    let _ = write!(out, "{from}-{to} TABLE {number}");
    if table.columns > 0 {
        let _ = write!(out, ", {} rows x {} columns", table.rows, table.columns);
    }
    let mut cell = 0;
    let mut first = true;
    for (i, (par, line)) in pars.iter().zip(lines).enumerate() {
        let row_end = table.columns > 0 && cell % (table.columns + 1) == table.columns;
        if !row_end {
            if out.len() > MAX_CHARS {
                out.push_str("\n  (the rest is not listed)");
                break;
            }
            let (text, cut) = shown(&par.body);
            let lead = if first { "\n  " } else { " | " };
            let _ = write!(out, "{lead}{} {text:?}", from + i);
            if cut {
                out.push_str(" CUT");
            }
            line.seen = !cut;
        }
        first = row_end;
        cell += usize::from(par.cell_end);
    }
    out.push('\n');
}
