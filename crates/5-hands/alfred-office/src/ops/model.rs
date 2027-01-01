//! Словарь операций: раскладки, фигуры, таблицы, диаграммы и сама операция.

use super::Deserialize;
pub use parts::{
    Align, Border, Cell, Chart, ChartKind, CleanAs, Direction, Edit, EditParagraph, Entrance,
    FilterRule, Func, Gradient, Input, InsertParagraphs, Layout, ParaAlign, ParaLook, ParaStyle,
    Period, Rect, Rule, Series, Shape, ShapeKind, Stroke, Table, TableStyle, Text, Textbox,
};

mod parts;

const fn one() -> u32 {
    1
}

/// Весь словарь.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
#[allow(missing_docs)]
pub enum Op {
    // PowerPoint.
    AddSlide {
        #[serde(default)]
        layout: Layout,
        title: Option<String>,
        subtitle: Option<String>,
    },
    Shape(Box<Shape>),
    Textbox(Box<Textbox>),
    SetBackground {
        /// Готовый слайд открытой презентации; без него текущий новый.
        slide: Option<u16>,
        color: Option<String>,
        gradient: Option<Gradient>,
    },
    Group {
        ids: Vec<String>,
    },
    Align {
        ids: Vec<String>,
        how: Align,
    },
    Distribute {
        ids: Vec<String>,
        dir: Direction,
    },
    Animation {
        id: String,
        entrance: Entrance,
    },
    Theme {
        #[serde(default)]
        colors: Vec<String>,
        heading_font: Option<String>,
        body_font: Option<String>,
    },
    /// Слайд дописан: проверить его и показать.
    SlideDone {},
    // PowerPoint: открытая презентация.
    Edit(Box<Edit>),
    OnSlide {
        slide: u16,
    },
    AfterSlide {
        slide: u16,
    },
    MoveSlide {
        slide: u16,
        to: u16,
    },
    CopySlide {
        slide: u16,
    },
    /// Только по прямой просьбе хозяина.
    DeleteSlide {
        slide: u16,
    },
    DeleteShape {
        slide: u16,
        shape: i32,
    },
    /// Убрать прежний слайд, когда все его слова перенесены на только что сделанный.
    ReplaceSlide {
        slide: u16,
    },
    // PowerPoint и Word.
    Table(Box<Table>),
    // Все три.
    Chart(Box<Chart>),
    // Word.
    Heading {
        level: u8,
        text: String,
    },
    Paragraph {
        text: String,
        #[serde(default)]
        style: ParaStyle,
        align: Option<Align>,
        /// По ширине (выравнивание Word, которого нет у фигур).
        #[serde(default)]
        justify: bool,
        /// Весь абзац жирным.
        #[serde(default)]
        bold: bool,
        /// Весь абзац курсивом.
        #[serde(default)]
        italic: bool,
        size: Option<f64>,
        color: Option<String>,
    },
    Bullets {
        items: Vec<String>,
        #[serde(default)]
        numbered: bool,
    },
    Styles {
        font: Option<String>,
        size: Option<f64>,
        heading_color: Option<String>,
    },
    PageSetup {
        margin_cm: Option<f64>,
        #[serde(default)]
        landscape: bool,
    },
    Toc {},
    PageBreak {},
    /// Номера страниц внизу по центру (только в новом документе).
    PageNumbers {},
    // Word: открытый документ, номера абзацев из карты.
    EditParagraph(Box<EditParagraph>),
    InsertParagraphs(Box<InsertParagraphs>),
    /// Только по прямой просьбе хозяина.
    DeleteParagraphs {
        n: u32,
        to: Option<u32>,
    },
    MoveParagraphs {
        n: u32,
        to: Option<u32>,
        after: u32,
    },
    /// Заменить слово во всём документе.
    ReplaceText {
        find: String,
        with: String,
    },
    // Excel.
    /// Работать на открытом листе хозяина; только первой операцией.
    OnSheet {},
    /// Открытой таблицы мозг не видит: данные не выдумывать.
    CannotSee {},
    /// Вставить пустые строки перед строкой `row` листа хозяина.
    InsertRows {
        row: u32,
        #[serde(default = "one")]
        count: u32,
    },
    /// Вставить пустые столбцы перед столбцом `column` (буква).
    InsertColumns {
        column: String,
        #[serde(default = "one")]
        count: u32,
    },
    Range {
        at: String,
        values: Vec<Vec<Cell>>,
        #[serde(default)]
        bold: bool,
        fill: Option<String>,
        color: Option<String>,
        /// Хозяин просил поменять значения в занятых ячейках.
        #[serde(default)]
        replace: bool,
    },
    NumberFormat {
        range: String,
        format: String,
    },
    /// Формула первой ячейки на весь диапазон: относительные ссылки сдвигает сам Excel.
    Fill {
        range: String,
        formula: String,
        #[serde(default)]
        replace: bool,
    },
    CellStyle {
        range: String,
        #[serde(default)]
        bold: bool,
        fill: Option<String>,
        color: Option<String>,
        number_format: Option<String>,
        /// Выравнивание в ячейке: только `left`, `center`, `right`.
        align: Option<Align>,
    },
    ListObject {
        range: String,
        #[serde(default)]
        style: TableStyle,
    },
    Conditional {
        range: String,
        rule: Rule,
        value: Option<f64>,
        color: Option<String>,
        /// Совпавшее ещё и жирным; без `color` только жирным.
        #[serde(default)]
        bold: bool,
        /// Условие для `rule:formula`, для первой ячейки диапазона.
        formula: Option<String>,
    },
    Freeze {
        #[serde(default)]
        rows: u32,
        #[serde(default)]
        cols: u32,
    },
    Autofit {
        range: Option<String>,
    },
    /// Изменить значения хозяина на месте: `formula` читает старые значения первой ячейки
    /// диапазона; ячейки с формулами и пустые не трогаются.
    Change {
        range: String,
        formula: String,
    },
    /// Отобрать строки по столбцу; без столбца — снять отбор.
    Filter {
        column: Option<String>,
        #[serde(default, deserialize_with = "number_or_text")]
        value: Option<String>,
        #[serde(default)]
        rule: FilterRule,
    },
    /// Переставить столбец перед `before` (без него — в конец таблицы).
    MoveColumn {
        column: String,
        before: Option<String>,
    },
    /// Удалить столбец таблицы по шапке (только по прямой просьбе).
    DeleteColumns {
        column: String,
    },
    /// Удалить строки листа (только по прямой просьбе): по номеру `row` или все, что подходят
    /// под условие на столбец `column`, — их находит код.
    DeleteRows {
        row: Option<u32>,
        #[serde(default = "one")]
        count: u32,
        column: Option<String>,
        #[serde(default)]
        rule: FilterRule,
        #[serde(default, deserialize_with = "number_or_text")]
        value: Option<String>,
    },
    /// Привести столбец к настоящим числам, датам или одинаково написанным словам.
    Clean {
        column: String,
        #[serde(rename = "as")]
        to: CleanAs,
    },
    /// Удалить повторы строк (только по прямой просьбе); первая остаётся. Без `columns` строки
    /// сравниваются целиком.
    RemoveDuplicates {
        #[serde(default)]
        columns: Vec<String>,
    },
    /// Новый лист в книге хозяина: операции после этой идут на него.
    NewSheet {
        name: String,
    },
    /// Копия листа рядом.
    CopySheet {
        name: Option<String>,
    },
    /// Лист на каждое значение столбца.
    SplitSheets {
        by: String,
    },
    /// Сводка по столбцу на новом листе; без `columns` — по всем числовым.
    Summary {
        by: String,
        /// Даты в `by` собираются по месяцам, кварталам или годам.
        period: Option<Period>,
        /// Второй столбец: его значения становятся столбцами сводки.
        across: Option<String>,
        #[serde(default)]
        columns: Vec<String>,
        #[serde(default)]
        func: Func,
        name: Option<String>,
        /// По какому из `columns` (или по самому `by`) стоят строки сводки.
        sort: Option<String>,
        /// Большие сверху.
        #[serde(default)]
        desc: bool,
        /// Множитель: складывается не сам столбец, а его произведение на этот (вес на штуки).
        times: Option<String>,
        /// Диаграмма рядом со сводкой по `chart_columns`, без них по первому столбцу.
        chart: Option<ChartKind>,
        #[serde(default)]
        chart_columns: Vec<String>,
    },
    /// Спрятать столбец (или показать спрятанный).
    HideColumn {
        column: String,
        #[serde(default)]
        show: bool,
    },
    /// Название над таблицей: новая строка, по центру всей ширины (без слияния ячеек).
    Title {
        text: String,
        /// Заголовок столбца той таблицы, над которой ставить, если их несколько.
        column: Option<String>,
    },
    /// Как лист ляжет на бумагу. Саму печать не запускает.
    Page {
        /// Уместить на одной странице.
        #[serde(default)]
        fit: bool,
        /// Уместить только по ширине.
        #[serde(default)]
        width: bool,
        landscape: Option<bool>,
        /// Повторять шапку на каждой странице.
        #[serde(default)]
        repeat_header: bool,
    },
    /// Проверка ввода в своей таблице: список значений, неотрицательное число или дата.
    Validate {
        range: String,
        #[serde(default)]
        list: Vec<String>,
        #[serde(default)]
        rule: Input,
    },
    /// Сетка листа на экране.
    Gridlines {
        show: bool,
    },
    Borders {
        range: Option<String>,
        #[serde(default)]
        style: Border,
    },
    RenameSheet {
        name: String,
    },
    /// Просьбу этим словарём не выполнить: ничего не подменять.
    Cannot {},
    // Excel: таблица хозяина на открытом листе, с копией для возврата. Столбцы по шапке.
    AddColumn {
        header: String,
    },
    Sort {
        by: String,
        #[serde(default)]
        desc: bool,
    },
    Total {
        column: String,
        #[serde(default)]
        func: Func,
    },
    FormatColumn {
        column: String,
        format: String,
    },
    StyleTable {
        #[serde(default)]
        style: TableStyle,
    },
}

