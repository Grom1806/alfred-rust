//! Операции плагина и их проверка. Всё, чего нет в словаре (неизвестная операция или поле),
//! отвергается ещё разбором; пределы и ссылки проверяет [`prepare`]. Плагин проверяет повторно.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

/// Больше операций в одном задании не принимается.
pub const MAX_OPS: usize = 2000;
/// Самый длинный текстовый блок, символов.
pub const MAX_TEXT_CHARS: usize = 2000;
/// Всего текста в задании, символов.
pub const MAX_TOTAL_TEXT_CHARS: usize = 60_000;
/// Самый большой ответ мозга, байт.
pub const MAX_REPLY_BYTES: usize = 512 * 1024;
const MAX_NAME_CHARS: usize = 100;
const MAX_PATH_CHARS: usize = 8000;
const MAX_LIST: usize = 200;
const MAX_EXPORTS: usize = 4;
const MAX_SIDE: f64 = 10_000.0;
const MAX_COORD: f64 = 100_000.0;

/// Заливка: `#RRGGBB[AA]`, `@стиль` или линейный градиент.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Paint {
    /// Цвет или ссылка на стиль.
    Flat(String),
    /// Градиент.
    Gradient(GradientPaint),
}

/// Обёртка градиента: `{"gradient":{...}}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GradientPaint {
    gradient: Gradient,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Gradient {
    #[serde(default)]
    angle: f64,
    stops: Vec<Stop>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Stop {
    at: f64,
    color: String,
}

/// Тень.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shadow {
    color: String,
    #[serde(default)]
    x: f64,
    #[serde(default)]
    y: f64,
    blur: f64,
    #[serde(default)]
    spread: f64,
}

/// Эффекты: `@стиль` или список теней.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Effects {
    /// Ссылка на стиль.
    Style(String),
    /// Тени.
    Shadows(Vec<Shadow>),
}

/// Размер: пиксели, «растянуть» или «по содержимому».
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Size {
    /// Пиксели.
    Px(f64),
    /// Режим авто-раскладки.
    Mode(SizeMode),
}

/// Режим размера.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SizeMode {
    /// Растянуть по родителю.
    Fill,
    /// По содержимому.
    Hug,
}

/// Типографика.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Type {
    #[serde(skip_serializing_if = "Option::is_none")]
    font: Option<String>,
    size: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    weight: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    line_height: Option<f64>,
}

/// Стиль текста: `@стиль` или значения на месте.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum TextStyle {
    /// Ссылка на стиль.
    Ref(String),
    /// Значения.
    Inline(Type),
}

/// Авто-раскладка.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layout {
    dir: Dir,
    #[serde(default)]
    gap: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pad: Option<Pad>,
    #[serde(skip_serializing_if = "Option::is_none")]
    align: Option<Align>,
    #[serde(skip_serializing_if = "Option::is_none")]
    justify: Option<Align>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    wrap: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Dir {
    Row,
    Column,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
enum Pad {
    All(f64),
    Sides([f64; 4]),
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Align {
    Start,
    Center,
    End,
    Between,
}

/// Обводка.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stroke {
    color: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    weight: Option<f64>,
}

/// Фрейм.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Frame {
    id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    parent: Option<String>,
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    x: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    y: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    w: Option<Size>,
    #[serde(skip_serializing_if = "Option::is_none")]
    h: Option<Size>,
    #[serde(skip_serializing_if = "Option::is_none")]
    fill: Option<Paint>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stroke: Option<Stroke>,
    #[serde(skip_serializing_if = "Option::is_none")]
    radius: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    layout: Option<Layout>,
    #[serde(skip_serializing_if = "Option::is_none")]
    effects: Option<Effects>,
}

/// Текст.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
// Поле `text` — часть протокола плагина.
#[allow(clippy::struct_field_names)]
pub struct Text {
    id: String,
    parent: String,
    text: String,
    style: TextStyle,
    #[serde(skip_serializing_if = "Option::is_none")]
    color: Option<Paint>,
    #[serde(skip_serializing_if = "Option::is_none")]
    align: Option<TextAlign>,
    #[serde(skip_serializing_if = "Option::is_none")]
    x: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    y: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    w: Option<Size>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum TextAlign {
    Left,
    Center,
    Right,
}

/// Прямоугольник, эллипс, линия или контур.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shape {
    id: String,
    parent: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    x: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    y: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    w: Option<Size>,
    #[serde(skip_serializing_if = "Option::is_none")]
    h: Option<Size>,
    #[serde(skip_serializing_if = "Option::is_none")]
    fill: Option<Paint>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stroke: Option<Stroke>,
    #[serde(skip_serializing_if = "Option::is_none")]
    radius: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    effects: Option<Effects>,
    /// Только для `vector`: абсолютные `M L Q C Z`.
    #[serde(skip_serializing_if = "Option::is_none")]
    path: Option<String>,
}

