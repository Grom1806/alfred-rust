//! Геометрия: сканер чисел, эллипс, сглаживание кривых, разбор пути.

use super::{MAX_POINTS, Pt, SubPath, SvgError, Xf, closed, parse_one};

/// Сканер чисел и букв команд пути.
pub(super) struct Scan<'a> {
    s: &'a [u8],
    i: usize,
}

impl<'a> Scan<'a> {
    pub(super) fn new(s: &'a str) -> Self {
        let mut sc = Self {
            s: s.as_bytes(),
            i: 0,
        };
        sc.skip_sep();
        sc
    }

    fn skip_sep(&mut self) {
        while self.i < self.s.len() && matches!(self.s[self.i], b' ' | b',' | b'\t' | b'\n' | b'\r')
        {
            self.i += 1;
        }
    }

    pub(super) fn eof(&self) -> bool {
        self.i >= self.s.len()
    }

    pub(super) fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }

    pub(super) fn num(&mut self) -> Result<f32, SvgError> {
        let start = self.i;
        let at = |i: usize| self.s.get(i).copied();
        let mut j = start;
        if matches!(at(j), Some(b'+' | b'-')) {
            j += 1;
        }
        let mut digits = 0;
        while at(j).is_some_and(|c| c.is_ascii_digit()) {
            j += 1;
            digits += 1;
        }
        if at(j) == Some(b'.') {
            j += 1;
            while at(j).is_some_and(|c| c.is_ascii_digit()) {
                j += 1;
                digits += 1;
            }
        }
        if digits == 0 {
            return Err(SvgError::Syntax("number expected"));
        }
        if matches!(at(j), Some(b'e' | b'E')) {
            let mut k = j + 1;
            if matches!(at(k), Some(b'+' | b'-')) {
                k += 1;
            }
            if at(k).is_some_and(|c| c.is_ascii_digit()) {
                while at(k).is_some_and(|c| c.is_ascii_digit()) {
                    k += 1;
                }
                j = k;
            }
        }
        let text =
            std::str::from_utf8(&self.s[start..j]).map_err(|_| SvgError::Syntax("number"))?;
        self.i = j;
        self.skip_sep();
        parse_one(text)
    }
}

/// Эллипс в координатах сцены (с учётом преобразования центра и радиусов).
pub(super) fn ellipse(cx: f32, cy: f32, rx: f32, ry: f32, xf: Xf, tol: f32) -> SubPath {
    let (rx, ry) = ((rx * xf.sx).abs(), (ry * xf.sy).abs());
    let c = xf.apply(Pt::new(cx, cy));
    let r = rx.max(ry);
    if rx <= 0.0 || ry <= 0.0 {
        return closed(Vec::new());
    }
    let n = if r <= tol {
        8
    } else {
        // Число сторон из допуска на хорду.
        let step = 2.0 * (1.0 - tol / r).clamp(-1.0, 1.0).acos();
        ((std::f32::consts::TAU / step.max(1.0e-3)).ceil() as usize).clamp(12, 256)
    };
    let pts = (0..n)
        .map(|k| {
            let a = std::f32::consts::TAU * (k as f32) / (n as f32);
            Pt::new(c.x + rx * a.cos(), c.y + ry * a.sin())
        })
        .collect();
    closed(pts)
}

/// Расстояние от точки до прямой `a`—`b` (до `a`, если прямая вырождена).
pub(super) fn dist_to_line(p: Pt, a: Pt, b: Pt) -> f32 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let len = dx.hypot(dy);
    if len < 1.0e-6 {
        return (p.x - a.x).hypot(p.y - a.y);
    }
    ((p.x - a.x) * dy - (p.y - a.y) * dx).abs() / len
}

pub(super) fn mid(a: Pt, b: Pt) -> Pt {
    Pt::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0)
}

/// Кубическая кривая в ломаную: делим пополам, пока контрольные точки не ближе допуска к хорде.
pub fn flatten_cubic(out: &mut Vec<Pt>, p: [Pt; 4], tol: f32, depth: u8) {
    let flat = dist_to_line(p[1], p[0], p[3]).max(dist_to_line(p[2], p[0], p[3])) <= tol;
    if flat || depth == 0 {
        out.push(p[3]);
        return;
    }
    let (ab, bc, cd) = (mid(p[0], p[1]), mid(p[1], p[2]), mid(p[2], p[3]));
    let (abc, bcd) = (mid(ab, bc), mid(bc, cd));
    let m = mid(abc, bcd);
    flatten_cubic(out, [p[0], ab, abc, m], tol, depth - 1);
    flatten_cubic(out, [m, bcd, cd, p[3]], tol, depth - 1);
}

