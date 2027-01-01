//! Карта открытой презентации для мозга: слайды по номерам, фигуры с постоянным номером, рамкой
//! и текстом, цвета темы, текущий слайд и выделение. Только чтение, программа не запускается.
//! Карта уходит мозгу вместе с просьбой хозяина и никуда не записывается.

use std::fmt::Write as _;
use std::sync::{Mutex, PoisonError};

use super::excel_backup::{self, find_book};
use super::{Com, Res, Session, Val};
use crate::contrast;
use crate::ops::App;

/// Больше в карту не идёт: дальше мозгу только названия не дать.
const MAX_CHARS: usize = 14_000;
const MAX_SLIDES: i32 = 40;
const MAX_SHAPES: i32 = 40;
const MAX_CELLS: i32 = 60;
const MAX_TEXT: usize = 160;

/// Карта и то, что по ней названо: задание по карте идёт только в ту же презентацию.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeckMap {
    /// Описание для мозга.
    pub text: String,
    /// Номер для [`super::Options::deck`].
    pub pin: u64,
}

/// Какую презентацию и какие слайды (по порядку) назвала последняя карта.
#[derive(Debug, Clone)]
pub(super) struct Pin {
    pub(super) name: String,
    pub(super) slides: Vec<i32>,
}

static PIN: Mutex<(u64, Option<Pin>)> = Mutex::new((0, None));

fn remember(pin: Pin) -> u64 {
    let mut kept = PIN.lock().unwrap_or_else(PoisonError::into_inner);
    kept.0 += 1;
    kept.1 = Some(pin);
    kept.0
}

pub(super) fn pinned(id: u64) -> Option<Pin> {
    let kept = PIN.lock().unwrap_or_else(PoisonError::into_inner);
    kept.1.clone().filter(|_| kept.0 == id)
}

/// Открытая презентация с этим полным именем.
pub(super) fn open_named<C: Com>(
    s: &Session<'_, C>,
    application: &C::Obj,
    name: &str,
) -> Option<C::Obj> {
    let decks = s.obj(application, "Presentations", &[]).ok()?;
    find_book(s, &decks, name)
}

fn count<C: Com>(s: &Session<'_, C>, collection: &C::Obj) -> i32 {
    #[allow(clippy::cast_possible_truncation)]
    s.number(collection, "Count").map_or(0, |n| n as i32)
}

/// `BGR` программы → `#RRGGBB`.
fn hex(bgr: f64) -> String {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let color = contrast::swap(bgr.max(0.0) as u32);
    format!("#{color:06X}")
}

fn words<C: Com>(s: &Session<'_, C>, shape: &C::Obj) -> Option<String> {
    let range = s.path(shape, &["TextFrame", "TextRange"]).ok()?;
    let text = s.text(&range, "Text").ok()?;
    let text = text.trim().replace(['\r', '\n', '\u{b}'], " / ");
    if text.is_empty() {
        return None;
    }
    let mut short: String = text.chars().take(MAX_TEXT).collect();
    if short.len() < text.len() {
        short.push('…');
    }
    Some(short)
}

fn look<C: Com>(s: &Session<'_, C>, shape: &C::Obj, line: &mut String) {
    let Some(text) = words(s, shape) else { return };
    let font = s.path(shape, &["TextFrame", "TextRange", "Font"]);
    if let Ok(font) = &font {
        if let Ok(size) = s.number(font, "Size")
            && size > 0.0
        {
            let _ = write!(line, " size {size:.0}");
        }
        if let Ok(color) = s.obj(font, "Color", &[])
            && let Ok(color) = s.number(&color, "RGB")
        {
            let _ = write!(line, " color {}", hex(color));
        }
    }
    let _ = write!(line, " text {text:?}");
}

fn is_true<C: Com>(s: &Session<'_, C>, obj: &C::Obj, name: &str) -> bool {
    matches!(s.call(obj, name, &[]), Ok(Val::Int(-1) | Val::Bool(true)))
}

/// Что сверке видно только отсюда: пустое место под текст и текст, не влезший в рамку.
fn faults<C: Com>(s: &Session<'_, C>, shape: &C::Obj, line: &mut String) {
    let read = s
        .path(shape, &["TextFrame", "TextRange"])
        .and_then(|range| s.text(&range, "Text"));
    // Не прочиталось — это не «пусто».
    let Ok(text) = read else { return };
    if text.trim().is_empty() {
        // msoPlaceholder = 14.
        if s.number(shape, "Type")
            .is_ok_and(|t| (t - 14.0).abs() < 0.5)
        {
            line.push_str(" EMPTY placeholder");
        }
        return;
    }
    let needed = s
        .path(shape, &["TextFrame", "TextRange"])
        .and_then(|range| s.number(&range, "BoundHeight"));
    if let (Ok(needed), Ok(height)) = (needed, s.number(shape, "Height"))
        && needed > height + 4.0
    {
        line.push_str(" OVERFLOW");
    }
}

