//! Чистое ли место под точкой листа: туда можно щёлкнуть, не задев нарисованную кнопку.

use alfred_desktop::{UiRect, WindowFrame};

use crate::segment::{Canvas, Color, MAX_ITEMS, MIN_PIXELS, STEP};

/// Столько точек вокруг щелчка должно быть одного цвета.
const AROUND: i32 = 8;

fn inside(r: &UiRect, (x, y): (i32, i32)) -> bool {
    (r.left..r.right).contains(&x) && (r.top..r.bottom).contains(&y)
}

fn pixel(window: &WindowFrame, (x, y): (i32, i32)) -> Option<Color> {
    let column = usize::try_from(x - window.rect.left)
        .ok()
        .filter(|c| *c < window.width)?;
    let row = usize::try_from(y - window.rect.top).ok()?;
    let at = (row * window.width + column) * 4;
    let p = window.bgrx.get(at..at + 3)?;
    Some(Color(p[2], p[1], p[0]))
}

/// Чистый ли лист под точкой экрана `at` или ровная фигура, в которой нет ни слова, ни знака. Фигура
/// со словом или знаком бывает кнопкой, которую программа нарисовала сама. Вне листа чистого нет.
#[must_use]
pub fn clear_at(window: &WindowFrame, canvas: &Canvas, at: (i32, i32)) -> bool {
    if !inside(&canvas.sheet, at) {
        return false;
    }
    let Some(own) = pixel(window, at) else {
        return false;
    };
    let same = |p| pixel(window, p).is_none_or(|c| c.near(own, STEP));
    let (x, y) = at;
    let even = (y - AROUND..=y + AROUND)
        .flat_map(|y| (x - AROUND..=x + AROUND).map(move |x| (x, y)))
        .all(same);
    let area = |r: &UiRect| i64::from(r.right - r.left) * i64::from(r.bottom - r.top);
    even && canvas
        .items
        .iter()
        .map(|i| &i.rect)
        .filter(|r| inside(r, at))
        .min_by_key(|r| area(r))
        .map_or_else(
            // Список полон, мелкое в него не влезло: чистым тогда считаем только цвет самого листа.
            || canvas.items.len() < MAX_ITEMS || own.near(canvas.ground, STEP),
            |shape| plain(shape, at, &same),
        )
}

/// Разлить цвет от точки по фигуре: нет ли внутри дыр, то есть букв и знаков.
fn plain(shape: &UiRect, at: (i32, i32), same: &impl Fn((i32, i32)) -> bool) -> bool {
    let width = usize::try_from(shape.right - shape.left).unwrap_or(0);
    let height = usize::try_from(shape.bottom - shape.top).unwrap_or(0);
    let index = |(x, y): (i32, i32)| {
        let column = usize::try_from(x - shape.left).unwrap_or(0);
        usize::try_from(y - shape.top).unwrap_or(0) * width + column
    };
    let mut seen = vec![false; width * height];
    let mut next = vec![at];
    seen[index(at)] = true;
    while let Some((x, y)) = next.pop() {
        for p in [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)] {
            if inside(shape, p) && !seen[index(p)] && same(p) {
                seen[index(p)] = true;
                next.push(p);
            }
        }
    }
    let holes: usize = seen
        .chunks(width.max(1))
        .filter_map(|row| {
            let (first, last) = (row.iter().position(|s| *s)?, row.iter().rposition(|s| *s)?);
            Some(row[first..=last].iter().filter(|s| !**s).count())
        })
        .sum();
    holes < MIN_PIXELS as usize
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::look_at;

    /// На пёстром листе в список влезает не всё: пропавшая кнопка чистым местом не становится.
    #[test]
    fn a_button_that_did_not_fit_the_list_is_not_an_empty_place() {
        let (w, h) = (1200_i32, 1000_i32);
        let place = |i: i32| (20 + (i % 10) * 115, 20 + (i / 10) * 120);
        let mut bgrx = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let on = (0..80).any(|i| {
                    let (l, t) = place(i);
                    (l..l + 90).contains(&x) && (t..t + 80).contains(&y)
                });
                let sign = (0..80).any(|i| {
                    let (l, t) = place(i);
                    (l + 10..l + 25).contains(&x) && (t + 10..t + 25).contains(&y)
                });
                let shade = if on && !sign { 90 } else { 255 };
                bgrx.extend([shade, shade, shade, 0]);
            }
        }
        let rect = UiRect {
            left: 0,
            top: 0,
            right: w,
            bottom: h,
        };
        let frame = WindowFrame {
            rect,
            width: 1200,
            bgrx,
        };
        let canvas = look_at(&frame, rect).unwrap_or_else(|| unreachable!("лист есть"));
        for i in 0..80 {
            let (l, t) = place(i);
            assert!(!clear_at(&frame, &canvas, (l + 60, t + 50)), "{i}");
        }
        assert!(clear_at(&frame, &canvas, (10, 990)));
    }

    /// Щёлкать можно по чистому листу и внутри пустой фигуры; фигура со словами или знаком это
    /// может быть кнопка, которую программа нарисовала сама.
    #[test]
    fn an_empty_place_differs_from_a_drawn_button() {
        let area = |left, top, right, bottom| UiRect {
            left,
            top,
            right,
            bottom,
        };
        let whole = area(0, 0, 600, 400);
        let mut bgrx = vec![255_u8; 600 * 400 * 4];
        let mut fill = |r: UiRect, c: [u8; 4]| {
            for (i, p) in bgrx.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let (x, y) = (
                    i32::try_from(i % 600).unwrap_or(0),
                    i32::try_from(i / 600).unwrap_or(0),
                );
                if inside(&r, (x, y)) {
                    *p = c;
                }
            }
        };
        fill(area(50, 50, 200, 150), [40, 40, 200, 0]);
        // Кнопка со знаком.
        fill(area(300, 50, 500, 150), [200, 90, 30, 0]);
        fill(area(320, 80, 350, 110), [255; 4]);
        // Пустой контур.
        fill(area(50, 200, 250, 350), [0; 4]);
        fill(area(54, 204, 246, 346), [255; 4]);
        let frame = WindowFrame {
            rect: whole,
            width: 600,
            bgrx,
        };
        let Some(canvas) = look_at(&frame, whole) else {
            unreachable!("лист есть")
        };
        for (at, clear) in [
            ((400, 300), true),
            ((120, 100), true),
            ((150, 280), true),
            ((450, 100), false),
            ((200, 100), false),
            ((900, 100), false),
        ] {
            assert_eq!(clear_at(&frame, &canvas, at), clear, "{at:?}");
        }
    }
}
