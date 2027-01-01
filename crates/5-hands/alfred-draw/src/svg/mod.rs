//! Разбор малого подмножества SVG: `svg` (width, height, viewBox), `g` (только translate и scale),
//! `path` (M L H V C Q S T Z, большие и маленькие), `circle`, `ellipse`, `rect`, `line`,
//! `polyline`, `polygon`; `fill`, `stroke`, `stroke-width` (атрибутами и в `style`).
//! Кривые раскладываются в ломаные с допуском; размер, число фигур и точек ограничены.
//!
//! Свой разборщик без зависимостей: вход чужой (ответ мозга), поэтому он ничего не исполняет,
//! не читает файлов и ссылок и отказывает на всём, чего не знает.

use std::fmt;

use crate::scene::{MAX_POINTS, MAX_SHAPES, MAX_SVG_BYTES, Pt, Rgb, Scene, Shape, SubPath};

/// Почему SVG не принят. Текст короткий и ASCII: он идёт мозгу при повторной просьбе.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SvgError {
    /// Больше предела в байтах.
    TooBig(usize),
    /// Больше [`MAX_SHAPES`] фигур.
    TooManyShapes,
    /// Больше [`MAX_POINTS`] точек.
    TooManyPoints,
    /// Не SVG или разметка сломана.
    Syntax(&'static str),
    /// Что-то вне подмножества.
    Unsupported(&'static str),
    /// Ни одной видимой фигуры.
    Empty,
}

impl fmt::Display for SvgError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooBig(max) => write!(f, "svg is larger than {} KB", max / 1024),
            Self::TooManyShapes => write!(f, "more than {MAX_SHAPES} shapes"),
            Self::TooManyPoints => write!(f, "too complex: more than {MAX_POINTS} points"),
            Self::Syntax(s) => write!(f, "bad svg: {s}"),
            Self::Unsupported(s) => write!(f, "unsupported: {s}"),
            Self::Empty => f.write_str("no visible shapes"),
        }
    }
}

impl std::error::Error for SvgError {}

/// Предел вложенности `g`.
const MAX_DEPTH: usize = 32;
/// Предел значения числа: дальше геометрия бессмысленна.
const MAX_ABS: f32 = 1.0e6;

/// Разобрать SVG в сцену.
///
/// # Errors
/// [`SvgError`] — слишком большой, сломанный, вне подмножества или пустой.
pub fn parse_svg(src: &str) -> Result<Scene, SvgError> {
    if src.len() > MAX_SVG_BYTES {
        return Err(SvgError::TooBig(MAX_SVG_BYTES));
    }
    let mut p = Parser::default();
    let mut rest = src;
    while let Some(at) = rest.find('<') {
        rest = &rest[at + 1..];
        if let Some(r) = rest.strip_prefix("!--") {
            rest = r
                .find("-->")
                .map(|e| &r[e + 3..])
                .ok_or(SvgError::Syntax("comment"))?;
            continue;
        }
        if rest.starts_with('?') || rest.starts_with('!') {
            rest = skip_to_gt(rest)?;
            continue;
        }
        let (tag, after) = read_tag(rest)?;
        rest = after;
        p.tag(&tag)?;
    }
    p.finish()
}

fn skip_to_gt(s: &str) -> Result<&str, SvgError> {
    s.find('>')
        .map(|e| &s[e + 1..])
        .ok_or(SvgError::Syntax("unclosed tag"))
}

/// Тег после `<`.
struct Tag<'a> {
    name: &'a str,
    attrs: Vec<(&'a str, &'a str)>,
    close: bool,
    self_close: bool,
}

