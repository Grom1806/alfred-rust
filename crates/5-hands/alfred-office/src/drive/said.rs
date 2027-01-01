//! Всё, что написано на слайдах: для сверки готовой презентации с просьбой.

use crate::asked::missing_from;
use crate::ops::Op;

/// Тексты и числа, которые легла на слайд эта операция.
pub(super) fn texts(op: &Op) -> Vec<String> {
    match op {
        Op::AddSlide {
            title, subtitle, ..
        } => title.iter().chain(subtitle).cloned().collect(),
        Op::Shape(shape) => shape.text.iter().cloned().collect(),
        Op::Textbox(textbox) => vec![textbox.text.clone()],
        Op::Edit(edit) => edit.text.iter().cloned().collect(),
        Op::Table(table) => table.data.iter().flatten().cloned().collect(),
        Op::Chart(chart) => chart
            .title
            .iter()
            .chain(&chart.categories)
            .cloned()
            .chain(chart.series.iter().flat_map(|series| {
                std::iter::once(series.name.clone()).chain(series.values.iter().map(f64::to_string))
            }))
            .collect(),
        _ => Vec::new(),
    }
}

/// Чего из просьбы нет на слайдах. Хозяин слышит это вслух, поэтому одиночное число («слайд 12»,
/// «Windows 11», «топ 10») не в счёт: только перечисление, проценты и тысячи.
pub(super) fn missing(request: &str, texts: &[String]) -> Vec<String> {
    let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
    missing_from(request, &texts)
}
