//! Проверка задания: ссылки между операциями, пределы чисел, текста и контуров.

use super::{
    Effects, HashMap, MAX_COORD, MAX_LIST, MAX_NAME_CHARS, MAX_PATH_CHARS, MAX_SIDE,
    MAX_TEXT_CHARS, MAX_TOTAL_TEXT_CHARS, Op, Pad, Paint, Shadow, Shape, Size, Stroke, TextStyle,
    Type,
};

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Frame,
    Component,
    Node,
    Text,
    PaintStyle,
    TextStyle,
    EffectStyle,
}

#[derive(Default)]
pub(super) struct Ids<'a> {
    known: HashMap<&'a str, (Kind, Option<&'a str>)>,
    text_chars: usize,
}

type Check = Result<(), &'static str>;

fn ensure(ok: bool, why: &'static str) -> Check {
    if ok { Ok(()) } else { Err(why) }
}

pub(super) fn name_ok(s: &str) -> Check {
    ensure(
        !s.is_empty() && s.chars().count() <= MAX_NAME_CHARS,
        "bad id or name",
    )
}

fn hex(s: &str) -> Check {
    let ok = s
        .strip_prefix('#')
        .is_some_and(|h| matches!(h.len(), 6 | 8) && h.bytes().all(|b| b.is_ascii_hexdigit()));
    ensure(ok, "color must be #RRGGBB or #RRGGBBAA")
}

fn coord(v: Option<f64>) -> Check {
    ensure(
        v.is_none_or(|v| v.abs() <= MAX_COORD),
        "coordinate out of range",
    )
}

fn within(v: f64, min: f64, max: f64) -> Check {
    ensure((min..=max).contains(&v), "number out of range")
}

fn size(v: Option<Size>) -> Check {
    match v {
        Some(Size::Px(px)) => within(px, 0.01, MAX_SIDE),
        _ => Ok(()),
    }
}

fn shadows(list: &[Shadow]) -> Check {
    ensure(list.len() <= 8, "too many effects")?;
    list.iter().try_for_each(|s| {
        hex(&s.color)?;
        coord(Some(s.x))?;
        coord(Some(s.y))?;
        within(s.blur, 0.0, 500.0)?;
        within(s.spread, -500.0, 500.0)
    })
}

fn typography(t: &Type) -> Check {
    t.font.as_deref().map_or(Ok(()), name_ok)?;
    within(t.size, 1.0, 800.0)?;
    ensure(
        t.weight.is_none_or(|w| (100..=900).contains(&w)),
        "bad weight",
    )?;
    t.line_height.map_or(Ok(()), |l| within(l, 1.0, 2000.0))
}

/// Контур: только абсолютные `M L Q C Z`; возвращает вид с одним пробелом между словами.
pub(super) fn normal_path(path: &str) -> Result<String, &'static str> {
    ensure(path.len() <= MAX_PATH_CHARS, "path too long")?;
    let mut spaced = String::with_capacity(path.len() * 2);
    for c in path.chars() {
        match c {
            'M' | 'L' | 'Q' | 'C' | 'Z' => spaced.extend([' ', c, ' ']),
            ',' => spaced.push(' '),
            '0'..='9' | '.' | '-' | ' ' | '\n' => spaced.push(c),
            _ => return Err("path may use only absolute M L Q C Z"),
        }
    }
    let tokens: Vec<&str> = spaced.split_whitespace().collect();
    ensure(tokens.first() == Some(&"M"), "path must start with M")?;
    let mut i = 0;
    while i < tokens.len() {
        let args = match tokens[i] {
            "M" | "L" => 2,
            "Q" => 4,
            "C" => 6,
            "Z" => 0,
            _ => return Err("bad path"),
        };
        let numbers = tokens.get(i + 1..=i + args).ok_or("bad path")?;
        let finite = |t: &&str| t.parse::<f64>().is_ok_and(|v| v.abs() <= MAX_COORD);
        ensure(numbers.iter().all(finite), "bad number in path")?;
        i += args + 1;
    }
    Ok(tokens.join(" "))
}

impl<'a> Ids<'a> {
    fn add(&mut self, id: &'a str, kind: Kind, parent: Option<&'a str>) -> Check {
        name_ok(id)?;
        ensure(
            self.known.insert(id, (kind, parent)).is_none(),
            "duplicate id",
        )
    }

