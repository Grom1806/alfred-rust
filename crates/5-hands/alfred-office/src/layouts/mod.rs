//! Макеты слайдов: мозг называет макет и заполняет слоты, а где что стоит, решено здесь.
//! Ответ мозга получается коротким, а слайд ровным: координаты он не считает.
//!
//! Набор раскладок общеупотребительный (как у открытых генераторов слайдов); чужих файлов,
//! картинок и кода здесь нет.

use serde::Deserialize;

use crate::ops::{ChartKind, Op, OpsError, Series, Spec};

mod build;
#[cfg(test)]
mod tests;
mod theme;

pub(crate) use theme::Theme;

/// Задание презентацией по макетам.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Plan {
    name: String,
    #[serde(default)]
    theme: Theme,
    slides: Vec<Slide>,
}

/// Заголовок с пояснением.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Card {
    /// Крупно.
    pub(crate) heading: String,
    /// Мелко под ним.
    #[serde(default)]
    pub(crate) text: String,
}

/// Крупное число с подписью.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Stat {
    /// Число с единицей.
    pub(crate) value: String,
    /// Что это.
    pub(crate) label: String,
}

/// Одна сторона сравнения.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Side {
    /// Название стороны.
    pub(crate) heading: String,
    /// Пункты.
    pub(crate) items: Vec<String>,
}

/// Событие на шкале.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Event {
    /// Когда.
    pub(crate) when: String,
    /// Что.
    pub(crate) what: String,
}

/// Макет слайда и его слоты.
#[derive(Debug, Deserialize)]
#[serde(tag = "layout", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Slide {
    Title {
        title: String,
        #[serde(default)]
        subtitle: String,
    },
    Section {
        title: String,
        #[serde(default)]
        text: String,
    },
    Bullets {
        title: String,
        items: Vec<String>,
    },
    Cards {
        title: String,
        cards: Vec<Card>,
    },
    Stats {
        title: String,
        stats: Vec<Stat>,
        #[serde(default)]
        note: String,
    },
    Compare {
        title: String,
        left: Side,
        right: Side,
    },
    Steps {
        title: String,
        steps: Vec<Card>,
    },
    Timeline {
        title: String,
        events: Vec<Event>,
    },
    Table {
        title: String,
        rows: Vec<Vec<String>>,
        #[serde(default)]
        note: String,
    },
    Chart {
        title: String,
        kind: ChartKind,
        categories: Vec<String>,
        series: Vec<Series>,
        #[serde(default)]
        takeaway: String,
    },
    Quote {
        text: String,
        #[serde(default)]
        author: String,
    },
}

/// Развернуть макеты в обычные операции; проверяются они потом тем же разбором.
fn build(ops: &mut Vec<Op>, theme: Theme, slide: Slide) -> Result<(), &'static str> {
    build::slide(ops, theme.palette(), slide)?;
    ops.push(Op::SlideDone {});
    Ok(())
}

/// Один слайд по его описанию: так презентация строится, пока мозг пишет дальше.
/// Место слайда в открытой презентации: `after` — встать за этим слайдом, `replace` — вместо
/// этого (прежний уйдёт, только если все его слова перенесены). Первое — до слайда, второе — после.
fn place(value: &mut serde_json::Value) -> (Option<Op>, Option<Op>) {
    let Some(object) = value.as_object_mut() else {
        return (None, None);
    };
    let mut number = |key: &str| {
        let number = object.remove(key)?.as_u64()?;
        u16::try_from(number).ok().filter(|n| *n <= 500)
    };
    let (after, replace) = (number("after"), number("replace").filter(|n| *n > 0));
    (
        replace.or(after).map(|slide| Op::AfterSlide { slide }),
        replace.map(|slide| Op::ReplaceSlide { slide }),
    )
}

pub(crate) fn expand_value(mut value: serde_json::Value) -> Result<Spec, OpsError> {
    let places: Vec<(Option<Op>, Option<Op>)> = value
        .get_mut("slides")
        .and_then(serde_json::Value::as_array_mut)
        .map_or_else(Vec::new, |slides| slides.iter_mut().map(place).collect());
    let plan: Plan = serde_json::from_value(value).map_err(|e| OpsError::Parse(e.to_string()))?;
    let mut ops: Vec<Op> = Vec::new();
    for (slide, (before, then)) in plan.slides.into_iter().zip(places) {
        ops.extend(before);
        build(&mut ops, plan.theme, slide).map_err(OpsError::Job)?;
        ops.extend(then);
    }
    Ok(Spec {
        name: plan.name,
        ops,
    })
}

pub(crate) fn one(theme: Theme, json: &str) -> Result<Vec<Op>, String> {
    let mut value: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let (before, then) = place(&mut value);
    let mut ops: Vec<Op> = before.into_iter().collect();
    let slide: Slide = serde_json::from_value(value).map_err(|e| e.to_string())?;
    build(&mut ops, theme, slide)?;
    ops.extend(then);
    Ok(ops)
}
