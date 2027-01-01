//! Холст словами: коротко, для мозга. Места в процентах листа, чтобы не зависеть от масштаба.

use std::fmt::Write as _;
use std::ops::Range;

use alfred_desktop::{UiRect, WindowFrame};

use crate::label::{Label, matched};
use crate::segment::{Canvas, Color, Form, Frame, look};

/// Столбцы и строки кадра, которые занимает область экрана. `None`: область вне кадра.
fn spans(window: &WindowFrame, area: UiRect) -> Option<(Range<usize>, Range<usize>)> {
    let at = |v: i32, origin: i32, max: usize| usize::try_from(v - origin).unwrap_or(0).min(max);
    let height = window.bgrx.len() / 4 / window.width.max(1);
    let (x0, x1) = (
        at(area.left, window.rect.left, window.width),
        at(area.right, window.rect.left, window.width),
    );
    let (y0, y1) = (
        at(area.top, window.rect.top, height),
        at(area.bottom, window.rect.top, height),
    );
    (x1 > x0 && y1 > y0).then_some((x0..x1, y0..y1))
}

/// Яркости области `area` кадра без уменьшения и ширина строки: сверить два снимка листа.
#[must_use]
pub fn luma_at(window: &WindowFrame, area: UiRect) -> Option<(usize, Vec<u8>)> {
    let (xs, ys) = spans(window, area)?;
    let mut out = Vec::with_capacity(xs.len() * ys.len());
    for y in ys {
        let row = &window.bgrx[(y * window.width + xs.start) * 4..(y * window.width + xs.end) * 4];
        out.extend(row.as_chunks::<4>().0.iter().map(|[b, g, r, _]| {
            let l = u32::from(*b) + 6 * u32::from(*g) + 3 * u32::from(*r);
            u8::try_from(l / 10).unwrap_or(u8::MAX)
        }));
    }
    Some((xs.len(), out))
}

/// Разобрать область `area` (в пикселях экрана) кадра окна. Места в ответе тоже экранные.
#[must_use]
pub fn look_at(window: &WindowFrame, area: UiRect) -> Option<Canvas> {
    let (xs, ys) = spans(window, area)?;
    let (x0, x1, y0) = (xs.start, xs.end, ys.start);
    let mut rgb = Vec::with_capacity(xs.len() * ys.len() * 3);
    for y in ys {
        let row = &window.bgrx[(y * window.width + x0) * 4..(y * window.width + x1) * 4];
        rgb.extend(
            row.as_chunks::<4>()
                .0
                .iter()
                .flat_map(|p| [p[2], p[1], p[0]]),
        );
    }
    let mut canvas = look(&Frame {
        width: x1 - x0,
        rgb: &rgb,
    })?;
    let (dx, dy) = (
        window.rect.left + i32::try_from(x0).ok()?,
        window.rect.top + i32::try_from(y0).ok()?,
    );
    let shift = |r: &mut UiRect| {
        r.left += dx;
        r.right += dx;
        r.top += dy;
        r.bottom += dy;
    };
    shift(&mut canvas.sheet);
    canvas.items.iter_mut().for_each(|i| shift(&mut i.rect));
    Some(canvas)
}

const fn word(form: Form) -> &'static str {
    match form {
        Form::Rect => "прямоугольник",
        Form::Oval => "овал",
        Form::Line => "линия",
        Form::Text => "надпись",
        Form::Shape => "фигура",
    }
}

/// Ближайшее слово для цвета: слабой модели оно понятнее числа.
fn color_word(c: Color) -> &'static str {
    let (r, g, b) = (i32::from(c.0), i32::from(c.1), i32::from(c.2));
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    if max - min < 28 {
        return match max {
            0..=60 => "чёрный",
            61..=225 => "серый",
            _ => "белый",
        };
    }
    let span = max - min;
    let hue = if max == r {
        (60 * (g - b) / span + 360) % 360
    } else if max == g {
        120 + 60 * (b - r) / span
    } else {
        240 + 60 * (r - g) / span
    };
    match hue {
        15..=44 if max < 160 => "коричневый",
        15..=44 => "оранжевый",
        45..=69 => "жёлтый",
        70..=169 => "зелёный",
        170..=199 => "голубой",
        200..=259 => "синий",
        260..=299 => "фиолетовый",
        300..=339 => "розовый",
        _ => "красный",
    }
}