fn shape<C: Com>(
    s: &Session<'_, C>,
    shape: &C::Obj,
    scale: (f64, f64),
    out: &mut String,
) -> Res<()> {
    let id = s.number(shape, "Id")?;
    let mut line = format!("  shape {id:.0}");
    if let Ok(name) = s.text(shape, "Name") {
        let _ = write!(line, " {:?}", name.chars().take(30).collect::<String>());
    }
    for (label, name, per) in [
        ("x", "Left", scale.0),
        ("y", "Top", scale.1),
        ("w", "Width", scale.0),
        ("h", "Height", scale.1),
    ] {
        let _ = write!(line, " {label} {:.0}", s.number(shape, name)? / per);
    }
    if let Ok(fill) = s.path(shape, &["Fill"])
        && is_true(s, &fill, "Visible")
        && let Ok(color) = s.obj(&fill, "ForeColor", &[])
        && let Ok(color) = s.number(&color, "RGB")
    {
        let _ = write!(line, " fill {}", hex(color));
    }
    if is_true(s, shape, "HasTextFrame") {
        look(s, shape, &mut line);
        faults(s, shape, &mut line);
    }
    if is_true(s, shape, "HasChart") {
        line.push_str(" [chart]");
    }
    if is_true(s, shape, "HasTable") {
        let table = s.obj(shape, "Table", &[])?;
        let rows = count(s, &s.obj(&table, "Rows", &[])?);
        let columns = count(s, &s.obj(&table, "Columns", &[])?);
        let _ = write!(line, " [table {rows}x{columns}]");
        let mut left = MAX_CELLS;
        for r in 1..=rows {
            line.push_str("\n    ");
            for c in 1..=columns {
                if left == 0 {
                    break;
                }
                left -= 1;
                let cell = s.obj(&table, "Cell", &[Val::Int(r), Val::Int(c)])?;
                let text = words(s, &s.obj(&cell, "Shape", &[])?).unwrap_or_default();
                let _ = write!(line, "r{r}c{c} {text:?}; ");
            }
        }
    }
    out.push_str(&line);
    out.push('\n');
    Ok(())
}

/// Выделенные фигуры; без выделения или окна — пусто.
fn selected<C: Com>(s: &Session<'_, C>, application: &C::Obj) -> Vec<String> {
    let Ok(range) = s.path(application, &["ActiveWindow", "Selection", "ShapeRange"]) else {
        return Vec::new();
    };
    (1..=count(s, &range).min(20))
        .filter_map(|i| {
            let shape = s.obj(&range, "Item", &[Val::Int(i)]).ok()?;
            s.number(&shape, "Id").ok().map(|id| format!("{id:.0}"))
        })
        .collect()
}

/// Карта активной презентации, а с `last_job` — той, над которой было прошлое дело, где бы
/// хозяин ни был. `None` — нечего описывать: программа не открыта, презентации или слайдов нет.
///
/// # Errors
/// Программа есть, но не читается.
pub fn deck_map<C: Com>(com: &C, last_job: bool) -> Result<Option<DeckMap>, crate::ComError> {
    let s = Session { com };
    let Ok(application) = com.attach(App::PowerPoint.prog_id()) else {
        return Ok(None);
    };
    let document = if last_job {
        excel_backup::deck().and_then(|built| open_named(&s, &application, built.name()))
    } else {
        s.obj(&application, "ActivePresentation", &[]).ok()
    };
    let Some(document) = document else {
        return Ok(None);
    };
    let name = s.text(&document, "FullName")?;
    let slides = s.obj(&document, "Slides", &[])?;
    let total = count(&s, &slides);
    if total < 1 {
        return Ok(None);
    }
    let page = s.obj(&document, "PageSetup", &[])?;
    let scale = (
        s.number(&page, "SlideWidth")? / 960.0,
        s.number(&page, "SlideHeight")? / 540.0,
    );
    let mut out = format!("Slides: {total}; the slide is 960x540.");
    if let Ok(slide) = s.path(&application, &["ActiveWindow", "View", "Slide"])
        && let Ok(index) = s.number(&slide, "SlideIndex")
    {
        let _ = write!(out, " Current slide: {index:.0}.");
    }
    let chosen = selected(&s, &application);
    if !chosen.is_empty() {
        let _ = write!(out, " Selected shapes: {}.", chosen.join(", "));
    }
    if let Ok(scheme) = s.path(&document, &["SlideMaster", "Theme", "ThemeColorScheme"]) {
        // msoThemeDark1 = 1, Light1 = 2, Accent1 = 5.
        let colors: Vec<String> = [1, 2, 5, 6, 7]
            .iter()
            .filter_map(|i| {
                let one = s.obj(&scheme, "Colors", &[Val::Int(*i)]).ok()?;
                s.number(&one, "RGB").ok().map(hex)
            })
            .collect();
        if !colors.is_empty() {
            let _ = write!(out, " Theme colors: {}.", colors.join(" "));
        }
    }
    out.push('\n');
    let mut ids = Vec::new();
    for i in 1..=total.min(500) {
        let slide = s.obj(&slides, "Item", &[Val::Int(i)])?;
        #[allow(clippy::cast_possible_truncation)]
        ids.push(s.number(&slide, "SlideID")? as i32);
    }
    for i in 1..=total.min(MAX_SLIDES) {
        if out.len() > MAX_CHARS {
            let _ = writeln!(out, "(slides from {i} on are not listed)");
            break;
        }
        let slide = s.obj(&slides, "Item", &[Val::Int(i)])?;
        let _ = write!(out, "Slide {i}");
        if let Ok(color) = s
            .path(&slide, &["Background", "Fill", "ForeColor"])
            .and_then(|c| s.number(&c, "RGB"))
        {
            let _ = write!(out, " background {}", hex(color));
        }
        out.push('\n');
        let shapes = s.obj(&slide, "Shapes", &[])?;
        for n in 1..=count(&s, &shapes).min(MAX_SHAPES) {
            let one = s.obj(&shapes, "Item", &[Val::Int(n)])?;
            // Одна странная фигура не лишает мозг всей карты.
            let _ = shape(&s, &one, scale, &mut out);
        }
    }
    let pin = remember(Pin { name, slides: ids });
    Ok(Some(DeckMap { text: out, pin }))
}