/// Имя без пространства имён (`svg:rect` → `rect`).
fn local(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

/// Прочитать тег (текст сразу после `<`); вернуть его и остаток после `>`.
fn read_tag(s: &str) -> Result<(Tag<'_>, &str), SvgError> {
    let (close, s) = s.strip_prefix('/').map_or((false, s), |r| (true, r));
    let name_end = s
        .find(|c: char| c.is_whitespace() || c == '/' || c == '>')
        .ok_or(SvgError::Syntax("unclosed tag"))?;
    let name = local(&s[..name_end]);
    let mut rest = &s[name_end..];
    let mut attrs = Vec::new();
    loop {
        rest = rest.trim_start();
        if let Some(r) = rest.strip_prefix("/>") {
            return Ok((
                Tag {
                    name,
                    attrs,
                    close,
                    self_close: true,
                },
                r,
            ));
        }
        if let Some(r) = rest.strip_prefix('>') {
            return Ok((
                Tag {
                    name,
                    attrs,
                    close,
                    self_close: false,
                },
                r,
            ));
        }
        if rest.is_empty() {
            return Err(SvgError::Syntax("unclosed tag"));
        }
        let eq = rest
            .find(|c: char| c == '=' || c.is_whitespace() || c == '>' || c == '/')
            .ok_or(SvgError::Syntax("attribute"))?;
        let key = local(&rest[..eq]);
        rest = rest[eq..].trim_start();
        let Some(r) = rest.strip_prefix('=') else {
            // Атрибут без значения: пропускаем.
            continue;
        };
        let r = r.trim_start();
        let quote = r
            .chars()
            .next()
            .filter(|c| *c == '"' || *c == '\'')
            .ok_or(SvgError::Syntax("unquoted attribute"))?;
        let body = &r[1..];
        let end = body
            .find(quote)
            .ok_or(SvgError::Syntax("unclosed attribute"))?;
        attrs.push((key, &body[..end]));
        rest = &body[end + 1..];
    }
}

/// Аффинное преобразование без поворотов: `x' = sx*x + tx`.
#[derive(Debug, Clone, Copy)]
struct Xf {
    sx: f32,
    sy: f32,
    tx: f32,
    ty: f32,
}

impl Xf {
    const ID: Self = Self {
        sx: 1.0,
        sy: 1.0,
        tx: 0.0,
        ty: 0.0,
    };

    /// `self` снаружи, `local` применяется к точке первым.
    fn then(self, local: Self) -> Self {
        Self {
            sx: self.sx * local.sx,
            sy: self.sy * local.sy,
            tx: self.sx * local.tx + self.tx,
            ty: self.sy * local.ty + self.ty,
        }
    }

    fn apply(self, p: Pt) -> Pt {
        Pt::new(p.x * self.sx + self.tx, p.y * self.sy + self.ty)
    }

    /// Средний масштаб (для толщины линии).
    fn scale(self) -> f32 {
        (self.sx.abs() + self.sy.abs()) / 2.0
    }
}

/// Краска: цвет или «нет».
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Paint {
    None,
    Color(Rgb),
}

/// Унаследованное оформление.
#[derive(Debug, Clone, Copy, Default)]
struct Style {
    fill: Option<Paint>,
    stroke: Option<Paint>,
    width: Option<f32>,
}

#[derive(Debug, Clone, Copy)]
struct Ctx {
    xf: Xf,
    style: Style,
    /// Содержимое не рисуется (`defs`, `display:none`, …).
    skip: bool,
}

#[derive(Default)]
struct Parser {
    stack: Vec<Ctx>,
    size: Option<(f32, f32)>,
    shapes: Vec<Shape>,
    points: usize,
    root_seen: bool,
}

/// Элементы, содержимое которых не рисуется.
const HIDDEN: [&str; 17] = [
    "defs",
    "clipPath",
    "mask",
    "symbol",
    "pattern",
    "marker",
    "style",
    "script",
    "text",
    "title",
    "desc",
    "metadata",
    "linearGradient",
    "radialGradient",
    "filter",
    "foreignObject",
    "tspan",
];

impl Parser {
    fn top(&self) -> Option<Ctx> {
        self.stack.last().copied()
    }

    fn tag(&mut self, t: &Tag<'_>) -> Result<(), SvgError> {
        if t.close {
            // Закрывающий тег: корень не снимаем с учёта, чтобы хвост не считался вне `svg`.
            if self.stack.len() > 1 || (self.stack.len() == 1 && t.name == "svg") {
                self.stack.pop();
            }
            return Ok(());
        }
        if t.name == "svg" && !self.root_seen {
            return self.root(t);
        }
        let Some(parent) = self.top() else {
            return Err(SvgError::Syntax("no svg root"));
        };
        let hidden = parent.skip || HIDDEN.contains(&t.name) || attr(t, "display") == Some("none");
        let mut ctx = Ctx {
            skip: hidden,
            ..parent
        };
        if let Some(xf) = attr(t, "transform") {
            ctx.xf = parent.xf.then(parse_transform(xf)?);
        }
        apply_style(&mut ctx.style, t);
        if !hidden {
            match t.name {
                "path" | "circle" | "ellipse" | "rect" | "line" | "polyline" | "polygon" => {
                    self.shape(t, &ctx)?;
                }
                _ => {}
            }
        }
        if !t.self_close {
            if self.stack.len() >= MAX_DEPTH {
                return Err(SvgError::Unsupported("nesting too deep"));
            }
            self.stack.push(ctx);
        }
        Ok(())
    }

    fn root(&mut self, t: &Tag<'_>) -> Result<(), SvgError> {
        self.root_seen = true;
        let vb = attr(t, "viewBox").map(parse_numbers).transpose()?;
        let dim = |name: &str| {
            attr(t, name)
                .and_then(|v| v.trim().trim_end_matches("px").trim().parse::<f32>().ok())
                .filter(|v| v.is_finite() && *v > 0.0)
        };
        let (w, h, xf) = match vb.as_deref() {
            Some([x, y, w, h]) if *w > 0.0 && *h > 0.0 => (
                *w,
                *h,
                Xf {
                    tx: -x,
                    ty: -y,
                    ..Xf::ID
                },
            ),
            Some(_) => return Err(SvgError::Syntax("viewBox")),
            None => match (dim("width"), dim("height")) {
                (Some(w), Some(h)) => (w, h, Xf::ID),
                _ => return Err(SvgError::Syntax("svg needs a viewBox")),
            },
        };
        if w > MAX_ABS || h > MAX_ABS {
            return Err(SvgError::Syntax("canvas size"));
        }
        self.size = Some((w, h));
        let mut style = Style::default();
        apply_style(&mut style, t);
        let skip = attr(t, "display") == Some("none");
        if !t.self_close {
            self.stack.push(Ctx { xf, style, skip });
        }
        Ok(())
    }

    fn shape(&mut self, t: &Tag<'_>, ctx: &Ctx) -> Result<(), SvgError> {
        let (w, h) = self.size.ok_or(SvgError::Syntax("no svg root"))?;
        let tol = (w.max(h) / 1200.0).max(0.02);
        let num = |name: &str| -> Result<f32, SvgError> {
            attr(t, name).map_or(Ok(0.0), |v| parse_one(v.trim().trim_end_matches("px")))
        };
        let mut subs: Vec<SubPath> = match t.name {
            "rect" => {
                let (x, y, rw, rh) = (num("x")?, num("y")?, num("width")?, num("height")?);
                if rw <= 0.0 || rh <= 0.0 {
                    return Ok(());
                }
                vec![closed(vec![
                    Pt::new(x, y),
                    Pt::new(x + rw, y),
                    Pt::new(x + rw, y + rh),
                    Pt::new(x, y + rh),
                ])]
            }
            "circle" => {
                let r = num("r")?;
                vec![ellipse(num("cx")?, num("cy")?, r, r, ctx.xf, tol)]
            }
            "ellipse" => vec![ellipse(
                num("cx")?,
                num("cy")?,
                num("rx")?,
                num("ry")?,
                ctx.xf,
                tol,
            )],
            "line" => vec![SubPath {
                pts: vec![
                    Pt::new(num("x1")?, num("y1")?),
                    Pt::new(num("x2")?, num("y2")?),
                ],
                closed: false,
            }],
            "polyline" | "polygon" => {
                let nums = parse_numbers(attr(t, "points").unwrap_or(""))?;
                let pts: Vec<Pt> = nums
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|[x, y]| Pt::new(*x, *y))
                    .collect();
                vec![SubPath {
                    pts,
                    closed: t.name == "polygon",
                }]
            }
            _ => parse_path(
                attr(t, "d").unwrap_or(""),
                tol / ctx.xf.sx.abs().max(ctx.xf.sy.abs()).max(1.0e-4),
            )?,
        };
        subs.retain(|s| !s.pts.is_empty());
        if subs.is_empty() {
            return Ok(());
        }
        let line_only = t.name == "line";
        let fill = match ctx.style.fill.unwrap_or(Paint::Color(Rgb(0, 0, 0))) {
            Paint::Color(c) if !line_only => Some(c),
            _ => None,
        };
        let stroke = match ctx.style.stroke.unwrap_or(Paint::None) {
            Paint::Color(c) => Some(c),
            Paint::None => None,
        };
        if fill.is_none() && stroke.is_none() {
            return Ok(());
        }
        // Эллипс уже в координатах сцены, остальные фигуры переносим сейчас.
        let already = t.name == "circle" || t.name == "ellipse";
        for s in &mut subs {
            if !already {
                for p in &mut s.pts {
                    *p = ctx.xf.apply(*p);
                }
            }
            self.points += s.pts.len();
        }
        if self.points > MAX_POINTS {
            return Err(SvgError::TooManyPoints);
        }
        if self.shapes.len() >= MAX_SHAPES {
            return Err(SvgError::TooManyShapes);
        }
        self.shapes.push(Shape {
            subs,
            fill,
            stroke,
            stroke_w: (ctx.style.width.unwrap_or(1.0) * ctx.xf.scale()).max(0.0),
        });
        Ok(())
    }

    fn finish(self) -> Result<Scene, SvgError> {
        let (w, h) = self.size.ok_or(SvgError::Syntax("no svg root"))?;
        if self.shapes.is_empty() {
            return Err(SvgError::Empty);
        }
        Ok(Scene {
            w,
            h,
            shapes: self.shapes,
        })
    }
}

use self::geometry::Scan;
use self::style::{closed, parse_one};

use self::geometry::{ellipse, parse_path};
use self::style::{apply_style, attr, parse_numbers, parse_transform};

mod geometry;
mod style;
#[cfg(test)]
mod tests;

pub use self::geometry::{flatten_cubic, flatten_quad};
