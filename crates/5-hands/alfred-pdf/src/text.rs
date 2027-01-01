//! Текст страницы в том порядке, в каком его рисует документ.
//!
//! В PDF нет ни слов, ни строк: есть куски букв и места, куда они ставятся. Пробел и конец
//! строки видны только по расстоянию, поэтому считается ширина каждого куска: слово, набранное
//! в два приёма, не разрывается, а соседние ячейки таблицы не слипаются.

use std::collections::BTreeMap;

use lopdf::content::Content;
use lopdf::{Dictionary, Document, Encoding, Object, ObjectId};

use crate::{MAX_STREAM, Paper, PdfError, Unit, book};

/// Больше этого текста из одного документа не берётся: примерно тысяча страниц.
const MAX_CHARS: usize = 3_000_000;
/// Рисунки с текстом вкладываются друг в друга не глубже этого.
const MAX_DEPTH: u8 = 4;

type Matrix = [f32; 6];
const ONE: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// `a`, а потом `b`.
fn after(a: Matrix, b: Matrix) -> Matrix {
    [
        a[0] * b[0] + a[1] * b[2],
        a[0] * b[1] + a[1] * b[3],
        a[2] * b[0] + a[3] * b[2],
        a[2] * b[1] + a[3] * b[3],
        a[4] * b[0] + a[5] * b[2] + b[4],
        a[4] * b[1] + a[5] * b[3] + b[5],
    ]
}

/// Прочитать текст всех страниц.
pub fn read(bytes: &[u8]) -> Result<Paper, PdfError> {
    let doc = book::open(bytes)?;
    let mut out = Paper {
        unit: Unit::Page,
        ..Paper::default()
    };
    let mut left = MAX_CHARS;
    for page in doc.page_iter() {
        if left == 0 || out.parts.len() >= crate::MAX_PAGES {
            out.cut = true;
            break;
        }
        let text = page_text(&doc, page);
        let len = text.chars().count();
        if len > left {
            out.cut = true;
            out.parts.push(text.chars().take(left).collect());
            break;
        }
        left -= len;
        out.parts.push(text);
    }
    if out.parts.is_empty() {
        return Err(PdfError::Broken);
    }
    Ok(out)
}

fn page_text(doc: &Document, page: ObjectId) -> String {
    let Ok(content) = doc.get_page_content_with_limit(page, MAX_STREAM) else {
        return String::new();
    };
    let fonts = doc.get_page_fonts(page).unwrap_or_default();
    let mut reader = Reader {
        doc,
        out: String::new(),
        end: None,
    };
    let forms = book::inherited(doc, page, b"Resources");
    let forms = forms.as_ref().and_then(|r| r.as_dict().ok());
    reader.run(&content, &fonts_of(doc, &fonts), forms, ONE, 0);
    let text = tidy(&reader.out);
    if readable(&text) { text } else { String::new() }
}

/// Лишние пробелы и пустые строки ничего не говорят, а место занимают.
fn tidy(text: &str) -> String {
    let lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    lines.collect::<Vec<_>>().join("\n")
}

/// Шрифт без таблицы букв даёт значки вместо слов: такая страница не прочитана.
fn readable(text: &str) -> bool {
    let odd = |c: &char| {
        matches!(*c, '\u{e000}'..='\u{f8ff}' | '\u{fffd}') || (c.is_control() && *c != '\n')
    };
    let all = text.chars().filter(|c| !c.is_whitespace()).count();
    text.chars().filter(odd).count() * 4 <= all
}

struct Font<'a> {
    encoding: Encoding<'a>,
    /// Код буквы занимает два байта.
    wide: bool,
    widths: BTreeMap<u32, f32>,
    usual: f32,
    /// Ширины букв известны: расстояниям можно верить.
    known: bool,
}

