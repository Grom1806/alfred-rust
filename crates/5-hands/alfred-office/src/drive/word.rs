//! Word: новое дописывается в конец, обычная просьба вставляет таблицу у курсора, а готовые
//! абзацы правятся только по карте ([`super::word_edit`]).

use super::word_edit::{Editor, restart_numbers};
use super::word_map::Pin;
use super::{Com, ComError, Document, Res, Session, Val, chart_type, fill_chart, rgb};
use crate::contrast;
use crate::ops::{Align, Op, ParaStyle, Table};

/// Встроенные стили по номерам: названия зависят от языка Office.
const NORMAL: i32 = -1;
const HEADING_1: i32 = -2;
const BULLET: i32 = -49;
const NUMBER: i32 = -50;
/// Пункты на месте, а начать счёт заново Word не дал.
pub const NUMBERING: &str = "номера нового списка продолжают прежний";
const TITLE: i32 = -63;
const SUBTITLE: i32 = -75;
const QUOTE: i32 = -181;
/// Пунктов в сантиметре.
pub(super) const CM: f64 = 28.35;

pub(super) const fn style_id(style: ParaStyle) -> i32 {
    match style {
        ParaStyle::Normal => NORMAL,
        ParaStyle::Title => TITLE,
        ParaStyle::Subtitle => SUBTITLE,
        ParaStyle::Quote => QUOTE,
        ParaStyle::Heading1 => HEADING_1,
        ParaStyle::Heading2 => HEADING_1 - 1,
        ParaStyle::Heading3 => HEADING_1 - 2,
        ParaStyle::Bullet => BULLET,
        ParaStyle::Number => NUMBER,
    }
}

/// Оформление одного абзаца поверх стиля.
#[derive(Default)]
struct Look {
    justify: bool,
    bold: bool,
    italic: bool,
    size: Option<f64>,
    color: Option<String>,
}

pub(super) struct Writer<O> {
    document: O,
    /// Документ был пуст: можно менять стили и поля.
    fresh: bool,
    /// Хозяин прямо просил менять и его документ.
    change_owner: bool,
    toc: Option<O>,
    /// Точка у курсора для таблицы; `None` — конец документа.
    at: Option<O>,
    /// Прошлый абзац оформлен вручную: пустой абзац после него это унаследует.
    styled: std::cell::Cell<bool>,
    /// Место в конце уже приготовлено.
    begun: bool,
    /// Правка по карте; `None` — карты не было.
    edit: Option<Editor<O>>,
    /// Операции, пропущенные ради документа хозяина.
    pub(super) skipped: usize,
    /// Что вышло не целиком.
    pub(super) note: Option<&'static str>,
}

/// Точка у курсора: копия выделения, свёрнутая к его концу, чтобы ничего не заменить. В
/// таблице, колонтитуле и на выделении рамок или столбцов — отказ.
pub(super) fn cursor<C: Com>(s: &Session<'_, C>, application: &C::Obj) -> Res<C::Obj> {
    let selection = s.obj(application, "Selection", &[])?;
    // wdWithInTable = 12, wdMainTextStory = 1, wdSelectionIP = 1, wdSelectionNormal = 2.
    let in_table = s.call(&selection, "Information", &[Val::Int(12)])?;
    let story = s.number(&selection, "StoryType")?;
    let kind = s.number(&selection, "Type")?;
    let plain = (story - 1.0).abs() < 0.5 && (0.5..2.5).contains(&kind);
    if !matches!(in_table, Val::Bool(false)) || !plain {
        return Err(ComError::Failed(
            "курсор там, где таблицу не вставить".to_owned(),
        ));
    }
    let range = s.obj(&selection, "Range", &[])?;
    // wdCollapseEnd = 0.
    s.call(&range, "Collapse", &[Val::Int(0)])?;
    Ok(range)
}

