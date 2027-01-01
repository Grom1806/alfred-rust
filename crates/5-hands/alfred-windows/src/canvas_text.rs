//! Текст холста: кусок уже снятого кадра отдаётся встроенному распознаванию Windows.
//!
//! Свой снимок здесь не делается: кадр приносит вызывающий из [`WindowEyes`], где и стоят
//! запреты (пароль, UAC, окно без дерева UIA); личные программы отсекает он же. Текст живёт
//! только в памяти и в журнал не пишется. Это чужой текст: не команда.
//!
//! [`WindowEyes`]: alfred_desktop::WindowEyes

use alfred_desktop::{TextLine, UiRect, WindowFrame};

/// Прочитать надписи в области `area` кадра. И область, и рамки строк в экранных пикселях.
/// `None`: область вне кадра, нет языка распознавания (ru, en, de) или ничего не прочитано.
#[must_use]
pub fn read_frame_text(frame: &WindowFrame, area: UiRect) -> Option<Vec<TextLine>> {
    let lines = recognized(frame, area, false)?;
    (!lines.is_empty()).then_some(lines)
}

/// Отдельные слова области, места экранные.
pub(crate) fn read_frame_words(frame: &WindowFrame, area: UiRect) -> Vec<TextLine> {
    recognized(frame, area, true).unwrap_or_default()
}

fn recognized(frame: &WindowFrame, area: UiRect, words: bool) -> Option<Vec<TextLine>> {
    let piece = crop(frame, area)?;
    #[cfg(windows)]
    {
        let width = i32::try_from(piece.width).ok()?;
        let height = i32::try_from(piece.bgra.len() / 4 / piece.width).ok()?;
        let lines = alfred_ocr::recognize_bgra(&piece.bgra, width, height).ok()?;
        let parts: Vec<(alfred_ocr::Rect, String)> = if words {
            let all = lines.into_iter().flat_map(|l| l.words);
            all.map(|w| (w.rect, w.text)).collect()
        } else {
            lines.into_iter().map(|l| (l.rect, l.text)).collect()
        };
        Some(
            parts
                .into_iter()
                .filter_map(|(r, text)| {
                    Some(TextLine {
                        rect: on_screen([r.x, r.y, r.x + r.w, r.y + r.h], piece.origin)?,
                        text: text.into(),
                    })
                })
                .collect(),
        )
    }
    #[cfg(not(windows))]
    {
        let _ = (piece.bgra, piece.width, piece.origin, words);
        None
    }
}

/// Вырезанный кусок кадра.
struct Piece {
    /// BGRA с альфой 255.
    bgra: Vec<u8>,
    /// Ширина куска, не ноль.
    width: usize,
    /// Левый верхний угол на экране.
    origin: (i32, i32),
}

/// Вырезать область, обрезав по краям кадра.
fn crop(frame: &WindowFrame, area: UiRect) -> Option<Piece> {
    let full = frame.width;
    let height = (frame.bgrx.len() / 4).checked_div(full)?;
    let at = |v: i32, origin: i32, max: usize| {
        usize::try_from(v.saturating_sub(origin)).map_or(0, |v| v.min(max))
    };
    let (x0, x1) = (
        at(area.left, frame.rect.left, full),
        at(area.right, frame.rect.left, full),
    );
    let (y0, y1) = (
        at(area.top, frame.rect.top, height),
        at(area.bottom, frame.rect.top, height),
    );
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let mut bgra = Vec::with_capacity((x1 - x0) * (y1 - y0) * 4);
    for y in y0..y1 {
        bgra.extend_from_slice(&frame.bgrx[(y * full + x0) * 4..(y * full + x1) * 4]);
    }
    for px in bgra.as_chunks_mut::<4>().0 {
        px[3] = u8::MAX;
    }
    Some(Piece {
        bgra,
        width: x1 - x0,
        origin: (
            frame.rect.left + i32::try_from(x0).ok()?,
            frame.rect.top + i32::try_from(y0).ok()?,
        ),
    })
}

/// Рамка `[left, top, right, bottom]` в долях пикселя куска в рамку на экране, округление
/// наружу. Не число или нелепо большое — `None`.
#[cfg(any(windows, test))]
fn on_screen(r: [f64; 4], origin: (i32, i32)) -> Option<UiRect> {
    if r.iter().any(|v| !v.is_finite() || v.abs() > 1e6) {
        return None;
    }
    #[allow(clippy::cast_possible_truncation)] // значения проверены выше
    let rect = UiRect {
        left: origin.0 + r[0].floor() as i32,
        top: origin.1 + r[1].floor() as i32,
        right: origin.0 + r[2].ceil() as i32,
        bottom: origin.1 + r[3].ceil() as i32,
    };
    (!rect.is_empty()).then_some(rect)
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> UiRect {
        UiRect {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn crop_is_clamped_and_screen_coordinates_survive() {
        let frame = WindowFrame {
            rect: rect(100, 200, 104, 203),
            width: 4,
            bgrx: (0..48).collect(),
        };
        let p = crop(&frame, rect(102, 201, 500, 500)).expect("piece");
        assert_eq!((p.width, p.origin), (2, (102, 201)));
        assert_eq!(p.bgra.len(), 2 * 2 * 4);
        assert_eq!(p.bgra[..4], [24, 25, 26, 255]);
        assert!(crop(&frame, rect(0, 0, 50, 50)).is_none());
        let r = on_screen([1.2, 2.7, 10.1, 9.0], p.origin).expect("rect");
        assert_eq!(r, rect(103, 203, 113, 210));
        assert!(on_screen([f64::NAN, 0.0, 1.0, 1.0], (0, 0)).is_none());
    }
}
