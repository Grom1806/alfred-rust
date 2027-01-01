//! Формулы на листе: дроби, степени и корни стоят так, как их пишут на доске.
//!
//! Каждый кусок знает, насколько он выше и ниже своей линии, и куски складываются друг к другу.

use super::Result;
use super::letters::{DEEP, Face, Scribe, Style, Trace};
use crate::form::Rect;
use crate::script::{Function, Node, Sign};

/// Разложенная формула или её кусок. Начало координат: левый край на линии строки.
struct Piece {
    traces: Vec<Trace>,
    wide: f32,
    up: f32,
    down: f32,
}

/// Насколько буквы и цифры выше и ниже линии и где середина знаков вроде плюса и черты дроби, в
/// долях размера букв.
const TALL: f32 = 0.74;
const DEEPER: f32 = 0.21;
const AXIS: f32 = 0.29;
/// Мельче этого формулу не прочесть.
const SMALLEST: f32 = 10.0;

/// Разложить формулу в ширину `room` буквами размера `size`, а если не помещается, то мельче.
/// Ответ: следы от левого верхнего угла и высота. `None`: ей не поместиться и мелкой.
pub(super) fn lay_formula(
    scribe: &Scribe,
    formula: &Node,
    size: f32,
    room: f32,
) -> Result<Option<(Vec<Trace>, f32)>> {
    let mut size = size;
    let mut made = piece(scribe, formula, size)?;
    if made.wide > room {
        size *= room / made.wide * 0.99;
        if size < SMALLEST {
            return Ok(None);
        }
        made = piece(scribe, formula, size)?;
    }
    let (up, high) = (made.up, made.up + made.down);
    let traces = made.traces.into_iter();
    Ok(Some((
        traces.map(|trace| trace.moved([0.0, up])).collect(),
        high,
    )))
}

impl Piece {
    /// Приставить справа `other` через просвет `gap`.
    fn then(mut self, gap: f32, other: Self) -> Self {
        let right = self.wide + gap;
        let own = other.traces.into_iter();
        self.traces
            .extend(own.map(|trace| trace.moved([right, 0.0])));
        self.wide = right + other.wide;
        self.up = self.up.max(other.up);
        self.down = self.down.max(other.down);
        self
    }

    /// Он же, поднятый на `by`.
    fn raised(mut self, by: f32) -> Self {
        let own = self.traces.into_iter();
        self.traces = own.map(|trace| trace.moved([0.0, -by])).collect();
        self.up += by;
        self.down -= by;
        self
    }

    /// Насколько его середина выше линии.
    fn middle(&self) -> f32 {
        (self.up - self.down) / 2.0
    }
}

fn piece(scribe: &Scribe, node: &Node, size: f32) -> Result<Piece> {
    let sign = |text: &str| word(scribe, text, size, Face::Math);
    Ok(match node {
        Node::Number(number) => sign(&number.replace('.', ","))?,
        Node::Name(name) => word(scribe, name, size, face_of(name))?,
        Node::Group(inside) => fenced(scribe, piece(scribe, inside, size)?, size)?,
        Node::Minus(inside) => sign("−")?.then(size * 0.05, piece(scribe, inside, size)?),
        Node::Pair(sign, a, b) => pair(scribe, *sign, [a, b], size)?,
        Node::Call(Function::Root, inside) => root(piece(scribe, inside.bare(), size)?, size),
        Node::Call(Function::Abs, inside) => between_bars(piece(scribe, inside, size)?, size),
        Node::Call(function, inside) => {
            let inside = fenced(scribe, piece(scribe, inside.bare(), size)?, size)?;
            sign(function.name())?.then(size * 0.04, inside)
        }
        Node::After(inside, mark) => {
            piece(scribe, inside, size)?.then(size * 0.03, sign(&mark.to_string())?)
        }
        Node::Chain(mark, a, b) => {
            let list = matches!(*mark, "," | ";");
            let (before, after) = if list { (0.02, 0.9) } else { (0.3, 0.3) };
            piece(scribe, a, size)?
                .then(size * before, sign(mark)?)
                .then(size * after, piece(scribe, b, size)?)
        }
    })
}

/// Одна буква это переменная, она наклонная; слово пишется прямо.
fn face_of(name: &str) -> Face {
    let latin = |c: char| c.is_ascii_alphabetic() || ('α'..='ω').contains(&c);
    if name.chars().count() == 1 && name.chars().all(latin) {
        Face::Slanted
    } else {
        Face::Math
    }
}

fn is_word(node: &Node) -> bool {
    matches!(node, Node::Name(name) if name.chars().count() > 1)
}

fn word(scribe: &Scribe, text: &str, size: f32, face: Face) -> Result<Piece> {
    let style = Style {
        size,
        strong: false,
        face,
        ink: DEEP,
    };
    let words = scribe.words(text, style, f32::INFINITY)?;
    // Наклонная буква выходит за своё место вправо.
    let lean = if face == Face::Slanted { 0.05 } else { 0.0 };
    Ok(Piece {
        wide: words.size[0] + size * lean,
        traces: vec![words.at([0.0, -style.base()])],
        up: size * TALL,
        down: size * DEEPER,
    })
}

