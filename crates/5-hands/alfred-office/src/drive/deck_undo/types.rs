//! Что запомнено о построенном и изменённом в презентации.

/// Что построило задание.
#[derive(Debug, Clone)]
pub(in crate::drive) struct Built {
    pub(super) name: String,
    /// Презентацию создало само задание.
    pub(super) created: bool,
    /// Свои слайды: постоянный номер и отпечаток.
    pub(super) slides: Vec<(i32, u64)>,
    /// Правки того, что было до задания, по порядку.
    pub(super) changes: Vec<Change>,
    /// Копия презентации до первой правки: из неё возвращается удалённое.
    pub(in crate::drive) copy: Option<Snapshot>,
    /// Вернувшиеся из копии: прежний номер слайда и новый. Живёт между попытками «верни»,
    /// чтобы ничего не вставить дважды.
    pub(super) returned: Vec<(i32, i32)>,
    /// Всё написанное, для сверки с просьбой. Только в памяти.
    pub(in crate::drive) texts: Vec<String>,
}

impl Built {
    pub(in crate::drive) fn with_texts(self, texts: Vec<String>) -> Self {
        Self { texts, ..self }
    }
}

/// Копия презентации в файле и порядок её слайдов по постоянным номерам.
#[derive(Debug, Clone)]
pub(in crate::drive) struct Snapshot {
    pub(in crate::drive) path: String,
    pub(in crate::drive) order: Vec<i32>,
}

/// Значение свойства, как его отдаёт программа.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::drive) enum Value {
    Int(i32),
    Num(f64),
    Str(String),
}

impl Value {
    pub(super) fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Num(a), Self::Num(b)) => (a - b).abs() < 0.05,
            _ => self == other,
        }
    }
}

/// Свойство фигуры, которое умеет менять правка.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::drive) enum Prop {
    Text,
    Size,
    Bold,
    Color,
    Align,
    Filled,
    Fill,
    Left,
    Top,
    Width,
    Height,
}

impl Prop {
    pub(super) const fn place(self) -> (&'static [&'static str], &'static str) {
        match self {
            Self::Text => (&["TextFrame", "TextRange"], "Text"),
            Self::Size => (&["TextFrame", "TextRange", "Font"], "Size"),
            Self::Bold => (&["TextFrame", "TextRange", "Font"], "Bold"),
            Self::Color => (&["TextFrame", "TextRange", "Font", "Color"], "RGB"),
            Self::Align => (&["TextFrame", "TextRange", "ParagraphFormat"], "Alignment"),
            Self::Filled => (&["Fill"], "Visible"),
            Self::Fill => (&["Fill", "ForeColor"], "RGB"),
            Self::Left => (&[], "Left"),
            Self::Top => (&[], "Top"),
            Self::Width => (&[], "Width"),
            Self::Height => (&[], "Height"),
        }
    }
}

/// Что изменено в бывшем до задания. Слайды и фигуры названы постоянными номерами.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::drive) enum Change {
    Value {
        slide: i32,
        shape: i32,
        cell: Option<(i32, i32)>,
        prop: Prop,
        old: Value,
        new: Value,
        /// Прежний цвет был цветом темы с этим номером; 0 — нет.
        theme: i32,
        /// Прежнее оформление целиком не восстановить.
        lossy: bool,
    },
    /// Переставлен: за каким слайдом стоял и за каким встал (свои не в счёт, 0 — первый).
    Moved { slide: i32, was: i32, now: i32 },
    /// Правка слайда, после которой вернётся не всё.
    Lossy { slide: i32 },
    /// Удалён: за каким слайдом стоял и свой цвет фона.
    Deleted {
        slide: i32,
        was: i32,
        color: Option<i32>,
    },
    /// С него убраны фигуры; отпечаток — каким он остался после дела.
    Reshaped { slide: i32, print: u64 },
    /// Фигура, добавленная на готовый слайд, и её отпечаток.
    Added { slide: i32, shape: i32, mark: u64 },
}

impl Change {
    pub(super) const fn slide(&self) -> i32 {
        match self {
            Self::Value { slide, .. }
            | Self::Moved { slide, .. }
            | Self::Lossy { slide }
            | Self::Deleted { slide, .. }
            | Self::Reshaped { slide, .. }
            | Self::Added { slide, .. } => *slide,
        }
    }
}

impl Built {
    pub(in crate::drive) fn name(&self) -> &str {
        &self.name
    }

    /// «Вернул» будет неправдой целиком: часть оформления останется новой.
    pub(in crate::drive) fn partial(&self) -> bool {
        // InsertFromFile берёт оформление этой презентации, и ссылки на слайд не вернутся.
        !self.returned.is_empty()
            || self
                .changes
                .iter()
                .any(|c| matches!(c, Change::Lossy { .. } | Change::Value { lossy: true, .. }))
    }
}

/// Объект цвета, который меняет это свойство.
pub(super) const fn color_path(prop: Prop) -> Option<&'static [&'static str]> {
    match prop {
        Prop::Color => Some(&["TextFrame", "TextRange", "Font", "Color"]),
        Prop::Fill => Some(&["Fill", "ForeColor"]),
        _ => None,
    }
}
