//! Слайды: только добавленные этим заданием; слайды хозяина не трогаются.

use super::deck_undo::{Change, Snapshot};
use super::verify::Written;
use super::{Com, ComError, Document, HashMap, Obj, Res, Session, Val, rgb};

mod edit;
mod remove;
mod review;
use crate::ops::{Align, Layout, Rect, Text};

mod run;
mod shapes;

/// Сетка, в которой мозг задаёт координаты.
const GRID: (f64, f64) = (960.0, 540.0);
const TRUE: i32 = -1;

/// Строки таблицы: на тёмном слайде и на светлом, через одну.
const DARK_ROWS: [u32; 2] = [0x001E_293B, 0x0027_3449];
const LIGHT_ROWS: [u32; 2] = [0x00FF_FFFF, 0x00F1_F5F9];
const HEADER: u32 = 0x001E_3A8A;

/// Слайд, добавленный заданием.
struct Page<O> {
    slide: O,
    /// Заданный заданием фон; `None` — фон темы, его читаем из документа.
    back: Option<Vec<u32>>,
    /// Закрашенные фигуры по порядку: текст поверх них читается на их цвете.
    filled: Vec<(Rect, u32)>,
}

struct Placed<O> {
    shape: O,
    at: Rect,
}

pub(super) struct Deck<O> {
    app: O,
    document: O,
    /// Новая пустая презентация: тему можно менять.
    fresh: bool,
    scale: (f64, f64),
    slide: Option<O>,
    /// Новый слайд после этого номера; `None` — в конец.
    after: Option<i32>,
    shapes: HashMap<String, Placed<O>>,
    pages: Vec<Page<O>>,
    /// Какой из своих слайдов сейчас текущий.
    at_page: usize,
    written: Vec<Written<O>>,
    charts: Vec<(usize, O)>,
    /// Высота слайда в пунктах.
    height: f64,
    /// Таблица и конец списка текстов её ячеек.
    tables: Vec<(O, usize)>,
    /// Сколько текстов, таблиц и диаграмм уже проверено.
    checked: (usize, usize, usize),
    /// Номер слайда, который ещё не показали.
    unseen: Option<i32>,
    /// Постоянные номера слайдов, что были до задания, по порядку.
    pub(super) originals: Vec<i32>,
    /// Копия презентации, снятая перед правкой готового.
    pub(super) copy: Option<Snapshot>,
    /// Хозяин прямо просил удалить.
    pub(super) may_delete: bool,
    /// Постоянный номер готового слайда, на который сейчас кладём.
    foreign: Option<i32>,
    /// Правки готового: по ним «верни как было».
    pub(super) journal: Vec<Change>,
    /// Сделанные копии слайдов.
    copies: Vec<O>,
}

/// Номер слайда, открытого у хозяина; в режиме без слайда (сортировщик, показ) — `None`.
fn current<C: Com>(s: &Session<'_, C>, application: &C::Obj) -> Option<i32> {
    let slide = s
        .path(application, &["ActiveWindow", "View", "Slide"])
        .ok()?;
    #[allow(clippy::cast_possible_truncation)]
    let index = s.number(&slide, "SlideIndex").ok()? as i32;
    Some(index)
}

impl<O: Clone> Deck<O> {
    pub(super) fn new<C: Com<Obj = O>>(
        s: &Session<'_, C>,
        doc: &Document<O>,
        in_place: bool,
    ) -> Res<Self> {
        let page = s.obj(&doc.document, "PageSetup", &[])?;
        let width = s.number(&page, "SlideWidth")?;
        let height = s.number(&page, "SlideHeight")?;
        let slides = s.obj(&doc.document, "Slides", &[])?;
        Ok(Self {
            app: doc.app.clone(),
            document: doc.document.clone(),
            fresh: doc.created || s.number(&slides, "Count")? < 1.0,
            scale: (width / GRID.0, height / GRID.1),
            slide: None,
            after: in_place.then(|| current(s, &doc.app)).flatten(),
            shapes: HashMap::new(),
            pages: Vec::new(),
            at_page: 0,
            written: Vec::new(),
            charts: Vec::new(),
            height,
            tables: Vec::new(),
            checked: (0, 0, 0),
            unseen: None,
            originals: Vec::new(),
            copy: None,
            may_delete: false,
            foreign: None,
            journal: Vec::new(),
            copies: Vec::new(),
        })
    }

    fn place(&self, at: Rect) -> [Val<O>; 4] {
        [
            Val::Num(at.x * self.scale.0),
            Val::Num(at.y * self.scale.1),
            Val::Num(at.w * self.scale.0),
            Val::Num(at.h * self.scale.1),
        ]
    }

    fn shapes<C: Com<Obj = O>>(&self, s: &Session<'_, C>) -> Res<Obj<C>> {
        let slide = self
            .slide
            .as_ref()
            .ok_or_else(|| ComError::Failed("нет слайда".to_owned()))?;
        s.obj(slide, "Shapes", &[])
    }

    fn remember(&mut self, id: Option<&String>, shape: O, at: Rect) {
        if let Some(id) = id {
            self.shapes.insert(id.clone(), Placed { shape, at });
        }
    }

    /// Номер текущего слайда среди добавленных.
    const fn page(&self) -> usize {
        self.at_page
    }