fn pair(scribe: &Scribe, sign: Sign, [a, b]: [&Node; 2], size: f32) -> Result<Piece> {
    let mark = |text: &str| word(scribe, text, size, Face::Math);
    let own = |node: &Node| piece(scribe, node, size);
    let small = (size * 0.68).max(SMALLEST);
    Ok(match sign {
        Sign::Plus | Sign::Minus => {
            let text = if sign == Sign::Plus { "+" } else { "−" };
            own(a)?
                .then(size * 0.24, mark(text)?)
                .then(size * 0.24, own(b)?)
        }
        Sign::Times { dot } => {
            let is_number = |node: &Node| matches!(node, Node::Number(_));
            // Точка между числом и буквой лишняя, а между числами и словами без неё не прочесть.
            if is_number(b) && (dot || is_number(a)) || dot && is_word(a) {
                own(a)?
                    .then(size * 0.16, mark("·")?)
                    .then(size * 0.16, own(b)?)
            } else {
                let is_call = |node: &Node| {
                    let bare = matches!(node, Node::Call(Function::Root | Function::Abs, _));
                    matches!(node, Node::Call(..)) && !bare
                };
                let gap = match () {
                    () if is_word(a) || is_word(b) => 0.34,
                    () if is_call(a) || is_call(b) => 0.18,
                    () => 0.03,
                };
                own(a)?.then(size * gap, own(b)?)
            }
        }
        Sign::Over => {
            let own = |node: &Node| piece(scribe, node.bare(), (size * 0.92).max(SMALLEST));
            fraction(own(a)?, own(b)?, size)
        }
        Sign::Power => {
            let (under, over) = (own(a)?, piece(scribe, b.bare(), small)?);
            let up = (under.up - size * 0.32).max(size * 0.4);
            under.then(size * 0.04, over.raised(up))
        }
        Sign::Index => {
            let (base, under) = (own(a)?, piece(scribe, b.bare(), small)?);
            let down = (base.down * 0.6).max(size * 0.17);
            base.then(size * 0.03, under.raised(-down))
        }
    })
}

/// Дробь: числитель, черта, знаменатель; черта стоит на высоте знака «равно».
fn fraction(over: Piece, under: Piece, size: f32) -> Piece {
    let thick = (size * 0.06).max(1.0);
    let gap = size * 0.13;
    let wide = over.wide.max(under.wide) + size * 0.24;
    let axis = size * AXIS;
    let up = axis + thick / 2.0 + gap + over.down;
    let down = axis - thick / 2.0 - gap - under.up;
    let line = Trace::Block {
        place: Rect {
            x: 0.0,
            y: -axis - thick / 2.0,
            w: wide,
            h: thick,
        },
        round: 0.0,
        ink: DEEP,
    };
    let middle = |piece: &Piece| (wide - piece.wide) / 2.0;
    let sides = [
        (middle(&over), over.raised(up)),
        (middle(&under), under.raised(down)),
    ];
    let mut whole = Piece {
        traces: vec![line],
        wide,
        up: axis,
        down: 0.0,
    };
    for (right, side) in sides {
        whole.up = whole.up.max(side.up);
        whole.down = whole.down.max(side.down);
        let own = side.traces.into_iter();
        whole
            .traces
            .extend(own.map(|trace| trace.moved([right, 0.0])));
    }
    whole
}

/// Скобки в рост того, что внутри.
fn fenced(scribe: &Scribe, inside: Piece, size: f32) -> Result<Piece> {
    let high = inside.up + inside.down;
    let own = size * (TALL + DEEPER);
    let grow = (high / own).max(1.0);
    let fence = |text: &str| -> Result<Piece> {
        let mut made = word(scribe, text, size * grow, Face::Math)?;
        if grow > 1.02 {
            let shift = inside.middle() - made.middle();
            made = made.raised(shift);
        }
        Ok(made)
    };
    let (open, close) = (fence("(")?, fence(")")?);
    Ok(open.then(size * 0.02, inside).then(size * 0.02, close))
}

/// Модуль: прямые черты в рост того, что внутри.
fn between_bars(inside: Piece, size: f32) -> Piece {
    let bar = || {
        let (up, down) = (inside.up + size * 0.05, inside.down + size * 0.05);
        let thick = (size * 0.06).max(1.0);
        Piece {
            traces: vec![Trace::Block {
                place: Rect {
                    x: size * 0.06,
                    y: -up,
                    w: thick,
                    h: up + down,
                },
                round: 0.0,
                ink: DEEP,
            }],
            wide: size * 0.12 + thick,
            up,
            down,
        }
    };
    let (open, close) = (bar(), bar());
    open.then(size * 0.06, inside).then(size * 0.06, close)
}

/// Корень: галочка слева и черта над всем, что под ним.
fn root(inside: Piece, size: f32) -> Piece {
    let thick = (size * 0.065).max(1.1);
    let top = -(inside.up + size * 0.14);
    let bottom = inside.down * 0.9;
    let start = size * 0.56;
    let end = start + inside.wide + size * 0.12;
    let corners = [
        [0.0, -size * 0.26],
        [size * 0.14, -size * 0.34],
        [size * 0.30, bottom],
        [size * 0.52, top],
        [end, top],
    ];
    let strokes = corners.windows(2).map(|ends| Trace::Stroke {
        ends: [ends[0], ends[1]],
        thick,
        ink: DEEP,
    });
    let sign = Piece {
        traces: strokes.collect(),
        wide: start,
        up: -top + thick,
        down: bottom + thick,
    };
    let mut whole = sign.then(size * 0.04, inside);
    whole.wide = end + size * 0.05;
    whole
}
