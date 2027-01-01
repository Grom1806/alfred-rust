//! Раскладки на сетке 960×540: поля 48, промежутки 24, заголовок всегда на одном месте.

use super::theme::Palette;
use super::{Card, Event, Side, Slide, Stat};
use crate::ops::{
    Align, Chart, ChartKind, Layout, Op, Rect, Shape, ShapeKind, Table, TableStyle, Textbox,
};

const LEFT: f64 = 48.0;
const WIDTH: f64 = 864.0;
const GAP: f64 = 24.0;
/// Под заголовком.
const TOP: f64 = 150.0;
const BOTTOM: f64 = 492.0;

type Check = Result<(), &'static str>;

fn at(x: f64, y: f64, w: f64, h: f64) -> Rect {
    Rect { x, y, w, h }
}

/// Оформление надписи.
#[derive(Clone, Copy)]
struct Look {
    size: f64,
    color: &'static str,
    bold: bool,
    align: Align,
}

fn look(size: f64, color: &'static str) -> Look {
    Look {
        size,
        color,
        bold: false,
        align: Align::Left,
    }
}

impl Look {
    fn bold(self) -> Self {
        Self { bold: true, ..self }
    }

    fn centered(self) -> Self {
        Self {
            align: Align::Center,
            ..self
        }
    }
}

fn say(ops: &mut Vec<Op>, r: Rect, text: String, look: Look) {
    if text.trim().is_empty() {
        return;
    }
    ops.push(Op::Textbox(Box::new(Textbox {
        id: None,
        x: r.x,
        y: r.y,
        w: r.w,
        h: r.h,
        text,
        font: None,
        size: Some(look.size),
        bold: Some(look.bold),
        color: Some(look.color.to_owned()),
        align: Some(look.align),
    })));
}

/// Закрашенная фигура, при желании с текстом внутри.
fn shape(ops: &mut Vec<Op>, kind: ShapeKind, r: Rect, fill: &str, text: Option<(String, Look)>) {
    let (text, look) = text.map_or((None, None), |(t, l)| (Some(t), Some(l)));
    ops.push(Op::Shape(Box::new(Shape {
        id: None,
        kind,
        x: r.x,
        y: r.y,
        w: r.w,
        h: r.h,
        fill: Some(fill.to_owned()),
        line: None,
        shadow: false,
        radius: matches!(kind, ShapeKind::Rounded).then_some(0.08),
        text,
        font: None,
        size: look.map(|l| l.size),
        bold: look.map(|l| l.bold),
        color: look.map(|l| l.color.to_owned()),
        align: look.map(|l| l.align),
    })));
}

fn background(ops: &mut Vec<Op>, p: &Palette) {
    ops.push(Op::SetBackground {
        slide: None,
        color: Some(p.back.to_owned()),
        gradient: None,
    });
}

/// Слайд с заголовком на обычном месте и чертой акцента под ним.
fn titled(ops: &mut Vec<Op>, p: &Palette, title: String) {
    ops.push(Op::AddSlide {
        layout: Layout::TitleOnly,
        title: Some(title),
        subtitle: None,
    });
    background(ops, p);
    shape(
        ops,
        ShapeKind::Rect,
        at(LEFT, 126.0, 72.0, 5.0),
        p.accent,
        None,
    );
}

/// Пустой слайд: всё на нём расставляет макет.
fn blank(ops: &mut Vec<Op>, p: &Palette) {
    ops.push(Op::AddSlide {
        layout: Layout::Blank,
        title: None,
        subtitle: None,
    });
    background(ops, p);
}

/// `n` равных колонок.
fn columns(n: usize) -> impl Iterator<Item = (f64, f64)> {
    #[allow(clippy::cast_precision_loss)]
    let n_f = n as f64;
    let width = (WIDTH - GAP * (n_f - 1.0)) / n_f;
    std::iter::successors(Some(LEFT), move |x| Some(x + width + GAP))
        .take(n)
        .map(move |x| (x, width))
}

fn count(n: usize, range: std::ops::RangeInclusive<usize>, why: &'static str) -> Check {
    if range.contains(&n) { Ok(()) } else { Err(why) }
}

