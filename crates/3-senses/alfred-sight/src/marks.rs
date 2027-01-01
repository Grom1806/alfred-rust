//! Номера на снимке: где в окне то, что можно нажать, и как подписать это числами.
//!
//! Места кнопок, известные программе, приносит вызывающий. [`spots`] находит остальные по картинке:
//! значки, надписи и пустые поля это островки перепадов яркости, отделённые ровным фоном. Что именно
//! нарисовано, здесь не решается: номер лишь даёт мозгу назвать место, не измеряя его глазами.

use alfred_desktop::{UiRect, WindowFrame};

/// Перепад между соседними пикселями, с которого начинается край, на канал.
const EDGE: u8 = 24;
/// Прямая длиннее этого — рамка или разделитель, а не часть значка: по осям x и y.
const LINE: (usize, usize) = (48, 28);
/// Пробел внутри одного островка: по x (между словами) и по y (точка над буквой).
const GAP: (usize, usize) = (6, 3);
/// Меньше этого островок не нажимают.
const SMALL: (i32, i32) = (5, 9);
/// Высота пустой рамки: от поля ввода до крупной кнопки.
const FIELD: (i32, i32) = (14, 110);
/// Стороны рамки поля расходятся не больше (скруглённые углы).
const CORNER: i32 = 6;

/// Островки кадра, похожие на кнопки, надписи и поля; места экранные, сверху вниз. Те, что уже
/// закрыты местами из `known`, пропускаются; больше `most` не отдаётся.
#[must_use]
pub fn spots(frame: &WindowFrame, known: &[UiRect], most: usize) -> Vec<UiRect> {
    let width = frame.width;
    if width < 2 || frame.bgrx.len() < width * 8 {
        return Vec::new();
    }
    let height = frame.bgrx.len() / 4 / width;
    let (mut edges, lines) = edges(&frame.bgrx, width, height);
    let mut found = islands(&mut edges, width, height);
    let (wide, tall) = (int(width) / 3, int(height) / 3);
    found.retain(|r| {
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        w.min(h) >= SMALL.0 && w.max(h) >= SMALL.1 && w <= wide && h <= tall
    });
    for field in fields(&lines) {
        if !found.iter().any(|r| centered(field, *r)) {
            found.push(field);
        }
    }
    let mut out: Vec<UiRect> = found
        .into_iter()
        .map(|r| shift(r, frame.rect.left, frame.rect.top))
        .filter(|r| !known.iter().any(|k| centered(*k, *r) || centered(*r, *k)))
        .collect();
    out.sort_by_key(|r| (r.top, r.left));
    out.truncate(most);
    out
}

/// Лежит ли середина `inner` внутри `outer`.
fn centered(outer: UiRect, inner: UiRect) -> bool {
    let x = i32::midpoint(inner.left, inner.right);
    let y = i32::midpoint(inner.top, inner.bottom);
    x >= outer.left && x < outer.right && y >= outer.top && y < outer.bottom
}

fn int(v: usize) -> i32 {
    i32::try_from(v).unwrap_or(i32::MAX)
}

const fn shift(r: UiRect, dx: i32, dy: i32) -> UiRect {
    UiRect {
        left: r.left + dx,
        top: r.top + dy,
        right: r.right + dx,
        bottom: r.bottom + dy,
    }
}

/// Горизонтальная прямая: строка, начало и конец.
type Line = (usize, usize, usize);

/// Края без рамок и сами горизонтальные прямые.
fn edges(bgrx: &[u8], width: usize, height: usize) -> (Vec<bool>, Vec<Line>) {
    let px = bgrx.as_chunks::<4>().0;
    let differ = |a: usize, b: usize| {
        px[a][..3]
            .iter()
            .zip(&px[b][..3])
            .any(|(a, b)| a.abs_diff(*b) > EDGE)
    };
    let mut out = vec![false; width * height];
    let mut lines = Vec::new();
    for y in 0..height - 1 {
        let mut from = 0;
        for x in 0..=width {
            if x < width && differ(y * width + x, (y + 1) * width + x) {
                continue;
            }
            if x - from >= LINE.0 {
                lines.push((y, from, x));
            } else {
                out[y * width + from..y * width + x].fill(true);
            }
            from = x + 1;
        }
    }
    for x in 0..width - 1 {
        let mut from = 0;
        for y in 0..=height {
            if y < height && differ(y * width + x, y * width + x + 1) {
                continue;
            }
            if y - from < LINE.1 {
                for y in from..y {
                    out[y * width + x] = true;
                }
            }
            from = y + 1;
        }
    }
    (out, lines)
}