/// Общий стиль файла.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Style {
    id: String,
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    paint: Option<Paint>,
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<Type>,
    #[serde(skip_serializing_if = "Option::is_none")]
    effects: Option<Vec<Shadow>>,
}

/// Применить стиль к узлу.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Apply {
    target: String,
    style: String,
}

/// Превратить фрейм в компонент (id остаётся тем же).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Component {
    from: String,
}

/// Экземпляр компонента с заменой текстов.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Instance {
    id: String,
    component: String,
    parent: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    x: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    y: Option<f64>,
    /// id текста внутри компонента → новый текст.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    texts: HashMap<String, String>,
}

/// Группа из узлов одного родителя.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Group {
    id: String,
    name: String,
    children: Vec<String>,
}

/// Привязки узла внутри фрейма без раскладки.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Constraints {
    target: String,
    horizontal: Pin,
    vertical: Pin,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Pin {
    Min,
    Center,
    Max,
    Stretch,
    Scale,
}

/// Выделить и показать.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Zoom {
    targets: Vec<String>,
}

/// Отдать PNG узла. Куда сохранить, решает только Альфред.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Export {
    node: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    scale: Option<f64>,
}

/// Весь словарь плагина.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Op {
    /// Фрейм.
    CreateFrame(Box<Frame>),
    /// Текст.
    AddText(Box<Text>),
    /// Прямоугольник.
    Rect(Box<Shape>),
    /// Эллипс.
    Ellipse(Box<Shape>),
    /// Линия длиной `w`.
    Line(Box<Shape>),
    /// Контур.
    Vector(Box<Shape>),
    /// Стиль.
    CreateStyle(Box<Style>),
    /// Применить стиль.
    ApplyStyle(Apply),
    /// Компонент.
    CreateComponent(Component),
    /// Экземпляр.
    Instance(Box<Instance>),
    /// Группа.
    Group(Group),
    /// Привязки.
    SetConstraints(Constraints),
    /// Показать.
    SelectAndZoom(Zoom),
    /// PNG.
    ExportPng(Export),
}

/// Проверенное задание.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spec {
    /// Название работы: префикс стилей и имя файла PNG.
    pub name: String,
    /// Операции по порядку.
    pub ops: Vec<Op>,
}

/// Почему задание не принято. Текст годится мозгу для повторной попытки.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum OpsError {
    /// Не JSON нужной формы.
    #[error("not a valid job: {0}")]
    Parse(String),
    /// Нарушен предел или ссылка.
    #[error("op {op}: {why}")]
    Invalid {
        /// Номер операции с нуля.
        op: usize,
        /// Что не так.
        why: &'static str,
    },
    /// Всё задание целиком.
    #[error("{0}")]
    Job(&'static str),
}

mod check;

use check::{Ids, name_ok, normal_path};

#[cfg(test)]
mod tests;

/// Проверить задание и привести контуры к виду, который понимает Figma.
///
/// # Errors
/// [`OpsError`]: пределы, ссылки или значения.
pub fn prepare(mut spec: Spec) -> Result<Spec, OpsError> {
    if spec.ops.is_empty() || spec.ops.len() > MAX_OPS {
        return Err(OpsError::Job("job needs 1-2000 ops"));
    }
    name_ok(&spec.name).map_err(OpsError::Job)?;
    let exports = spec.ops.iter().filter(|o| matches!(o, Op::ExportPng(_)));
    if exports.count() > MAX_EXPORTS {
        return Err(OpsError::Job("too many exports"));
    }
    for (op, item) in spec.ops.iter_mut().enumerate() {
        if let Op::Vector(s) = item
            && let Some(path) = &s.path
        {
            s.path = Some(normal_path(path).map_err(|why| OpsError::Invalid { op, why })?);
        }
    }
    let mut ids = Ids::default();
    for (op, item) in spec.ops.iter().enumerate() {
        ids.check(item)
            .map_err(|why| OpsError::Invalid { op, why })?;
    }
    Ok(spec)
}

/// Ответ мозга → проверенное задание. Берётся всё от первой `{` до последней `}`.
///
/// # Errors
/// [`OpsError`].
pub fn parse_reply(reply: &str) -> Result<Spec, OpsError> {
    if reply.len() > MAX_REPLY_BYTES {
        return Err(OpsError::Job("reply too large"));
    }
    let json = reply
        .find('{')
        .zip(reply.rfind('}'))
        .and_then(|(a, b)| reply.get(a..=b))
        .ok_or(OpsError::Job("reply has no JSON object"))?;
    let spec = serde_json::from_str(json)
        .map_err(|e| OpsError::Parse(e.to_string().chars().take(200).collect()))?;
    prepare(spec)
}