impl Font<'_> {
    fn width(&self, code: u32) -> f32 {
        self.widths.get(&code).copied().unwrap_or(self.usual) / 1000.0
    }

    /// Сколько места займёт кусок и сколько в нём букв и пробелов.
    fn measure(&self, bytes: &[u8]) -> (f32, f32, f32) {
        if self.wide {
            let codes = bytes.as_chunks::<2>().0.iter();
            let count = codes.len();
            let sum = codes
                .map(|c| self.width(u32::from(c[0]) << 8 | u32::from(c[1])))
                .sum();
            return (sum, small(count), 0.0);
        }
        let sum = bytes.iter().map(|b| self.width(u32::from(*b))).sum();
        let spaces = bytes.split(|b| *b == b' ').count().saturating_sub(1);
        (sum, small(bytes.len()), small(spaces))
    }
}

/// Букв в куске немного: точности хватает.
fn small(n: usize) -> f32 {
    f32::from(u16::try_from(n).unwrap_or(u16::MAX))
}

fn number(object: &Object, doc: &Document) -> Option<f32> {
    doc.dereference(object).ok()?.1.as_float().ok()
}

fn fonts_of<'a>(
    doc: &'a Document,
    fonts: &BTreeMap<Vec<u8>, &'a Dictionary>,
) -> BTreeMap<Vec<u8>, Font<'a>> {
    let load = |font: &'a Dictionary| {
        let encoding = font.get_font_encoding_with_limit(doc, MAX_STREAM).ok()?;
        let wide = book::says(font, b"Subtype", b"Type0");
        let mut widths = BTreeMap::new();
        let mut usual = 500.0;
        if wide {
            let list = font.get_deref(b"DescendantFonts", doc).ok();
            let first = list.and_then(|l| l.as_array().ok()?.first());
            let inner = first.and_then(|f| doc.dereference(f).ok()?.1.as_dict().ok());
            if let Some(inner) = inner {
                usual = inner
                    .get(b"DW")
                    .ok()
                    .and_then(|w| number(w, doc))
                    .unwrap_or(1000.0);
                wide_widths(doc, inner, &mut widths);
            }
        } else if let Ok(list) = font.get_deref(b"Widths", doc).and_then(Object::as_array) {
            let first = font.get_deref(b"FirstChar", doc).and_then(Object::as_i64);
            let first = first.ok().and_then(|n| u32::try_from(n).ok()).unwrap_or(0);
            // У шрифта из рисунков ширины в его собственных единицах, их не сравнить.
            if !book::says(font, b"Subtype", b"Type3") {
                let found = list.iter().map(|w| number(w, doc).unwrap_or(0.0));
                widths.extend((first..).zip(found));
            }
        }
        Some(Font {
            encoding,
            wide,
            known: !widths.is_empty() || wide,
            widths,
            usual,
        })
    };
    let one = |(name, font): (&Vec<u8>, &&'a Dictionary)| Some((name.clone(), load(font)?));
    fonts.iter().filter_map(one).collect()
}

/// `W [ код [ширины] | от до ширина ]`.
fn wide_widths(doc: &Document, font: &Dictionary, widths: &mut BTreeMap<u32, f32>) {
    let Ok(list) = font.get_deref(b"W", doc).and_then(Object::as_array) else {
        return;
    };
    let code = |o: &Object| o.as_i64().ok().and_then(|n| u16::try_from(n).ok());
    let mut rest = list.iter();
    while let Some(first) = rest.next().and_then(code) {
        let Some(next) = rest.next().and_then(|o| Some(doc.dereference(o).ok()?.1)) else {
            return;
        };
        if let Ok(each) = next.as_array() {
            let found = each.iter().map(|w| number(w, doc).unwrap_or(0.0));
            widths.extend((u32::from(first)..).zip(found));
        } else {
            let to = code(next);
            let (Some(to), Some(w)) = (to, rest.next().and_then(|w| number(w, doc))) else {
                return;
            };
            widths.extend((first..=to).map(|c| (u32::from(c), w)));
        }
    }
}