/// Связные островки краёв с допуском [`GAP`]; `edges` при этом гасятся.
fn islands(edges: &mut [bool], width: usize, height: usize) -> Vec<UiRect> {
    let mut out = Vec::new();
    let mut queue = Vec::new();
    for start in 0..edges.len() {
        if !std::mem::take(&mut edges[start]) {
            continue;
        }
        let (x, y) = (start % width, start / width);
        let mut r = (x, y, x, y);
        queue.push((x, y));
        while let Some((x, y)) = queue.pop() {
            r = (r.0.min(x), r.1.min(y), r.2.max(x), r.3.max(y));
            let (x0, x1) = (x.saturating_sub(GAP.0), (x + GAP.0).min(width - 1));
            for ny in y.saturating_sub(GAP.1)..=(y + GAP.1).min(height - 1) {
                for nx in x0..=x1 {
                    if std::mem::take(&mut edges[ny * width + nx]) {
                        queue.push((nx, ny));
                    }
                }
            }
        }
        out.push(UiRect {
            left: int(r.0),
            top: int(r.1),
            right: int(r.2) + 1,
            bottom: int(r.3) + 1,
        });
    }
    out
}

/// Пустые рамки высотой с поле ввода: верхняя и нижняя прямая друг под другом.
fn fields(lines: &[Line]) -> Vec<UiRect> {
    let mut out: Vec<UiRect> = Vec::new();
    for (i, &(top, left, right)) in lines.iter().enumerate() {
        let (left, right) = (int(left), int(right));
        let below = lines[i + 1..]
            .iter()
            .take_while(|l| int(l.0 - top) <= FIELD.1)
            .find(|l| {
                int(l.0 - top) >= FIELD.0
                    && int(l.1).abs_diff(left) <= CORNER.unsigned_abs()
                    && int(l.2).abs_diff(right) <= CORNER.unsigned_abs()
            });
        if let Some(b) = below {
            let r = UiRect {
                left,
                top: int(top),
                right,
                bottom: int(b.0) + 1,
            };
            if !out.iter().any(|o| same(*o, r)) {
                out.push(r);
            }
        }
    }
    out
}

/// Одна и та же рамка: линия толщиной в два пикселя даёт её дважды.
fn same(a: UiRect, b: UiRect) -> bool {
    [
        (a.left, b.left),
        (a.top, b.top),
        (a.right, b.right),
        (a.bottom, b.bottom),
    ]
    .iter()
    .all(|(a, b)| a.abs_diff(*b) <= CORNER.unsigned_abs())
}

/// Длинная сторона снимка с номерами: мельче цифры уже не читаются, крупнее мозг уменьшит сам.
const SIDE: usize = 1568;

/// Кадр картинкой BGR с номерами у экранных мест `tags`, её ширина и высота.
#[must_use]
pub fn numbered(frame: &WindowFrame, tags: &[(u16, UiRect)]) -> (Vec<u8>, usize, usize) {
    let (mut bgr, width, height) = shrink(&frame.bgrx, frame.width, SIDE);
    let (from, to) = (int(frame.width.max(1)), int(width));
    let scale = |v: i32, origin: i32| (v - origin) * to / from;
    let places: Vec<(u16, UiRect)> = tags
        .iter()
        .map(|(n, r)| {
            let at = UiRect {
                left: scale(r.left, frame.rect.left),
                top: scale(r.top, frame.rect.top),
                right: scale(r.right, frame.rect.left),
                bottom: scale(r.bottom, frame.rect.top),
            };
            (*n, at)
        })
        .collect();
    paint(&mut bgr, width, &places);
    (bgr, width, height)
}