pub(super) fn slide(ops: &mut Vec<Op>, p: &'static Palette, slide: Slide) -> Check {
    match slide {
        Slide::Title { title, subtitle } => {
            blank(ops, p);
            shape(
                ops,
                ShapeKind::Rect,
                at(LEFT, 150.0, 96.0, 8.0),
                p.accent,
                None,
            );
            say(
                ops,
                at(LEFT, 178.0, WIDTH, 140.0),
                title,
                look(48.0, p.text).bold(),
            );
            say(
                ops,
                at(LEFT, 330.0, WIDTH, 70.0),
                subtitle,
                look(22.0, p.muted),
            );
        }
        Slide::Section { title, text } => {
            blank(ops, p);
            shape(
                ops,
                ShapeKind::Rect,
                at(0.0, 0.0, 16.0, 540.0),
                p.accent,
                None,
            );
            say(
                ops,
                at(80.0, 180.0, 800.0, 110.0),
                title,
                look(40.0, p.text).bold(),
            );
            say(ops, at(80.0, 310.0, 800.0, 90.0), text, look(20.0, p.muted));
        }
        Slide::Bullets { title, items } => {
            count(items.len(), 1..=6, "bullets need 1-6 items")?;
            titled(ops, p, title);
            #[allow(clippy::cast_precision_loss)]
            let step = ((BOTTOM - TOP) / items.len() as f64).min(72.0);
            for (y, item) in std::iter::successors(Some(TOP), |y| Some(y + step)).zip(items) {
                shape(
                    ops,
                    ShapeKind::Ellipse,
                    at(LEFT, y + 11.0, 10.0, 10.0),
                    p.accent,
                    None,
                );
                say(
                    ops,
                    at(78.0, y, 834.0, step - 6.0),
                    item,
                    look(20.0, p.text),
                );
            }
        }
        Slide::Cards { title, cards } => cards_slide(ops, p, title, cards)?,
        Slide::Stats { title, stats, note } => stats_slide(ops, p, title, stats, note)?,
        Slide::Compare { title, left, right } => {
            titled(ops, p, title);
            for ((x, w), side) in columns(2).zip([left, right]) {
                compare_side(ops, p, (x, w), side)?;
            }
        }
        Slide::Steps { title, steps } => steps_slide(ops, p, title, steps)?,
        Slide::Timeline { title, events } => timeline(ops, p, title, events)?,
        Slide::Table { title, rows, note } => {
            count(rows.len(), 2..=9, "table needs a header and 1-8 rows")?;
            titled(ops, p, title);
            #[allow(clippy::cast_precision_loss)]
            let height = (rows.len() as f64 * 36.0).min(300.0);
            ops.push(Op::Table(Box::new(Table {
                id: None,
                x: Some(LEFT),
                y: Some(TOP),
                w: Some(WIDTH),
                h: Some(height),
                data: rows,
                style: TableStyle::Medium,
                header_fill: Some(p.accent.to_owned()),
                size: Some(14.0),
            })));
            say(ops, at(LEFT, 484.0, WIDTH, 36.0), note, look(14.0, p.muted));
        }
        Slide::Chart {
            title,
            kind,
            categories,
            series,
            takeaway,
        } => {
            titled(ops, p, title);
            let wide = takeaway.trim().is_empty();
            // Долям круга двух цветов мало: им оставляем цвета темы программы.
            let colors = match kind {
                ChartKind::Pie | ChartKind::Doughnut => Vec::new(),
                _ => [p.accent, p.muted].map(str::to_owned).to_vec(),
            };
            ops.push(Op::Chart(Box::new(Chart {
                id: None,
                x: Some(LEFT),
                y: Some(TOP),
                w: Some(if wide { WIDTH } else { 576.0 }),
                h: Some(BOTTOM - TOP),
                kind,
                categories,
                series,
                range: None,
                title: None,
                colors,
                labels: true,
            })));
            if !wide {
                let aside_box = at(648.0, TOP, 264.0, BOTTOM - TOP);
                let text = (takeaway, look(20.0, p.text).centered());
                shape(ops, ShapeKind::Rounded, aside_box, p.card, Some(text));
            }
        }
        Slide::Quote { text, author } => {
            blank(ops, p);
            shape(
                ops,
                ShapeKind::Rect,
                at(120.0, 130.0, 72.0, 6.0),
                p.accent,
                None,
            );
            say(
                ops,
                at(120.0, 160.0, 720.0, 220.0),
                text,
                look(30.0, p.text),
            );
            say(
                ops,
                at(120.0, 400.0, 720.0, 40.0),
                author,
                look(16.0, p.muted),
            );
        }
    }
    Ok(())
}

