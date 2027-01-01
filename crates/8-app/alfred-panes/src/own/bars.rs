//! Столбики из точек: главное число сверху, под указателем число любого столбика.

use super::piece::{Caption, Desk, Piece, Spare, Tie, beside, digits_high, id};
use crate::kit::{Rect, Side, Style, Ui, ease, mix};

/// Шаг точек, если им хватает места.
const STEP: f32 = 8.4;
/// Высота подписей под столбиками.
const NAMES: f32 = 30.0;
/// Столько столбик растёт, и на столько следующий отстаёт от него.
const GROW: f64 = 0.45;
const LAG: f64 = 0.035;

/// Столбики.
pub(super) struct Bars {
    n: usize,
    name: Caption,
    of: Vec<(String, f64)>,
    /// Самое маленькое и самое большое; ноль всегда между ними.
    span: [f64; 2],
    /// Какой выше всех: он отмечен, пока рука не выбрала другой.
    top: usize,
    /// Начали расти.
    since: Option<f64>,
}

/// Число словами: разряды через пробел, дробь через запятую.
fn figure(at: f64) -> String {
    let near = (at * 100.0).round() / 100.0;
    let text = format!("{}", near.abs());
    let (whole, part) = text.split_once('.').unwrap_or((&text, ""));
    let mut made = String::new();
    for (i, digit) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i) % 3 == 0 {
            made.push(' ');
        }
        made.push(digit);
    }
    if !part.is_empty() {
        made.push(',');
        made.push_str(part);
    }
    if near < 0.0 { format!("-{made}") } else { made }
}

impl Bars {
    const SIZE: f32 = 52.0;
    const PLOT: f32 = 168.0;

    pub(super) fn new(n: usize, name: String, of: Vec<(String, f64)>) -> Self {
        let values = || of.iter().map(|(_, at)| *at);
        let high = values().fold(0.0, f64::max);
        let low = values().fold(0.0, f64::min);
        // Из одинаковых отмечен первый.
        let top = values()
            .enumerate()
            .reduce(|a, b| if b.1 > a.1 { b } else { a });
        Self {
            n,
            name: Caption::new(name),
            span: [low, if high > low { high } else { low + 1.0 }],
            of,
            top: top.map_or(0, |(at, _)| at),
            since: None,
        }
    }

    /// Насколько вырос этот столбик.
    fn grown(&mut self, ui: &mut Ui<'_>, i: usize) -> f32 {
        if !ui.may_move() {
            return 1.0;
        }
        let since = ui.now() - *self.since.get_or_insert(ui.now());
        // Сколько бы столбиков ни было, вся волна проходит за полсекунды.
        let lag = LAG.min(0.5 / self.of.len() as f64);
        let t = (since - lag * i as f64) / GROW;
        if t < 1.0 {
            ui.stay_awake();
        }
        ease(t as f32)
    }

    /// Точки одного столбика; `mark`: насколько он выбран.
    fn bar(&mut self, ui: &mut Ui<'_>, i: usize, plot: Rect, wide: f32, mark: f32) {
        let Some((_, at)) = self.of.get(i) else {
            return;
        };
        let [low, high] = self.span;
        let share = |at: f64| ((at - low) / (high - low)) as f32;
        let (zero, to) = (share(0.0), share(*at));
        let step = STEP.min(wide * 0.9);
        let across = ((wide * 0.64 / step).round() as usize).clamp(1, 5);
        let left = plot.x + wide * (i as f32 + 0.5) - step * (across - 1) as f32 / 2.0;
        let (ink, pale, live) = (ui.look.ink, ui.look.pale, ui.look.live);
        let body = pale.mix(ink, mix(0.72, 1.0, mark));
        // Выросший столбик состоит из целых точек; ноль это одна маленькая.
        let long = ((to - zero).abs() * plot.h / step).round() * self.grown(ui, i);
        let down = to < zero;
        let base = plot.bottom() - zero * plot.h;
        let count = long.ceil().max(1.0) as usize;
        for row in 0..count {
            let full = (long - row as f32).clamp(0.0, 1.0);
            let is_cap = row + 1 == count;
            let away = step * (row as f32 + 0.5);
            let y = if down { base + away } else { base - away };
            let r = step * 0.42 * full.max(0.35);
            let paint = if is_cap { body.mix(live, mark) } else { body };
            for column in 0..across {
                ui.dot([left + step * column as f32, y], r, paint);
            }
        }
    }

