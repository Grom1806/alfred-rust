//! Части словаря: раскладки, виды, фигуры, таблицы и диаграммы.

use super::super::Deserialize;

/// Расположение макета слайда.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Layout {
    /// Пустой.
    #[default]
    Blank,
    /// Титульный.
    Title,
    /// Только заголовок.
    TitleOnly,
}

/// Вид фигуры.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
#[allow(missing_docs)]
pub enum ShapeKind {
    #[serde(alias = "rectangle", alias = "square")]
    Rect,
    #[serde(alias = "rounded_rect", alias = "rounded_rectangle")]
    Rounded,
    #[serde(alias = "oval", alias = "circle")]
    Ellipse,
    Line,
    Arrow,
    Chevron,
    Triangle,
    Diamond,
    Hexagon,
    Pentagon,
    Donut,
    Star,
    Heart,
    Lightning,
}

/// Выравнивание текста и фигур.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
#[allow(missing_docs)]
pub enum Align {
    Left,
    Center,
    Right,
    Top,
    Middle,
    Bottom,
}

/// Направление распределения.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
#[allow(missing_docs)]
pub enum Direction {
    Horizontal,
    Vertical,
}

/// Оформление таблицы.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
#[allow(missing_docs)]
pub enum TableStyle {
    Light,
    #[default]
    Medium,
    Dark,
}

/// Вид диаграммы.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
#[allow(missing_docs)]
pub enum ChartKind {
    Bar,
    Column,
    Line,
    Pie,
    Doughnut,
}

/// Появление фигуры на слайде.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
#[allow(missing_docs)]
pub enum Entrance {
    Fade,
    Appear,
    Wipe,
}

/// Стиль абзаца Word.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
#[allow(missing_docs)]
pub enum ParaStyle {
    #[default]
    Normal,
    Title,
    Subtitle,
    Quote,
    Heading1,
    Heading2,
    Heading3,
    Bullet,
    Number,
}

/// Выравнивание абзаца Word.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
#[allow(missing_docs)]
pub enum ParaAlign {
    Left,
    Center,
    Right,
    Justify,
}

/// Вид готового абзаца Word: меняется только названное.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(missing_docs)]
pub struct ParaLook {
    pub style: Option<ParaStyle>,
    pub font: Option<String>,
    pub size: Option<f64>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<bool>,
    pub color: Option<String>,
    pub align: Option<ParaAlign>,
    /// Межстрочный интервал в строках.
    pub spacing: Option<f64>,
    /// Отступ первой строки.
    pub indent_cm: Option<f64>,
}

/// Правка абзаца открытого документа: номер как в карте.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EditParagraph {
    /// Номер абзаца; ячейка таблицы тоже абзац.
    pub n: u32,
    /// До какого абзаца включительно меняется вид.
    pub to: Option<u32>,
    /// Новый текст.
    pub text: Option<String>,
    /// Вид меняется только у этих слов абзаца.
    pub part: Option<String>,
    /// Новый вид.
    pub look: Option<ParaLook>,
}

/// Вставка абзацев в открытый документ.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InsertParagraphs {
    /// После какого абзаца карты; 0 — в начало.
    pub after: u32,
    /// Абзацы по порядку.
    pub texts: Vec<String>,
    /// Вид; без него как у соседнего.
    pub look: Option<ParaLook>,
}

/// Вид условного форматирования.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
#[allow(missing_docs)]
pub enum Rule {
    Greater,
    Less,
    /// Не меньше.
    AtLeast,
    /// Не больше.
    AtMost,
    DataBar,
    ColorScale,
    /// Самые большие `value` значений (по умолчанию три).
    Top,
    /// Повторяющиеся значения.
    Duplicates,
    /// Своя формула-условие: красит весь диапазон там, где она истинна.
    Formula,
}

/// Как сравнивает отбор.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
#[allow(missing_docs)]
pub enum FilterRule {
    #[default]
    Equals,
    Greater,
    Less,
    /// Не меньше.
    #[serde(rename = "at_least")]
    AtLeast,
    /// Не больше.
    #[serde(rename = "at_most")]
    AtMost,
    Contains,
    /// Пустые ячейки.
    Empty,
}

/// Что принимает ячейка с проверкой ввода без списка.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Input {
    /// Неотрицательное число.
    #[default]
    Number,
    /// Дата не раньше 2000 года.
    Date,
}