    /// Цвет закрашенной фигуры под серединой рамки.
    fn under(&self, at: Rect) -> Option<Vec<u32>> {
        if self.foreign.is_some() {
            return None;
        }
        let (x, y) = (at.x + at.w / 2.0, at.y + at.h / 2.0);
        let page = self.pages.get(self.at_page)?;
        page.filled
            .iter()
            .rev()
            .find(|(r, _)| x >= r.x && x <= r.x + r.w && y >= r.y && y <= r.y + r.h)
            .map(|(_, color)| vec![*color])
    }

    /// Проверить и исправить готовый слайд, затем показать его.
    pub(super) fn finish_slide<C: Com<Obj = O>>(
        &mut self,
        s: &Session<'_, C>,
        report: &mut super::Report,
        progress: &dyn Fn(),
    ) {
        self.verify(s, report, progress);
        // В режиме без окна показать нечего. Чужое окно (хозяин в другой презентации) не листаем.
        let name = |deck: Res<O>| deck.and_then(|d| s.text(&d, "FullName")).ok();
        let here = name(s.path(&self.app, &["ActiveWindow", "Presentation"]))
            == name(Ok(self.document.clone()));
        if let Some(index) = self.unseen.take()
            && here
            && let Ok(view) = s.path(&self.app, &["ActiveWindow", "View"])
        {
            let _ = s.call(&view, "GotoSlide", &[Val::Int(index)]);
        }
    }

    /// Слайды, добавленные заданием.
    pub(super) fn slides(&self) -> Vec<O> {
        self.pages
            .iter()
            .map(|p| p.slide.clone())
            .chain(self.copies.iter().cloned())
            .collect()
    }

    fn keep(&mut self, shape: &O, text: &str, back: Option<Vec<u32>>, height: Option<f64>)
    where
        O: Clone,
    {
        if self.foreign.is_none() && !text.trim().is_empty() {
            self.written.push(Written {
                shape: shape.clone(),
                text: text.to_owned(),
                slide: self.page(),
                back,
                height,
            });
        }
    }

    fn write<C: Com<Obj = O>>(
        s: &Session<'_, C>,
        shape: &O,
        text: &str,
        look: &Text<'_>,
    ) -> Res<()> {
        let frame = s.obj(shape, "TextFrame", &[])?;
        // Ячейка таблицы перенос строк не настраивает: из-за этого текст не должен пропадать.
        let _ = s.put(&frame, "WordWrap", Val::Int(TRUE));
        let range = s.obj(&frame, "TextRange", &[])?;
        s.put(&range, "Text", Val::Str(text.replace('\n', "\r")))?;
        let font = s.obj(&range, "Font", &[])?;
        if let Some(name) = look.font {
            s.put(&font, "Name", Val::Str(name.to_owned()))?;
        }
        if let Some(size) = look.size {
            s.put(&font, "Size", Val::Num(size))?;
        }
        if let Some(bold) = look.bold {
            s.put(&font, "Bold", Val::Int(if bold { TRUE } else { 0 }))?;
        }
        if let Some(color) = look.color {
            s.set(&font, &["Color"], "RGB", Val::Int(rgb(color)))?;
        }
        if let Some(align) = look.align {
            let value = match align {
                Align::Center => 2,
                Align::Right => 3,
                _ => 1,
            };
            s.set(&range, &["ParagraphFormat"], "Alignment", Val::Int(value))?;
        }
        Ok(())
    }

    fn add_slide<C: Com<Obj = O>>(
        &mut self,
        s: &Session<'_, C>,
        layout: Layout,
        title: Option<&String>,
        subtitle: Option<&String>,
    ) -> Res<()> {
        self.slide = None;
        self.foreign = None;
        self.shapes.clear();
        let slides = s.obj(&self.document, "Slides", &[])?;
        #[allow(clippy::cast_possible_truncation)]
        let count = s.number(&slides, "Count")? as i32;
        let index = self.after.map_or(count, |n| n.min(count)) + 1;
        let layout_id = match layout {
            Layout::Blank => 12,
            Layout::Title => 1,
            Layout::TitleOnly => 11,
        };
        let slide = s.obj(&slides, "Add", &[Val::Int(index), Val::Int(layout_id)])?;
        self.slide = Some(slide.clone());
        // Следующий встанет за этим, а не перед ним.
        self.after = self.after.map(|_| index);
        self.pages.push(Page {
            slide: slide.clone(),
            back: None,
            filled: Vec::new(),
        });
        self.at_page = self.pages.len() - 1;
        self.unseen = Some(index);
        if layout == Layout::Blank {
            return Ok(());
        }
        let shapes = s.obj(&slide, "Shapes", &[])?;
        // Заголовок стоит на той же сетке, что и остальное на слайде.
        if layout == Layout::TitleOnly {
            let holder = s.item(&shapes, "Placeholders", 1)?;
            for (name, value) in [
                ("Left", 48.0 * self.scale.0),
                ("Top", 36.0 * self.scale.1),
                ("Width", 864.0 * self.scale.0),
                ("Height", 80.0 * self.scale.1),
            ] {
                let _ = s.put(&holder, name, Val::Num(value));
            }
        }
        for (i, text) in [(1, title), (2, subtitle)] {
            if let Some(text) = text {
                let holder = s.item(&shapes, "Placeholders", i)?;
                let look = Text {
                    size: (layout == Layout::TitleOnly).then_some(32.0),
                    bold: Some(true),
                    ..Text::default()
                };
                Self::write(s, &holder, text, &look)?;
                self.keep(&holder, text, None, None);
            }
        }
        Ok(())
    }
}