    /// Подписи под столбиками; тесно, и видны не все, но выбранная всегда.
    fn names(&self, ui: &mut Ui<'_>, line: Rect, wide: f32, mark: usize) {
        const STYLE: Style = Style::new(14.0).side(Side::Middle);
        let mut widest: f32 = 0.0;
        for (name, _) in self.of.iter().take(60) {
            widest = widest.max(ui.measure(name, STYLE, 160.0)[0]);
        }
        let every = ((widest + 8.0) / wide).ceil().max(1.0) as usize;
        for (i, (name, _)) in self.of.iter().enumerate() {
            let is_mark = i == mark;
            let near = every > 1 && i.abs_diff(mark) < every;
            if !is_mark && (i % every != 0 || near) {
                continue;
            }
            let warm = ui.spring(id("bar name", self.n, i), f32::from(is_mark), 16.0);
            let ink = ui.look.soft.mix(ui.look.ink, warm);
            let room = (wide * every as f32).max(widest + 6.0);
            let middle = line.x + wide * (i as f32 + 0.5);
            let left = (middle - room / 2.0).clamp(line.x - 8.0, line.right() + 8.0 - room);
            ui.line_in(
                name,
                STYLE,
                Rect {
                    x: left,
                    w: room,
                    ..line
                },
                ink,
            );
        }
    }
}

impl Piece for Bars {
    fn high(&mut self, ui: &mut Ui<'_>, _wide: f32) -> f32 {
        let digits = digits_high(Self::SIZE * ui.look.text);
        self.name.high(ui) + digits + 14.0 + Self::PLOT + NAMES
    }

    fn asks(&self, _ui: &mut Ui<'_>, _wide: f32, most: f32) -> Tie {
        self.name.asks(most)
    }

    fn tie(&mut self, tie: Tie) {
        self.name.tie(tie);
    }

    fn spare(&self) -> Spare {
        Spare::Some(170.0)
    }

    fn least(&self) -> f32 {
        220.0
    }

    fn likes(&self) -> f32 {
        420.0
    }

    fn draw(&mut self, ui: &mut Ui<'_>, place: Rect, _desk: &mut Desk) {
        let (ink, soft, rail) = (ui.look.ink, ui.look.soft, ui.look.rail);
        let rest = self.name.draw(ui, place);
        let digits = digits_high(Self::SIZE * ui.look.text);
        let (top, rest) = rest.cut_top(digits + 14.0);
        let (plot, names) = rest.cut_top(rest.h - NAMES);
        let wide = place.w / self.of.len() as f32;
        let touch = ui.touch(id("bars", self.n, 0), rest);
        let mark = if touch.hot {
            let at = ((touch.at[0] - place.x) / wide).max(0.0) as usize;
            at.min(self.of.len() - 1)
        } else {
            self.top
        };
        let [low, high] = self.span;
        let base = plot.bottom() - (-low / (high - low)) as f32 * plot.h;
        ui.dotted(place.x, place.right(), base + 1.0, rail);
        for i in 0..self.of.len() {
            let on = ui.spring(id("bar", self.n, i), f32::from(i == mark), 16.0);
            self.bar(ui, i, plot, wide, on);
        }
        self.names(ui, names, wide, mark);
        if let Some((name, at)) = self.of.get(mark) {
            let left = place.x - Self::SIZE * 0.06;
            let text = figure(*at);
            let me = id("bars at", self.n, 0);
            let [wide, _] = ui.digits(me, [left, top.y], &text, Self::SIZE, ink);
            let from = (left + wide + 10.0, top.y, Self::SIZE);
            beside(
                ui,
                name,
                Style::new(16.0),
                from,
                place.right() - from.0,
                soft,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn figures_are_written_the_way_people_write_them() {
        let all = [
            (5.0, "5"),
            (8_432.0, "8 432"),
            (1_250_000.0, "1 250 000"),
            (12.5, "12,5"),
            (0.1 + 0.2, "0,3"),
            (-1_007.25, "-1 007,25"),
        ];
        for (from, to) in all {
            assert_eq!(figure(from), to);
        }
    }
}