/// Рамки ячеек.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
#[allow(missing_docs)]
pub enum Border {
    #[default]
    Thin,
    Medium,
    None,
}

/// Итог по столбцу.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
#[allow(missing_docs)]
pub enum Func {
    #[default]
    Sum,
    Average,
    Min,
    Max,
    Count,
}

/// Чем должен стать каждый столбец после чистки.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
#[allow(missing_docs)]
pub enum CleanAs {
    Number,
    Date,
    Text,
}

/// Чем группируются даты сводки.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
#[allow(missing_docs)]
pub enum Period {
    Month,
    Quarter,
    Year,
}

/// Градиентный фон.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Gradient {
    /// Начальный цвет.
    pub from: String,
    /// Конечный цвет.
    pub to: String,
    /// Угол в градусах.
    #[serde(default)]
    pub angle: f64,
}

/// Контур фигуры.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stroke {
    /// Цвет.
    pub color: String,
    /// Толщина в пунктах.
    pub weight: Option<f64>,
}

/// Оформление текста.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Text<'a> {
    /// Шрифт.
    pub font: Option<&'a str>,
    /// Кегль.
    pub size: Option<f64>,
    /// Жирный.
    pub bold: Option<bool>,
    /// Цвет.
    pub color: Option<&'a str>,
    /// Выравнивание.
    pub align: Option<Align>,
}

/// Место на слайде в пунктах сетки 960×540.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Rect {
    /// Слева.
    pub x: f64,
    /// Сверху.
    pub y: f64,
    /// Ширина.
    pub w: f64,
    /// Высота.
    pub h: f64,
}

/// Ряд диаграммы.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Series {
    /// Название.
    pub name: String,
    /// Значения по категориям.
    pub values: Vec<f64>,
}

/// Значение ячейки Excel.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum Cell {
    /// Число.
    Number(f64),
    /// Текст или простая формула.
    Text(String),
    /// `null`: ячейку не трогать (её заполнит `fill`).
    Blank,
}

/// Фигура `PowerPoint`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(missing_docs)]
pub struct Shape {
    pub id: Option<String>,
    pub kind: ShapeKind,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub fill: Option<String>,
    pub line: Option<Stroke>,
    #[serde(default)]
    pub shadow: bool,
    /// Скругление, доля от меньшей стороны 0–0.5.
    pub radius: Option<f64>,
    pub text: Option<String>,
    pub font: Option<String>,
    pub size: Option<f64>,
    pub bold: Option<bool>,
    pub color: Option<String>,
    pub align: Option<Align>,
}

/// Надпись `PowerPoint`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(missing_docs)]
pub struct Textbox {
    pub id: Option<String>,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub text: String,
    pub font: Option<String>,
    pub size: Option<f64>,
    pub bold: Option<bool>,
    pub color: Option<String>,
    pub align: Option<Align>,
}

/// Таблица `PowerPoint` или Word (в Word место не задаётся).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(missing_docs)]
pub struct Table {
    pub id: Option<String>,
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub w: Option<f64>,
    pub h: Option<f64>,
    pub data: Vec<Vec<String>>,
    #[serde(default)]
    pub style: TableStyle,
    pub header_fill: Option<String>,
    pub size: Option<f64>,
}

/// Диаграмма. `PowerPoint`: место и данные; Word: только данные; Excel: диапазон `range`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(missing_docs)]
pub struct Chart {
    pub id: Option<String>,
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub w: Option<f64>,
    pub h: Option<f64>,
    #[serde(rename = "type")]
    pub kind: ChartKind,
    #[serde(default)]
    pub categories: Vec<String>,
    #[serde(default)]
    pub series: Vec<Series>,
    pub range: Option<String>,
    pub title: Option<String>,
    #[serde(default)]
    pub colors: Vec<String>,
    #[serde(default)]
    pub labels: bool,
}

/// Правка готовой фигуры открытой презентации: слайд и фигура названы как в карте.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(missing_docs)]
pub struct Edit {
    pub slide: u16,
    pub shape: i32,
    /// Ячейка таблицы, с единицы.
    pub row: Option<u16>,
    pub column: Option<u16>,
    pub text: Option<String>,
    pub size: Option<f64>,
    pub bold: Option<bool>,
    pub color: Option<String>,
    pub fill: Option<String>,
    pub align: Option<Align>,
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub w: Option<f64>,
    pub h: Option<f64>,
}