impl<O: Clone> Writer<O> {
    pub(super) fn new<C: Com<Obj = O>>(
        s: &Session<'_, C>,
        doc: &Document<O>,
        in_place: bool,
        change_owner: bool,
        pin: Option<&Pin>,
    ) -> Res<Self> {
        let at = if in_place {
            Some(cursor(s, &doc.app)?)
        } else {
            None
        };
        // Без карты только длина: текст хозяина не читаем.
        let fresh = at.is_none()
            && (doc.created || s.number(&s.obj(&doc.document, "Content", &[])?, "End")? <= 1.0);
        let edit = pin
            .map(|pin| Editor::new(s, &doc.document, pin))
            .transpose()?;
        Ok(Self {
            document: doc.document.clone(),
            fresh,
            change_owner,
            toc: None,
            begun: fresh || at.is_some(),
            at,
            styled: std::cell::Cell::new(false),
            edit,
            skipped: 0,
            note: None,
        })
    }

    /// Работа идёт по карте открытого документа.
    pub(super) const fn sees(&self) -> bool {
        self.edit.is_some()
    }

    /// Перед первым дописыванием: свой пустой абзац в конце, без вида соседа.
    fn begin<C: Com<Obj = O>>(&mut self, s: &Session<'_, C>) -> Res<()> {
        if self.begun {
            return Ok(());
        }
        if !self.edit.as_mut().is_some_and(|e| e.ends_empty(s)) {
            self.end(s)?;
        }
        self.begun = true;
        self.styled.set(true);
        Ok(())
    }

    /// Пустой абзац в конце документа.
    fn last<C: Com<Obj = O>>(&self, s: &Session<'_, C>) -> Res<O> {
        s.path(&self.document, &["Paragraphs", "Last", "Range"])
    }

    fn end<C: Com<Obj = O>>(&self, s: &Session<'_, C>) -> Res<()> {
        let content = s.obj(&self.document, "Content", &[])?;
        s.call(&content, "InsertParagraphAfter", &[]).map(|_| ())
    }

    fn block<C: Com<Obj = O>>(
        &self,
        s: &Session<'_, C>,
        text: &str,
        style: i32,
        align: Option<Align>,
    ) -> Res<()> {
        self.block_with(s, text, style, align, &Look::default())
    }

    fn block_with<C: Com<Obj = O>>(
        &self,
        s: &Session<'_, C>,
        text: &str,
        style: i32,
        align: Option<Align>,
        look: &Look,
    ) -> Res<()> {
        let range = self.last(s)?;
        if self.styled.replace(false) {
            s.call(&s.obj(&range, "Font", &[])?, "Reset", &[])?;
            s.call(&s.obj(&range, "ParagraphFormat", &[])?, "Reset", &[])?;
        }
        s.call(
            &range,
            "InsertBefore",
            &[Val::Str(text.replace('\n', "\u{b}"))],
        )?;
        s.put(&range, "Style", Val::Int(style))?;
        // wdAlignParagraphJustify = 3.
        let value = match align {
            _ if look.justify => Some(3),
            Some(Align::Center) => Some(1),
            Some(Align::Right) => Some(2),
            Some(_) => Some(0),
            None => None,
        };
        if let Some(value) = value {
            s.set(&range, &["ParagraphFormat"], "Alignment", Val::Int(value))?;
        }
        if look.bold {
            s.set(&range, &["Font"], "Bold", Val::Int(-1))?;
        }
        if look.italic {
            s.set(&range, &["Font"], "Italic", Val::Int(-1))?;
        }
        if let Some(size) = look.size {
            s.set(&range, &["Font"], "Size", Val::Num(size))?;
        }
        if let Some(color) = &look.color {
            s.set(&range, &["Font"], "Color", Val::Int(rgb(color)))?;
        }
        self.styled.set(
            look.bold
                || look.italic
                || look.size.is_some()
                || look.color.is_some()
                || value.is_some(),
        );
        self.end(s)
    }

