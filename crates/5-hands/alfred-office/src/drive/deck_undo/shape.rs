//! Свойства и отметки фигур.

use super::super::{Com, ComError, Res, Session, Val};
use super::{Prop, Value, color_path, has, optional};
use std::hash::{DefaultHasher, Hash, Hasher};

pub(in crate::drive) fn theme_of<C: Com>(s: &Session<'_, C>, shape: &C::Obj, prop: Prop) -> i32 {
    color_path(prop)
        .and_then(|path| s.path(shape, path).ok())
        .and_then(|color| s.number(&color, "ObjectThemeColor").ok())
        .filter(|n| *n > 0.0)
        .map_or(0, |n| {
            #[allow(clippy::cast_possible_truncation)]
            let n = n as i32;
            n
        })
}

/// Разное оформление внутри надписи, градиент или рисунок в заливке, оттенок цвета темы.
pub(in crate::drive) fn lossy<C: Com>(s: &Session<'_, C>, shape: &C::Obj, prop: Prop) -> bool {
    let mixed = matches!(prop, Prop::Text | Prop::Size | Prop::Bold | Prop::Color)
        && s.path(shape, &["TextFrame", "TextRange", "Runs"])
            .and_then(|runs| s.number(&runs, "Count"))
            .is_ok_and(|n| n > 1.0);
    // msoFillSolid = 1.
    let painted = prop == Prop::Filled
        && s.path(shape, &["Fill"]).is_ok_and(|fill| {
            has(s, &fill, "Visible") && s.number(&fill, "Type").is_ok_and(|t| t > 1.5)
        });
    let tinted = color_path(prop)
        .and_then(|path| s.path(shape, path).ok())
        .and_then(|color| s.number(&color, "Brightness").ok())
        .is_some_and(|b| b.abs() > 0.001);
    mixed || painted || tinted
}

pub(in crate::drive) fn read<C: Com>(s: &Session<'_, C>, shape: &C::Obj, prop: Prop) -> Res<Value> {
    let (path, name) = prop.place();
    let target = s.path(shape, path)?;
    Ok(match s.call(&target, name, &[])? {
        Val::Int(i) => Value::Int(i),
        Val::Num(n) => Value::Num(n),
        Val::Str(t) => Value::Str(t),
        Val::Bool(b) => Value::Int(if b { -1 } else { 0 }),
        _ => return Err(ComError::Failed(format!("{name}: не прочиталось"))),
    })
}

pub(in crate::drive) fn write<C: Com>(
    s: &Session<'_, C>,
    shape: &C::Obj,
    prop: Prop,
    value: &Value,
) -> Res<()> {
    let (path, name) = prop.place();
    if prop == Prop::Fill {
        let fill = s.obj(shape, "Fill", &[])?;
        let _ = s.call(&fill, "Solid", &[]);
    }
    let value = match value {
        Value::Int(i) => Val::Int(*i),
        Value::Num(n) => Val::Num(*n),
        Value::Str(t) => Val::Str(t.clone()),
    };
    s.set(shape, path, name, value)
}

/// Фигура слайда по постоянному номеру.
pub(in crate::drive) fn find_shape<C: Com>(
    s: &Session<'_, C>,
    slide: &C::Obj,
    id: i32,
) -> Res<C::Obj> {
    let shapes = s.obj(slide, "Shapes", &[])?;
    #[allow(clippy::cast_possible_truncation)]
    let count = s.number(&shapes, "Count")? as i32;
    for i in 1..=count.min(500) {
        let shape = s.obj(&shapes, "Item", &[Val::Int(i)])?;
        if s.number(&shape, "Id")?.to_bits() == f64::from(id).to_bits() {
            return Ok(shape);
        }
    }
    Err(ComError::Failed("такой фигуры на слайде нет".to_owned()))
}

/// Отпечаток добавленной фигуры: место и текст.
pub(in crate::drive) fn mark<C: Com>(s: &Session<'_, C>, shape: &C::Obj) -> Res<u64> {
    let mut hash = DefaultHasher::new();
    for name in ["Left", "Top", "Width", "Height"] {
        s.number(shape, name)?.to_bits().hash(&mut hash);
    }
    optional(s, shape, &["TextFrame", "TextRange"], "Text", &mut hash);
    Ok(hash.finish())
}
