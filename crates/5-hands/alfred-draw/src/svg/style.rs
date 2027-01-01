//! Стиль, цвет и преобразования: атрибуты тега в краску и матрицу.

use super::{MAX_ABS, Paint, Pt, Rgb, Scan, Style, SubPath, SvgError, Tag, Xf};

pub(super) fn closed(pts: Vec<Pt>) -> SubPath {
    SubPath { pts, closed: true }
}

pub(super) fn attr<'a>(t: &Tag<'a>, name: &str) -> Option<&'a str> {
    t.attrs.iter().find(|(k, _)| *k == name).map(|(_, v)| *v)
}

/// Оформление из атрибутов и из `style="…"` (он сильнее атрибутов).
pub(super) fn apply_style(s: &mut Style, t: &Tag<'_>) {
    let mut set = |key: &str, val: &str| match key {
        "fill" => s.fill = Some(parse_paint(val)),
        "stroke" => s.stroke = Some(parse_paint(val)),
        "stroke-width" => {
            if let Ok(w) = parse_one(val.trim().trim_end_matches("px")) {
                s.width = Some(w.max(0.0));
            }
        }
        _ => {}
    };
    for (k, v) in &t.attrs {
        set(k, v);
    }
    if let Some(css) = attr(t, "style") {
        for decl in css.split(';') {
            if let Some((k, v)) = decl.split_once(':') {
                set(k.trim(), v.trim());
            }
        }
    }
}

pub(super) fn parse_paint(v: &str) -> Paint {
    parse_color(v.trim()).map_or(Paint::None, Paint::Color)
}

/// Цвет: `#rgb`, `#rrggbb`, `rgb(…)`, имена. Всё остальное (`none`, `url(…)`) — не цвет.
pub(super) fn parse_color(v: &str) -> Option<Rgb> {
    if let Some(hex) = v.strip_prefix('#') {
        let d = |i: usize| u8::from_str_radix(hex.get(i..=i)?, 16).ok();
        let b = |i: usize| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok();
        return match hex.len() {
            3 => Some(Rgb(d(0)? * 17, d(1)? * 17, d(2)? * 17)),
            6 => Some(Rgb(b(0)?, b(2)?, b(4)?)),
            _ => None,
        };
    }
    if let Some(args) = v.strip_prefix("rgb(").and_then(|r| r.strip_suffix(')')) {
        let mut it = args.split(',').map(|a| {
            let a = a.trim();
            a.strip_suffix('%').map_or_else(
                || a.parse::<f32>().ok(),
                |p| p.parse::<f32>().ok().map(|x| x * 2.55),
            )
        });
        let mut ch = || {
            it.next()
                .flatten()
                .map(|x| x.clamp(0.0, 255.0).round() as u8)
        };
        return Some(Rgb(ch()?, ch()?, ch()?));
    }
    let named = match v.to_ascii_lowercase().as_str() {
        "black" => Rgb(0, 0, 0),
        "white" => Rgb(255, 255, 255),
        "red" => Rgb(255, 0, 0),
        "green" => Rgb(0, 128, 0),
        "lime" => Rgb(0, 255, 0),
        "blue" => Rgb(0, 0, 255),
        "yellow" => Rgb(255, 255, 0),
        "orange" => Rgb(255, 165, 0),
        "purple" => Rgb(128, 0, 128),
        "pink" => Rgb(255, 192, 203),
        "gray" | "grey" => Rgb(128, 128, 128),
        "silver" => Rgb(192, 192, 192),
        "brown" => Rgb(165, 42, 42),
        "cyan" | "aqua" => Rgb(0, 255, 255),
        "magenta" | "fuchsia" => Rgb(255, 0, 255),
        "navy" => Rgb(0, 0, 128),
        "teal" => Rgb(0, 128, 128),
        "maroon" => Rgb(128, 0, 0),
        "olive" => Rgb(128, 128, 0),
        "gold" => Rgb(255, 215, 0),
        "skyblue" => Rgb(135, 206, 235),
        "tan" => Rgb(210, 180, 140),
        "beige" => Rgb(245, 245, 220),
        _ => return None,
    };
    Some(named)
}

pub(super) fn parse_one(s: &str) -> Result<f32, SvgError> {
    let v: f32 = s.trim().parse().map_err(|_| SvgError::Syntax("number"))?;
    if v.is_finite() && v.abs() <= MAX_ABS {
        Ok(v)
    } else {
        Err(SvgError::Syntax("number out of range"))
    }
}

/// Список чисел через пробелы и запятые.
pub(super) fn parse_numbers(s: &str) -> Result<Vec<f32>, SvgError> {
    let mut sc = Scan::new(s);
    let mut out = Vec::new();
    while !sc.eof() {
        out.push(sc.num()?);
    }
    Ok(out)
}

/// `translate(a[,b])`, `scale(a[,b])` в любом числе; остальное — отказ.
pub(super) fn parse_transform(s: &str) -> Result<Xf, SvgError> {
    let mut xf = Xf::ID;
    let mut rest = s.trim();
    while !rest.is_empty() {
        let open = rest.find('(').ok_or(SvgError::Syntax("transform"))?;
        let close = rest.find(')').ok_or(SvgError::Syntax("transform"))?;
        if close < open {
            return Err(SvgError::Syntax("transform"));
        }
        let name = rest[..open].trim();
        let args = parse_numbers(&rest[open + 1..close])?;
        let local = match (name, args.as_slice()) {
            ("translate", [x]) => Xf { tx: *x, ..Xf::ID },
            ("translate", [x, y]) => Xf {
                tx: *x,
                ty: *y,
                ..Xf::ID
            },
            ("scale", [k]) => Xf {
                sx: *k,
                sy: *k,
                ..Xf::ID
            },
            ("scale", [kx, ky]) => Xf {
                sx: *kx,
                sy: *ky,
                ..Xf::ID
            },
            _ => return Err(SvgError::Unsupported("transform: only translate and scale")),
        };
        xf = xf.then(local);
        rest = rest[close + 1..].trim_start_matches([' ', ',', '\t', '\n', '\r']);
    }
    Ok(xf)
}
