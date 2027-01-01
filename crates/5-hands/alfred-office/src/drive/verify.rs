//! Проверка итога на самом документе: читаем, что получилось, и чиним до ответа хозяину.
//! Три беды: текст не записался, сливается с фоном или не помещается в рамку.

use super::{Com, Res, Session, Val};
use crate::contrast;

/// Мельче этого кегль не уменьшаем.
const SMALLEST: f64 = 12.0;
const TIGHTER: f64 = 0.9;
/// Запас на округления в пунктах.
const SLACK: f64 = 4.0;

/// Написанный заданием текст, который надо перечитать.
pub(crate) struct Written<O> {
    /// Фигура (или ячейка) с `TextFrame`.
    pub(crate) shape: O,
    pub(crate) text: String,
    /// Номер слайда среди добавленных заданием.
    pub(crate) slide: usize,
    /// Цвета под текстом; `None` — виден фон слайда.
    pub(crate) back: Option<Vec<u32>>,
    /// Высота рамки в пунктах; `None` — у самой фигуры.
    pub(crate) height: Option<f64>,
}

/// Что сделала проверка.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    Fine,
    Fixed,
    /// Текста в фигуре так и нет.
    Empty,
}

/// Перечитать один текст на фоне `back` и исправить, что не так.
pub(crate) fn text<C: Com>(
    s: &Session<'_, C>,
    item: &Written<C::Obj>,
    back: &[u32],
) -> Res<Outcome> {
    let frame = s.obj(&item.shape, "TextFrame", &[])?;
    let range = s.obj(&frame, "TextRange", &[])?;
    let mut fixed = false;
    if s.text(&range, "Text").is_ok_and(|t| t.trim().is_empty()) {
        s.put(&range, "Text", Val::Str(item.text.replace('\n', "\r")))?;
        if s.text(&range, "Text").is_ok_and(|t| t.trim().is_empty()) {
            return Ok(Outcome::Empty);
        }
        fixed = true;
    }
    let font = s.obj(&range, "Font", &[])?;
    // Смешанное или неизвестное значение приходит отрицательным: тогда считаем текст обычным.
    let size = s.number(&font, "Size").ok().filter(|v| *v >= 1.0);
    let need = if size.is_some_and(|v| v >= 18.0) {
        contrast::LARGE_TEXT
    } else {
        contrast::NORMAL_TEXT
    };
    let color = s.obj(&font, "Color", &[])?;
    if let Ok(value) = s.number(&color, "RGB") {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let ink = contrast::swap(value.max(0.0) as u32);
        if contrast::worst(ink, back) < need {
            let better = contrast::swap(contrast::ink(back));
            s.put(&color, "RGB", Val::Int(better.cast_signed()))?;
            fixed = true;
        }
    }
    if let Some(size) = size
        && shrink(s, &item.shape, &range, &font, size, item.height)?
    {
        fixed = true;
    }
    Ok(if fixed { Outcome::Fixed } else { Outcome::Fine })
}

/// Уменьшать кегль, пока текст не войдёт в рамку.
fn shrink<C: Com>(
    s: &Session<'_, C>,
    shape: &C::Obj,
    range: &C::Obj,
    font: &C::Obj,
    mut size: f64,
    height: Option<f64>,
) -> Res<bool> {
    let Some(height) = height.or_else(|| s.number(shape, "Height").ok()) else {
        return Ok(false);
    };
    let mut changed = false;
    while size > SMALLEST
        && s.number(range, "BoundHeight")
            .is_ok_and(|h| h > height + SLACK)
    {
        size = (size * TIGHTER).floor().max(SMALLEST);
        s.put(font, "Size", Val::Num(size))?;
        changed = true;
    }
    Ok(changed)
}