impl Op {
    /// Правит абзацы открытого документа Word по карте.
    #[must_use]
    pub const fn edits_paragraphs(&self) -> bool {
        matches!(
            self,
            Self::EditParagraph(_)
                | Self::InsertParagraphs(_)
                | Self::DeleteParagraphs { .. }
                | Self::MoveParagraphs { .. }
                | Self::ReplaceText { .. }
        )
    }

    /// Меняет уже лежащее у хозяина: только на его листе, после `on_sheet`.
    #[must_use]
    pub const fn edits_theirs(&self) -> bool {
        matches!(
            self,
            Self::Change { .. }
                | Self::Filter { .. }
                | Self::MoveColumn { .. }
                | Self::DeleteColumns { .. }
                | Self::DeleteRows { .. }
                | Self::RenameSheet { .. }
                | Self::CopySheet { .. }
                | Self::Title { .. }
                | Self::Page { .. }
                | Self::SplitSheets { .. }
                | Self::Summary { .. }
                | Self::HideColumn { .. }
                | Self::Clean { .. }
                | Self::RemoveDuplicates { .. }
                | Self::NewSheet { .. }
        )
    }

    /// Идёт на новый лист, если он открыт операцией [`Self::NewSheet`].
    #[must_use]
    pub const fn fits_own_sheet(&self) -> bool {
        matches!(
            self,
            Self::Range { .. }
                | Self::Fill { .. }
                | Self::NumberFormat { .. }
                | Self::CellStyle { .. }
                | Self::ListObject { .. }
                | Self::Conditional { .. }
                | Self::Freeze { .. }
                | Self::Autofit { .. }
                | Self::Validate { .. }
                | Self::Borders { .. }
                | Self::Chart(_)
        )
    }