/// Квадратичная кривая в ломаную (через кубическую).
pub fn flatten_quad(out: &mut Vec<Pt>, p: [Pt; 3], tol: f32, depth: u8) {
    let third =
        |a: Pt, b: Pt| Pt::new(a.x + (b.x - a.x) * 2.0 / 3.0, a.y + (b.y - a.y) * 2.0 / 3.0);
    flatten_cubic(
        out,
        [p[0], third(p[0], p[1]), third(p[2], p[1]), p[2]],
        tol,
        depth,
    );
}

/// Глубина деления кривых: до 4096 отрезков на кривую.
pub(super) const CURVE_DEPTH: u8 = 12;

/// Разобрать `d` в ломаные (координаты те же, что в `d`).
pub(super) fn parse_path(d: &str, tol: f32) -> Result<Vec<SubPath>, SvgError> {
    let mut sc = Scan::new(d);
    let mut subs: Vec<SubPath> = Vec::new();
    let mut cur = Pt::new(0.0, 0.0);
    let mut start = cur;
    let mut cmd = 0u8;
    // Последняя контрольная точка для S и T.
    let mut last_ctl: Option<Pt> = None;
    let mut open: Vec<Pt> = Vec::new();
    let flush = |subs: &mut Vec<SubPath>, open: &mut Vec<Pt>, closed: bool| {
        if !open.is_empty() {
            subs.push(SubPath {
                pts: std::mem::take(open),
                closed,
            });
        }
    };
    while !sc.eof() {
        if let Some(c) = sc.peek().filter(u8::is_ascii_alphabetic) {
            cmd = c;
            sc.i += 1;
            sc.skip_sep();
            if cmd == b'Z' || cmd == b'z' {
                flush(&mut subs, &mut open, true);
                cur = start;
                last_ctl = None;
                continue;
            }
        } else if cmd == 0 || cmd == b'Z' || cmd == b'z' {
            return Err(SvgError::Syntax("path data"));
        }
        let rel = cmd.is_ascii_lowercase();
        if open.is_empty() && !matches!(cmd, b'M' | b'm') {
            // После `Z` рисование продолжается от начала фигуры.
            open.push(cur);
        }
        let base = if rel { cur } else { Pt::new(0.0, 0.0) };
        let point = |sc: &mut Scan<'_>| -> Result<Pt, SvgError> {
            let (x, y) = (sc.num()?, sc.num()?);
            Ok(Pt::new(base.x + x, base.y + y))
        };
        let mut next_ctl = None;
        match cmd.to_ascii_uppercase() {
            b'M' => {
                let p = point(&mut sc)?;
                flush(&mut subs, &mut open, false);
                open.push(p);
                cur = p;
                start = p;
                // Следующие пары после M — это L.
                cmd = if rel { b'l' } else { b'L' };
            }
            b'L' => {
                cur = point(&mut sc)?;
                open.push(cur);
            }
            b'H' => {
                let x = sc.num()?;
                cur = Pt::new(if rel { cur.x + x } else { x }, cur.y);
                open.push(cur);
            }
            b'V' => {
                let y = sc.num()?;
                cur = Pt::new(cur.x, if rel { cur.y + y } else { y });
                open.push(cur);
            }
            b'C' => {
                let (c1, c2, p) = (point(&mut sc)?, point(&mut sc)?, point(&mut sc)?);
                flatten_cubic(&mut open, [cur, c1, c2, p], tol, CURVE_DEPTH);
                next_ctl = Some(c2);
                cur = p;
            }
            b'S' => {
                let (c2, p) = (point(&mut sc)?, point(&mut sc)?);
                let c1 = last_ctl.map_or(cur, |l| Pt::new(2.0 * cur.x - l.x, 2.0 * cur.y - l.y));
                flatten_cubic(&mut open, [cur, c1, c2, p], tol, CURVE_DEPTH);
                next_ctl = Some(c2);
                cur = p;
            }
            b'Q' => {
                let (c, p) = (point(&mut sc)?, point(&mut sc)?);
                flatten_quad(&mut open, [cur, c, p], tol, CURVE_DEPTH);
                next_ctl = Some(c);
                cur = p;
            }
            b'T' => {
                let p = point(&mut sc)?;
                let c = last_ctl.map_or(cur, |l| Pt::new(2.0 * cur.x - l.x, 2.0 * cur.y - l.y));
                flatten_quad(&mut open, [cur, c, p], tol, CURVE_DEPTH);
                next_ctl = Some(c);
                cur = p;
            }
            b'A' => return Err(SvgError::Unsupported("arc A in path, use C or Q")),
            _ => return Err(SvgError::Syntax("path command")),
        }
        last_ctl = next_ctl;
        let used: usize = open.len() + subs.iter().map(|s| s.pts.len()).sum::<usize>();
        if used > MAX_POINTS {
            return Err(SvgError::TooManyPoints);
        }
    }
    flush(&mut subs, &mut open, false);
    Ok(subs)
}