/// BGRX шириной `width` в BGR с длинной стороной не больше `max` (усреднение квадратами).
#[must_use]
pub fn shrink(bgrx: &[u8], width: usize, max: usize) -> (Vec<u8>, usize, usize) {
    let height = bgrx.len() / 4 / width;
    let long = width.max(height);
    let (w, h) = if long > max {
        ((width * max / long).max(1), (height * max / long).max(1))
    } else {
        (width, height)
    };
    let mut out = Vec::with_capacity(w * h * 3);
    for y in 0..h {
        let (y0, y1) = (y * height / h, (y + 1) * height / h);
        for x in 0..w {
            let (x0, x1) = (x * width / w, (x + 1) * width / w);
            let mut sum = [0usize; 3];
            for sy in y0..y1 {
                for p in bgrx[(sy * width + x0) * 4..(sy * width + x1) * 4]
                    .as_chunks::<4>()
                    .0
                {
                    for (s, &c) in sum.iter_mut().zip(p) {
                        *s += usize::from(c);
                    }
                }
            }
            let n = (y1 - y0) * (x1 - x0);
            out.extend(sum.map(|s| u8::try_from(s / n).unwrap_or(u8::MAX)));
        }
    }
    (out, w, h)
}

/// Цифры 5×7, строка это пять младших бит.
const DIGITS: [[u8; 7]; 10] = [
    [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
    [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
    [0x0E, 0x11, 0x01, 0x06, 0x08, 0x10, 0x1F],
    [0x1F, 0x02, 0x04, 0x06, 0x01, 0x11, 0x0E],
    [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
    [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
    [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E],
    [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
    [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
    [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C],
];
/// Высота ярлыка с полями.
const TAG: i32 = 9;
/// Ярлык чёрным по жёлтому, BGR.
const PAPER: [u8; 3] = [0, 230, 255];

/// Подписать места их числами прямо на картинке BGR шириной `width`. Места в пикселях картинки.
/// Ярлык встаёт рядом с местом, туда, где закрывает меньше чужого.
fn paint(bgr: &mut [u8], width: usize, places: &[(u16, UiRect)]) {
    let Some(height) = (bgr.len() / 3).checked_div(width) else {
        return;
    };
    let (w, h) = (int(width), int(height));
    let mut tags: Vec<UiRect> = Vec::with_capacity(places.len());
    for (n, p) in places {
        let text = n.to_string();
        let long = int(text.len()) * 6 + 1;
        let middle = i32::midpoint(p.top, p.bottom) - TAG / 2;
        let tag = [
            (p.left, p.top - TAG),
            (p.left, p.bottom),
            (p.left - long, middle),
            (p.right, middle),
            (p.left, p.top),
        ]
        .into_iter()
        .map(|(x, y)| {
            let (left, top) = (x.min(w - long).max(0), y.min(h - TAG).max(0));
            UiRect {
                left,
                top,
                right: left + long,
                bottom: top + TAG,
            }
        })
        .min_by_key(|t| {
            let hidden: i32 = places.iter().map(|(_, p)| common(*t, *p)).sum();
            let tangled: i32 = tags.iter().map(|o| common(*t, *o)).sum();
            hidden + tangled * 8
        });
        let Some(tag) = tag else { continue };
        stamp(bgr, width, tag, &text);
        tags.push(tag);
    }
}

/// Общая площадь.
fn common(a: UiRect, b: UiRect) -> i32 {
    let w = a.right.min(b.right) - a.left.max(b.left);
    let h = a.bottom.min(b.bottom) - a.top.max(b.top);
    w.max(0) * h.max(0)
}

fn stamp(bgr: &mut [u8], width: usize, tag: UiRect, text: &str) {
    let mut set = |x: i32, y: i32, color: [u8; 3]| {
        if let (Ok(x), Ok(y)) = (usize::try_from(x), usize::try_from(y))
            && x < width
            && let Some(p) = bgr.get_mut((y * width + x) * 3..(y * width + x) * 3 + 3)
        {
            p.copy_from_slice(&color);
        }
    };
    for y in tag.top..tag.bottom {
        for x in tag.left..tag.right {
            set(x, y, PAPER);
        }
    }
    for (left, digit) in (tag.left + 1..).step_by(6).zip(text.bytes()) {
        let glyph = DIGITS[usize::from(digit - b'0') % 10];
        for (y, row) in (tag.top + 1..).zip(glyph) {
            for (x, bit) in (left..).zip([16, 8, 4, 2, 1]) {
                if row & bit != 0 {
                    set(x, y, [0; 3]);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Белый кадр 400×200 с чёрными прямоугольниками.
    fn frame(black: &[UiRect]) -> WindowFrame {
        let mut bgrx = vec![255; 400 * 200 * 4];
        for r in black {
            for y in r.top..r.bottom {
                for x in r.left..r.right {
                    let at = usize::try_from((y * 400 + x) * 4).unwrap_or(0);
                    bgrx[at..at + 3].fill(0);
                }
            }
        }
        WindowFrame {
            rect: r(100, 50, 500, 250),
            width: 400,
            bgrx,
        }
    }

    const fn r(left: i32, top: i32, right: i32, bottom: i32) -> UiRect {
        UiRect {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn icons_words_and_empty_fields_are_found_and_known_buttons_are_not() {
        let shot = frame(&[
            // Два значка и надпись из двух близких кусков.
            r(20, 20, 36, 36),
            r(60, 20, 76, 36),
            r(120, 22, 140, 32),
            r(145, 22, 170, 32),
            // Рамка пустого поля.
            r(20, 100, 220, 101),
            r(20, 130, 220, 131),
            r(20, 100, 21, 131),
            r(219, 100, 220, 131),
        ]);
        let all = spots(&shot, &[], 50);
        assert_eq!(all.len(), 4, "{all:?}");
        for (x, y) in [(128, 78), (168, 78), (245, 77), (220, 165)] {
            assert!(all.iter().any(|s| centered(*s, r(x, y, x + 1, y + 1))));
        }
        // Первый значок программа назвала сама.
        assert_eq!(spots(&shot, &[r(115, 65, 141, 91)], 50).len(), 3);
        assert_eq!(spots(&shot, &[], 2).len(), 2);
    }

    #[test]
    fn a_tag_stands_beside_its_place() {
        let mut bgr = vec![255; 100 * 60 * 3];
        paint(&mut bgr, 100, &[(7, r(40, 20, 60, 40))]);
        let at = |x: usize, y: usize| &bgr[(y * 100 + x) * 3..(y * 100 + x) * 3 + 3];
        assert_eq!(at(40, 11), PAPER);
        assert_eq!(at(50, 30), [255; 3]);
        // Место у самого края и пустая картинка не роняют.
        paint(
            &mut bgr,
            100,
            &[(1, r(0, 0, 100, 60)), (200, r(-5, -5, 3, 3))],
        );
        paint(&mut [], 0, &[(1, r(0, 0, 1, 1))]);
    }

    #[test]
    fn a_big_frame_shrinks_to_the_limit_and_tags_follow() {
        let mut frame = vec![0; 2048 * 1024 * 4];
        frame[0] = 255;
        let (bgr, w, h) = shrink(&frame, 2048, 1024);
        assert_eq!((w, h, bgr.len()), (1024, 512, 1024 * 512 * 3));
        assert_eq!(bgr[0], 63);
        let shot = WindowFrame {
            rect: r(1000, 0, 1000 + 3136, 100),
            width: 3136,
            bgrx: vec![255; 3136 * 100 * 4],
        };
        let (bgr, w, _) = numbered(&shot, &[(1, r(1200, 60, 1240, 90))]);
        assert_eq!(w, SIDE);
        assert_eq!(bgr[(21 * w + 100) * 3..][..3], PAPER);
    }
}