    fn table<C: Com<Obj = O>>(&self, s: &Session<'_, C>, spec: &Table) -> Res<()> {
        let range = if let Some(at) = &self.at {
            // Стиль абзаца под курсором хозяйский: не трогаем.
            at.clone()
        } else {
            let range = self.last(s)?;
            s.put(&range, "Style", Val::Int(NORMAL))?;
            range
        };
        let rows = i32::try_from(spec.data.len()).unwrap_or(1);
        let cols = i32::try_from(spec.data.first().map_or(1, Vec::len)).unwrap_or(1);
        let tables = s.obj(&self.document, "Tables", &[])?;
        let table = s.obj(
            &tables,
            "Add",
            &[Val::Obj(range), Val::Int(rows), Val::Int(cols)],
        )?;
        s.set(&table, &["Borders"], "Enable", Val::Int(1))?;
        for (r, row) in (1..).zip(&spec.data) {
            for (c, text) in (1..).zip(row) {
                if text.is_empty() {
                    continue;
                }
                let cell = s.obj(&table, "Cell", &[Val::Int(r), Val::Int(c)])?;
                s.set(&cell, &["Range"], "Text", Val::Str(text.clone()))?;
            }
        }
        // Пустой таблице шапку не назначаем: её не просили.
        if spec.header_fill.is_none() && spec.data.iter().flatten().all(String::is_empty) {
            return Ok(());
        }
        let header = s.item(&table, "Rows", 1)?;
        s.put(&header, "HeadingFormat", Val::Int(-1))?;
        s.set(&header, &["Range", "Font"], "Bold", Val::Int(-1))?;
        let color = spec.header_fill.as_deref().unwrap_or("#D9E2F3");
        let ink = contrast::swap(contrast::ink(&[contrast::parse(color)]));
        s.set(
            &header,
            &["Range", "Font"],
            "Color",
            Val::Int(ink.cast_signed()),
        )?;
        s.set(
            &header,
            &["Shading"],
            "BackgroundPatternColor",
            Val::Int(rgb(color)),
        )
    }

    /// Правка готовых абзацев по карте.
    fn change<C: Com<Obj = O>>(&mut self, s: &Session<'_, C>, op: &Op) -> Res<()> {
        let Some(edit) = &mut self.edit else {
            return Err(ComError::Failed("открытого документа не видно".to_owned()));
        };
        match op {
            Op::EditParagraph(e) => edit.edit(s, e),
            Op::InsertParagraphs(i) => {
                if !edit.insert(s, i)? {
                    self.note = Some(NUMBERING);
                }
                Ok(())
            }
            Op::DeleteParagraphs { n, to } => edit.delete(s, *n, *to),
            Op::MoveParagraphs { n, to, after } => edit.relocate(s, (*n, *to), *after),
            Op::ReplaceText { find, with } => {
                if edit.replace(s, find, with)? > 0 {
                    self.note = Some("слово осталось там, где ссылки или поля");
                }
                Ok(())
            }
            _ => Err(ComError::Failed("не для Word".to_owned())),
        }
    }

