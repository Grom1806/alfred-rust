//! Ответ мозга с SVG: вырезать SVG из текста, проверить разборщиком, при сбое один повтор.

use crate::svg::SvgError;

/// Почему рисунка нет.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GenError {
    /// Мозг не ответил.
    NoAnswer,
    /// Ответ не прошёл проверку и после повтора.
    Invalid(SvgError),
}

/// Вырезать SVG из ответа: от первого `<svg` до последнего `</svg>` (ограды markdown и пояснения
/// вокруг отбрасываются).
#[must_use]
pub fn extract_svg(reply: &str) -> Option<&str> {
    let start = reply.find("<svg")?;
    let end_tag = "</svg>";
    let end = reply.rfind(end_tag)? + end_tag.len();
    (end > start).then(|| &reply[start..end])
}

/// Получить и проверить SVG. `ask(None)` — первая просьба, `ask(Some(причина))` — повтор с
/// причиной отказа. `check` разбирает или рендерит. Возвращает текст SVG и итог проверки.
///
/// # Errors
/// [`GenError`]: мозг молчит или оба ответа непригодны.
pub fn generate<T>(
    ask: &mut dyn FnMut(Option<&str>) -> Option<String>,
    check: &dyn Fn(&str) -> Result<T, SvgError>,
) -> Result<(String, T), GenError> {
    let mut why: Option<String> = None;
    let mut last = SvgError::Empty;
    for _ in 0..2 {
        let reply = ask(why.as_deref()).ok_or(GenError::NoAnswer)?;
        let checked = extract_svg(&reply)
            .ok_or(SvgError::Syntax("reply has no <svg> element"))
            .and_then(|svg| check(svg).map(|done| (svg.to_owned(), done)));
        match checked {
            Ok(done) => return Ok(done),
            Err(e) => {
                why = Some(e.to_string());
                last = e;
            }
        }
    }
    Err(GenError::Invalid(last))
}