    fn kind(&self, id: &str) -> Result<Kind, &'static str> {
        self.known
            .get(id)
            .map(|k| k.0)
            .ok_or("reference to an id that is not created yet")
    }

    fn node(&self, id: &str) -> Check {
        let style = matches!(
            self.kind(id)?,
            Kind::PaintStyle | Kind::TextStyle | Kind::EffectStyle
        );
        ensure(!style, "a style is not a node")
    }

    fn container(&self, id: &str) -> Check {
        ensure(
            matches!(self.kind(id)?, Kind::Frame | Kind::Component),
            "parent must be a frame",
        )
    }

    fn style(&self, reference: &str, kind: Kind) -> Check {
        let id = reference
            .strip_prefix('@')
            .ok_or("style reference starts with @")?;
        ensure(self.kind(id)? == kind, "wrong style kind")
    }

    fn inside(&self, id: &str, ancestor: &str) -> bool {
        let mut id = id;
        while let Some(Some(parent)) = self.known.get(id).map(|k| k.1) {
            if parent == ancestor {
                return true;
            }
            id = parent;
        }
        false
    }

    fn paint(&self, p: &Paint) -> Check {
        match p {
            Paint::Flat(s) if s.starts_with('@') => self.style(s, Kind::PaintStyle),
            Paint::Flat(s) => hex(s),
            Paint::Gradient(g) => {
                let g = &g.gradient;
                ensure((2..=8).contains(&g.stops.len()), "gradient needs 2-8 stops")?;
                within(g.angle, -360.0, 360.0)?;
                g.stops.iter().try_for_each(|s| {
                    within(s.at, 0.0, 1.0)?;
                    hex(&s.color)
                })
            }
        }
    }

    fn effects(&self, e: &Effects) -> Check {
        match e {
            Effects::Style(s) => self.style(s, Kind::EffectStyle),
            Effects::Shadows(list) => shadows(list),
        }
    }

    fn look(
        &self,
        fill: Option<&Paint>,
        stroke: Option<&Stroke>,
        effects: Option<&Effects>,
        radius: Option<f64>,
    ) -> Check {
        fill.map_or(Ok(()), |p| self.paint(p))?;
        if let Some(s) = stroke {
            hex(&s.color)?;
            s.weight.map_or(Ok(()), |w| within(w, 0.0, 200.0))?;
        }
        effects.map_or(Ok(()), |e| self.effects(e))?;
        radius.map_or(Ok(()), |r| within(r, 0.0, MAX_SIDE))
    }

    fn text(&mut self, text: &str) -> Check {
        let n = text.chars().count();
        self.text_chars += n;
        ensure(
            n <= MAX_TEXT_CHARS && self.text_chars <= MAX_TOTAL_TEXT_CHARS,
            "text too long",
        )
    }

    fn shape(&mut self, s: &'a Shape) -> Check {
        self.container(&s.parent)?;
        s.name.as_deref().map_or(Ok(()), name_ok)?;
        coord(s.x)?;
        coord(s.y)?;
        size(s.w)?;
        size(s.h)?;
        self.look(
            s.fill.as_ref(),
            s.stroke.as_ref(),
            s.effects.as_ref(),
            s.radius,
        )?;
        self.add(&s.id, Kind::Node, Some(&s.parent))
    }

    // Один разбор по словарю: правила каждой операции рядом.
    #[allow(clippy::too_many_lines)]
    pub(super) fn check(&mut self, op: &'a Op) -> Check {
        match op {
            Op::CreateFrame(f) => {
                f.parent.as_deref().map_or(Ok(()), |p| self.container(p))?;
                name_ok(&f.name)?;
                coord(f.x)?;
                coord(f.y)?;
                size(f.w)?;
                size(f.h)?;
                if let Some(l) = &f.layout {
                    within(l.gap, 0.0, 2000.0)?;
                    match l.pad {
                        Some(Pad::All(p)) => within(p, 0.0, 2000.0)?,
                        Some(Pad::Sides(s)) => {
                            s.iter().try_for_each(|p| within(*p, 0.0, 2000.0))?;
                        }
                        None => {}
                    }
                }
                self.look(
                    f.fill.as_ref(),
                    f.stroke.as_ref(),
                    f.effects.as_ref(),
                    f.radius,
                )?;
                self.add(&f.id, Kind::Frame, f.parent.as_deref())
            }
            Op::AddText(t) => {
                self.container(&t.parent)?;
                self.text(&t.text)?;
                match &t.style {
                    TextStyle::Ref(r) => self.style(r, Kind::TextStyle)?,
                    TextStyle::Inline(i) => typography(i)?,
                }
                t.color.as_ref().map_or(Ok(()), |p| self.paint(p))?;
                coord(t.x)?;
                coord(t.y)?;
                size(t.w)?;
                self.add(&t.id, Kind::Text, Some(&t.parent))
            }
            Op::Rect(s) | Op::Ellipse(s) | Op::Line(s) => {
                ensure(s.path.is_none(), "path is only for vector")?;
                self.shape(s)
            }
            Op::Vector(s) => {
                ensure(s.path.is_some(), "vector needs a path")?;
                self.shape(s)
            }
            Op::CreateStyle(s) => {
                name_ok(&s.name)?;
                let kind = match (&s.paint, &s.text, &s.effects) {
                    (Some(p), None, None) => {
                        ensure(
                            !matches!(p, Paint::Flat(c) if c.starts_with('@')),
                            "a style cannot refer to a style",
                        )?;
                        self.paint(p)?;
                        Kind::PaintStyle
                    }
                    (None, Some(t), None) => {
                        typography(t)?;
                        Kind::TextStyle
                    }
                    (None, None, Some(e)) => {
                        shadows(e)?;
                        Kind::EffectStyle
                    }
                    _ => return Err("a style has exactly one of paint, text, effects"),
                };
                self.add(&s.id, kind, None)
            }
            Op::ApplyStyle(a) => {
                self.node(&a.target)?;
                let kind = self.kind(&a.style)?;
                let fits = match kind {
                    Kind::PaintStyle | Kind::EffectStyle => true,
                    Kind::TextStyle => self.kind(&a.target)? == Kind::Text,
                    _ => false,
                };
                ensure(fits, "style does not fit the target")
            }
            Op::CreateComponent(c) => {
                ensure(
                    self.kind(&c.from)? == Kind::Frame,
                    "a component is made from a frame",
                )?;
                if let Some(entry) = self.known.get_mut(c.from.as_str()) {
                    entry.0 = Kind::Component;
                }
                Ok(())
            }
            Op::Instance(i) => {
                ensure(
                    self.kind(&i.component)? == Kind::Component,
                    "instance of a non-component",
                )?;
                self.container(&i.parent)?;
                ensure(
                    i.parent != i.component && !self.inside(&i.parent, &i.component),
                    "instance inside its own component",
                )?;
                coord(i.x)?;
                coord(i.y)?;
                ensure(i.texts.len() <= MAX_LIST, "too many texts")?;
                for (id, text) in &i.texts {
                    ensure(
                        self.kind(id)? == Kind::Text && self.inside(id, &i.component),
                        "texts keys are text ids inside the component",
                    )?;
                    self.text(text)?;
                }
                self.add(&i.id, Kind::Node, Some(&i.parent))
            }
            Op::Group(g) => {
                name_ok(&g.name)?;
                ensure((1..=MAX_LIST).contains(&g.children.len()), "bad group size")?;
                let mut parent = None;
                for child in &g.children {
                    let p = self.known.get(child.as_str()).and_then(|k| k.1);
                    ensure(
                        p.is_some() && (parent.is_none() || parent == p),
                        "group children must share a parent",
                    )?;
                    parent = p;
                }
                self.add(&g.id, Kind::Node, parent)
            }
            Op::SetConstraints(c) => self.node(&c.target),
            Op::SelectAndZoom(z) => {
                ensure(z.targets.len() <= MAX_LIST, "too many targets")?;
                z.targets.iter().try_for_each(|t| self.node(t))
            }
            Op::ExportPng(e) => {
                e.scale.map_or(Ok(()), |s| within(s, 0.1, 4.0))?;
                self.node(&e.node)
            }
        }
    }
}