    pub(super) fn apply<C: Com<Obj = O>>(&mut self, s: &Session<'_, C>, op: &Op) -> Res<()> {
        if op.edits_paragraphs() {
            return self.change(s, op);
        }
        if !matches!(
            op,
            Op::Styles { .. } | Op::PageSetup { .. } | Op::PageNumbers {}
        ) {
            self.begin(s)?;
            if let Some(edit) = &mut self.edit {
                edit.grown = true;
            }
        } else if !self.fresh && !self.change_owner {
            // Перекрасило бы и текст хозяина, а колонтитулы его.
            self.skipped += 1;
            return Ok(());
        }
        match op {
            Op::Heading { level, text } => {
                self.block(s, text, HEADING_1 - (i32::from(*level) - 1), None)
            }
            Op::Paragraph {
                text,
                style,
                align,
                justify,
                bold,
                italic,
                size,
                color,
            } => {
                let look = Look {
                    justify: *justify,
                    bold: *bold,
                    italic: *italic,
                    size: *size,
                    color: color.clone(),
                };
                self.block_with(s, text, style_id(*style), *align, &look)
            }
            Op::Bullets { items, numbered } => {
                let style = if *numbered { NUMBER } else { BULLET };
                #[allow(clippy::cast_possible_truncation)]
                let start = |range: &O| s.number(range, "Start").map(|n| n as i32);
                // Число, а не кусок: кусок растёт вместе с набранным.
                let from = if *numbered { start(&self.last(s)?)? } else { 0 };
                items
                    .iter()
                    .try_for_each(|item| self.block(s, item, style, None))?;
                let range = self.last(s)?;
                s.put(&range, "Style", Val::Int(NORMAL))?;
                if !*numbered {
                    return Ok(());
                }
                let piece = |a, z| s.obj(&self.document, "Range", &[Val::Int(a), Val::Int(z)]);
                let above = (from > 0).then(|| piece(from - 1, from)).transpose()?;
                let items = piece(from, start(&self.last(s)?)?)?;
                if !restart_numbers(s, &self.document, above.as_ref(), &items) {
                    self.note = Some(NUMBERING);
                }
                Ok(())
            }
            Op::Table(spec) => self.table(s, spec),
            Op::Chart(spec) => {
                let range = self.last(s)?;
                s.put(&range, "Style", Val::Int(NORMAL))?;
                let inline = s.obj(&self.document, "InlineShapes", &[])?;
                let kind = Val::Int(chart_type(spec.kind));
                let shape = s.obj(&inline, "AddChart2", &[Val::Int(-1), kind, Val::Obj(range)])?;
                let chart = s.obj(&shape, "Chart", &[])?;
                fill_chart(s, &chart, spec)?;
                self.end(s)
            }
            Op::Styles {
                font,
                size,
                heading_color,
            } => {
                let styles = s.obj(&self.document, "Styles", &[])?;
                for id in [NORMAL, HEADING_1, HEADING_1 - 1, HEADING_1 - 2, TITLE] {
                    let style = s.obj(&styles, "Item", &[Val::Int(id)])?;
                    let face = s.obj(&style, "Font", &[])?;
                    if let Some(name) = font {
                        s.put(&face, "Name", Val::Str(name.clone()))?;
                    }
                    if id == NORMAL {
                        if let Some(size) = size {
                            s.put(&face, "Size", Val::Num(*size))?;
                        }
                    } else if let Some(color) = heading_color
                        // Слишком бледный заголовок на белой странице оставляем как был.
                        && contrast::worst(contrast::parse(color), &[0x00FF_FFFF])
                            >= contrast::LARGE_TEXT
                    {
                        s.put(&face, "Color", Val::Int(rgb(color)))?;
                    }
                }
                Ok(())
            }
            Op::PageSetup {
                margin_cm,
                landscape,
            } => {
                let page = s.obj(&self.document, "PageSetup", &[])?;
                s.put(&page, "Orientation", Val::Int(i32::from(*landscape)))?;
                if let Some(margin) = margin_cm {
                    for side in ["TopMargin", "BottomMargin", "LeftMargin", "RightMargin"] {
                        s.put(&page, side, Val::Num(margin * CM))?;
                    }
                }
                Ok(())
            }
            Op::Toc {} => {
                let range = self.last(s)?;
                s.put(&range, "Style", Val::Int(NORMAL))?;
                let tocs = s.obj(&self.document, "TablesOfContents", &[])?;
                self.toc = Some(s.obj(
                    &tocs,
                    "Add",
                    &[Val::Obj(range), Val::Bool(true), Val::Int(1), Val::Int(3)],
                )?);
                self.end(s)
            }
            Op::PageBreak {} => {
                let range = self.last(s)?;
                // wdCollapseStart = 1, wdPageBreak = 7.
                s.call(&range, "Collapse", &[Val::Int(1)])?;
                s.call(&range, "InsertBreak", &[Val::Int(7)]).map(|_| ())
            }
            Op::PageNumbers {} => {
                // wdHeaderFooterPrimary = 1, wdAlignPageNumberCenter = 1.
                let footer = s.path(&self.document, &["Sections"])?;
                let footer = s.obj(&footer, "Item", &[Val::Int(1)])?;
                let footer = s.item(&footer, "Footers", 1)?;
                let numbers = s.obj(&footer, "PageNumbers", &[])?;
                // Номера уже стоят: второй набор лёг бы поверх.
                if s.number(&numbers, "Count").is_ok_and(|n| n >= 1.0) {
                    return Ok(());
                }
                s.call(&numbers, "Add", &[Val::Int(1), Val::Bool(true)])
                    .map(|_| ())
            }
            _ => Err(ComError::Failed("не для Word".to_owned())),
        }
    }

    /// Оглавление собирается, когда заголовки уже на месте.
    pub(super) fn finish<C: Com<Obj = O>>(&self, s: &Session<'_, C>) {
        if let Some(toc) = &self.toc {
            let _ = s.call(toc, "Update", &[]);
        }
    }
}