/// Где кончился прошлый кусок текста на странице и какого он был роста.
#[derive(Clone, Copy)]
struct End {
    x: f32,
    y: f32,
    /// Куда идёт строка: повёрнутый текст читается вдоль своей строки.
    along: (f32, f32),
    size: f32,
}

struct Reader<'a> {
    doc: &'a Document,
    out: String,
    end: Option<End>,
}

/// Что меняют `q` и `Q`.
#[derive(Clone)]
struct State {
    ctm: Matrix,
    font: Vec<u8>,
    size: f32,
    letter: f32,
    word: f32,
    stretch: f32,
    leading: f32,
}

impl Reader<'_> {
    fn run(
        &mut self,
        content: &[u8],
        fonts: &BTreeMap<Vec<u8>, Font<'_>>,
        resources: Option<&Dictionary>,
        ctm: Matrix,
        depth: u8,
    ) {
        let mut s = State {
            ctm,
            font: Vec::new(),
            size: 1.0,
            letter: 0.0,
            word: 0.0,
            stretch: 1.0,
            leading: 0.0,
        };
        let mut saved = Vec::new();
        let (mut line, mut at) = (ONE, ONE);
        for op in Content::decode_iter(content) {
            // Дальше страница испорчена: остаётся то, что успели прочитать.
            let Ok(op) = op else { break };
            let args: Vec<f32> = op
                .operands
                .iter()
                .map(|o| o.as_float().unwrap_or(0.0))
                .collect();
            let arg = |n: usize| args.get(n).copied().unwrap_or(0.0);
            let matrix = || <Matrix>::try_from(args.as_slice()).unwrap_or(ONE);
            let mut next_line = |x: f32, y: f32| {
                line = after([1.0, 0.0, 0.0, 1.0, x, y], line);
                line
            };
            match op.operator.as_str() {
                "q" if saved.len() < 256 => saved.push(s.clone()),
                "Q" => s = saved.pop().unwrap_or(s),
                "cm" => s.ctm = after(matrix(), s.ctm),
                "BT" => (line, at) = (ONE, ONE),
                "Tf" => {
                    if let Some(name) = op.operands.first().and_then(|o| o.as_name().ok()) {
                        s.font = name.to_vec();
                    }
                    s.size = arg(1);
                }
                "Tc" => s.letter = arg(0),
                "Tw" => s.word = arg(0),
                "Tz" => s.stretch = arg(0) / 100.0,
                "TL" => s.leading = arg(0),
                "Td" => at = next_line(arg(0), arg(1)),
                "TD" => {
                    s.leading = -arg(1);
                    at = next_line(arg(0), arg(1));
                }
                "T*" => at = next_line(0.0, -s.leading),
                "Tm" => (line, at) = (matrix(), matrix()),
                "Tj" => self.show(&op.operands, &s, fonts, &mut at),
                "TJ" => {
                    if let Some(Object::Array(parts)) = op.operands.first() {
                        self.show(parts, &s, fonts, &mut at);
                    }
                }
                "'" => {
                    at = next_line(0.0, -s.leading);
                    self.show(&op.operands, &s, fonts, &mut at);
                }
                "\"" => {
                    (s.word, s.letter) = (arg(0), arg(1));
                    at = next_line(0.0, -s.leading);
                    self.show(op.operands.get(2..).unwrap_or_default(), &s, fonts, &mut at);
                }
                "Do" if depth < MAX_DEPTH => {
                    let name = op.operands.first().and_then(|o| o.as_name().ok());
                    if let (Some(name), Some(resources)) = (name, resources) {
                        self.form(name, resources, fonts, s.ctm, depth);
                    }
                }
                _ => {}
            }
        }
    }

    /// Вложенный рисунок со своим текстом.
    fn form(
        &mut self,
        name: &[u8],
        resources: &Dictionary,
        fonts: &BTreeMap<Vec<u8>, Font<'_>>,
        ctm: Matrix,
        depth: u8,
    ) {
        let doc = self.doc;
        let found = resources
            .get_deref(b"XObject", doc)
            .and_then(Object::as_dict)
            .and_then(|all| all.get_deref(name, doc))
            .and_then(Object::as_stream);
        let Ok(form) = found else { return };
        if !book::says(&form.dict, b"Subtype", b"Form") {
            return;
        }
        let Ok(content) = form.get_plain_content_with_limit(MAX_STREAM) else {
            return;
        };
        let own = form
            .dict
            .get_deref(b"Resources", doc)
            .and_then(Object::as_dict)
            .ok();
        let matrix = form.dict.get_deref(b"Matrix", doc).ok().and_then(|m| {
            let all = m.as_array().ok()?.iter();
            let all: Option<Vec<f32>> = all.map(|n| number(n, doc)).collect();
            <Matrix>::try_from(all?.as_slice()).ok()
        });
        let ctm = after(matrix.unwrap_or(ONE), ctm);
        let names = own.and_then(|own| own.get_deref(b"Font", doc).ok()?.as_dict().ok());
        match names {
            Some(names) => {
                let each = names.iter().filter_map(|(name, font)| {
                    Some((name.clone(), doc.dereference(font).ok()?.1.as_dict().ok()?))
                });
                let fonts = fonts_of(doc, &each.collect());
                self.run(&content, &fonts, own.or(Some(resources)), ctm, depth + 1);
            }
            None => self.run(&content, fonts, own.or(Some(resources)), ctm, depth + 1),
        }
    }

    fn show(
        &mut self,
        parts: &[Object],
        s: &State,
        fonts: &BTreeMap<Vec<u8>, Font<'_>>,
        at: &mut Matrix,
    ) {
        let Some(font) = fonts.get(&s.font) else {
            return;
        };
        for part in parts {
            let advance = if let Ok(bytes) = part.as_str() {
                let place = after(*at, s.ctm);
                self.gap(place, s.size, font.known);
                let _ = font.encoding.write_to_string(bytes, &mut self.out);
                let (width, letters, spaces) = font.measure(bytes);
                let advance = (width * s.size + letters * s.letter + spaces * s.word) * s.stretch;
                let end = after(after([1.0, 0.0, 0.0, 1.0, advance, 0.0], *at), s.ctm);
                self.end = Some(End {
                    x: end[4],
                    y: end[5],
                    along: direction(place),
                    size: height(place, s.size),
                });
                advance
            } else {
                -part.as_float().unwrap_or(0.0) / 1000.0 * s.size * s.stretch
            };
            *at = after([1.0, 0.0, 0.0, 1.0, advance, 0.0], *at);
        }
    }

    /// Чем отделить новый кусок от прошлого.
    fn gap(&mut self, place: Matrix, size: f32, known: bool) {
        let Some(end) = self.end else { return };
        let (dx, dy) = (place[4] - end.x, place[5] - end.y);
        let (ux, uy) = end.along;
        let (ahead, aside) = (dx * ux + dy * uy, (dx * uy - dy * ux).abs());
        let size = height(place, size).max(end.size).max(0.01);
        let word = if known { 0.18 } else { 0.8 };
        let mark = if aside > size * 0.6 || ahead < -size {
            '\n'
        } else if ahead > size * 1.5 {
            '\t'
        } else if ahead > size * word {
            ' '
        } else {
            return;
        };
        if !self.out.ends_with(char::is_whitespace) {
            self.out.push(mark);
        } else if mark == '\n' && !self.out.ends_with('\n') {
            self.out.push('\n');
        }
    }
}

fn direction(place: Matrix) -> (f32, f32) {
    let len = place[0].hypot(place[1]);
    if len > 0.0 {
        (place[0] / len, place[1] / len)
    } else {
        (1.0, 0.0)
    }
}

fn height(place: Matrix, size: f32) -> f32 {
    place[2].hypot(place[3]) * size.abs()
}