fn cards_slide(ops: &mut Vec<Op>, p: &'static Palette, title: String, cards: Vec<Card>) -> Check {
    count(cards.len(), 2..=4, "cards need 2-4 entries")?;
    titled(ops, p, title);
    for ((x, w), card) in columns(cards.len()).zip(cards) {
        shape(ops, ShapeKind::Rounded, at(x, TOP, w, 300.0), p.card, None);
        shape(
            ops,
            ShapeKind::Rect,
            at(x + 20.0, TOP + 24.0, 40.0, 4.0),
            p.accent,
            None,
        );
        let inner = w - 40.0;
        let heading = look(20.0, p.text).bold();
        say(
            ops,
            at(x + 20.0, TOP + 42.0, inner, 70.0),
            card.heading,
            heading,
        );
        say(
            ops,
            at(x + 20.0, TOP + 122.0, inner, 160.0),
            card.text,
            look(15.0, p.muted),
        );
    }
    Ok(())
}

fn stats_slide(
    ops: &mut Vec<Op>,
    p: &'static Palette,
    title: String,
    stats: Vec<Stat>,
    note: String,
) -> Check {
    count(stats.len(), 2..=4, "stats need 2-4 entries")?;
    titled(ops, p, title);
    for ((x, w), stat) in columns(stats.len()).zip(stats) {
        shape(
            ops,
            ShapeKind::Rounded,
            at(x, 170.0, w, 230.0),
            p.card,
            None,
        );
        let value = look(44.0, p.accent).bold().centered();
        say(ops, at(x + 8.0, 205.0, w - 16.0, 80.0), stat.value, value);
        let label = look(16.0, p.muted).centered();
        say(ops, at(x + 16.0, 300.0, w - 32.0, 80.0), stat.label, label);
    }
    say(ops, at(LEFT, 424.0, WIDTH, 60.0), note, look(16.0, p.text));
    Ok(())
}

fn compare_side(ops: &mut Vec<Op>, p: &'static Palette, (x, w): (f64, f64), side: Side) -> Check {
    count(side.items.len(), 1..=5, "each side needs 1-5 items")?;
    let head = (side.heading, look(20.0, p.on_accent).bold().centered());
    shape(
        ops,
        ShapeKind::Rect,
        at(x, TOP, w, 52.0),
        p.accent,
        Some(head),
    );
    shape(
        ops,
        ShapeKind::Rect,
        at(x, TOP + 52.0, w, 290.0),
        p.card,
        None,
    );
    let rows = std::iter::successors(Some(TOP + 66.0), |y| Some(y + 54.0));
    for (y, item) in rows.zip(side.items) {
        say(
            ops,
            at(x + 20.0, y, w - 40.0, 50.0),
            item,
            look(16.0, p.text),
        );
    }
    Ok(())
}

fn steps_slide(ops: &mut Vec<Op>, p: &'static Palette, title: String, steps: Vec<Card>) -> Check {
    count(steps.len(), 3..=5, "steps need 3-5 entries")?;
    titled(ops, p, title);
    for (number, ((x, w), step)) in (1..).zip(columns(steps.len()).zip(steps)) {
        let mark = (
            format!("{number}"),
            look(20.0, p.on_accent).bold().centered(),
        );
        shape(
            ops,
            ShapeKind::Ellipse,
            at(x, 170.0, 56.0, 56.0),
            p.accent,
            Some(mark),
        );
        say(
            ops,
            at(x, 244.0, w, 64.0),
            step.heading,
            look(18.0, p.text).bold(),
        );
        say(ops, at(x, 316.0, w, 150.0), step.text, look(14.0, p.muted));
    }
    Ok(())
}

fn timeline(ops: &mut Vec<Op>, p: &'static Palette, title: String, events: Vec<Event>) -> Check {
    count(events.len(), 3..=6, "timeline needs 3-6 events")?;
    titled(ops, p, title);
    shape(
        ops,
        ShapeKind::Rect,
        at(LEFT, 288.0, WIDTH, 4.0),
        p.card,
        None,
    );
    for ((x, w), event) in columns(events.len()).zip(events) {
        let middle = x + w / 2.0;
        shape(
            ops,
            ShapeKind::Ellipse,
            at(middle - 9.0, 281.0, 18.0, 18.0),
            p.accent,
            None,
        );
        let when = look(20.0, p.accent).bold().centered();
        say(ops, at(x, 226.0, w, 44.0), event.when, when);
        say(
            ops,
            at(x, 316.0, w, 130.0),
            event.what,
            look(14.0, p.text).centered(),
        );
    }
    Ok(())
}