    /// Операция над таблицей хозяина, а не над своим новым листом.
    #[must_use]
    pub const fn on_owner_table(&self) -> bool {
        matches!(
            self,
            Self::OnSheet {}
                | Self::Change { .. }
                | Self::Filter { .. }
                | Self::MoveColumn { .. }
                | Self::DeleteColumns { .. }
                | Self::DeleteRows { .. }
                | Self::RenameSheet { .. }
                | Self::CopySheet { .. }
                | Self::Title { .. }
                | Self::Page { .. }
                | Self::SplitSheets { .. }
                | Self::Summary { .. }
                | Self::HideColumn { .. }
                | Self::Clean { .. }
                | Self::RemoveDuplicates { .. }
                | Self::NewSheet { .. }
                | Self::InsertRows { .. }
                | Self::InsertColumns { .. }
                | Self::Sort { .. }
                | Self::AddColumn { .. }
                | Self::Total { .. }
                | Self::FormatColumn { .. }
                | Self::StyleTable { .. }
        )
    }
}

/// Проверенное задание.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spec {
    /// Название работы.
    pub name: String,
    /// Операции по порядку.
    pub ops: Vec<Op>,
}

/// Условие `10` и `"10"` мозг пишет одинаково часто; дальше это одна и та же строка.
fn number_or_text<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Option<String>, D::Error> {
    Ok(Option::<Cell>::deserialize(from)?.map(|value| match value {
        Cell::Number(n) => n.to_string(),
        Cell::Text(t) => t,
        Cell::Blank => String::new(),
    }))
}