/// Чужие слова одной строкой: без переводов строк, кавычек блока и управляющих знаков.
fn quoted(text: &str) -> String {
    let mut out = String::from("«");
    for word in text.split_whitespace() {
        if out.len() > "«".len() {
            out.push(' ');
        }
        out.extend(word.chars().filter(|c| !c.is_control()).map(|c| match c {
            '«' | '»' | '<' | '>' => '"',
            c => c,
        }));
    }
    out.push('»');
    out
}

/// Описание не длиннее `max` знаков вместе с подписями: крупное не теряется, лишнее считается.
#[must_use]
pub fn describe(canvas: &Canvas, labels: &[Label], max: usize) -> String {
    let s = &canvas.sheet;
    let (w, h) = ((s.right - s.left).max(1), (s.bottom - s.top).max(1));
    let mut out = format!("лист {} {}", color_word(canvas.ground), canvas.ground);
    let found = matched(canvas, labels);
    let mut lines: Vec<(i64, i32, i32, String)> = Vec::new();
    let mut add = |what: String, r: &UiRect| {
        let (iw, ih) = (r.right - r.left, r.bottom - r.top);
        let line = format!(
            "\n{what}: слева {}%, сверху {}%, размер {}×{}%",
            (r.left - s.left) * 100 / w,
            (r.top - s.top) * 100 / h,
            (iw * 100 / w).max(1),
            (ih * 100 / h).max(1),
        );
        lines.push((i64::from(iw) * i64::from(ih), r.top, r.left, line));
    };
    let mark = |l: &Label| if l.selected { " (выделен)" } else { "" };
    for ((i, name), covered) in canvas.items.iter().zip(&found.names).zip(&found.covered) {
        if *covered {
            continue;
        }
        let mut what = format!("{} {} {}", word(i.form), color_word(i.color), i.color);
        if let Some(l) = name {
            let _ = write!(what, " {}{}", quoted(&l.text), mark(l));
        }
        add(what, &i.rect);
    }
    for l in found.alone {
        add(format!("{}{}", quoted(&l.text), mark(l)), &l.rect);
    }
    if lines.is_empty() {
        out.push_str(", пустой");
        return out;
    }
    lines.sort_unstable_by_key(|l| std::cmp::Reverse(l.0));
    let total = lines.len();
    let mut used = out.chars().count() + 20;
    lines.retain(|(_, _, _, l)| {
        let len = l.chars().count();
        let fits = used + len <= max;
        used += if fits { len } else { 0 };
        fits
    });
    let left = total - lines.len();
    lines.sort_unstable_by_key(|l| (l.1, l.2));
    for (_, _, _, l) in &lines {
        out.push_str(l);
    }
    if left > 0 {
        let _ = write!(out, "\nи ещё: {left}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn area_of_a_window_is_told_in_percent_of_the_sheet() {
        // Окно стоит не в начале экрана; лист занимает его нижнюю часть.
        let rect = UiRect {
            left: 300,
            top: 100,
            right: 700,
            bottom: 400,
        };
        let mut bgrx = Vec::new();
        for y in 0..300 {
            for x in 0..400 {
                let shape = (100..200).contains(&x) && (150..250).contains(&y);
                bgrx.extend(if shape { [200, 60, 20, 0] } else { [255; 4] });
            }
        }
        let window = WindowFrame {
            rect,
            width: 400,
            bgrx,
        };
        let area = UiRect { top: 200, ..rect };
        let canvas = look_at(&window, area);
        assert_eq!(canvas.as_ref().map(|c| c.items[0].rect.left), Some(400));
        let name = |left: i32, top: i32, text: &str| Label {
            rect: UiRect {
                left,
                top,
                right: left + 100,
                bottom: top + 100,
            },
            text: text.into(),
            selected: left == 400,
        };
        // Имя фигуры от программы, строка в пустом месте листа и подпись мимо холста.
        let labels = [
            name(400, 250, "Блок\n«1»"),
            name(550, 280, "Итог"),
            name(552, 281, "итог"),
            name(0, 0, "Лента"),
        ];
        let text = canvas.map_or_else(String::new, |c| describe(&c, &labels, 400));
        assert_eq!(
            text,
            "лист белый #FFFFFF\nпрямоугольник синий #143CC8 «Блок \"1\"» (выделен): слева 25%, сверху 25%, размер 25×50%\n«Итог»: слева 62%, сверху 40%, размер 25×50%"
        );
    }
}
