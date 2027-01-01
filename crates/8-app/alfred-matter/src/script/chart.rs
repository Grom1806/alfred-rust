//! Графики: числа и функции становятся теми же строками, что пишет мозг, и лепятся как любая
//! картина. Мозг называет только числа, а столбики, оси и деления ставит код.

use std::fmt::Write;

use super::formula::{formula, in_line};
use crate::math::V3;

/// Больше столбцов рядом не прочитать.
pub(super) const MOST_BARS: usize = 10;

/// Как показать числа.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Kind {
    #[default]
    Bars,
    Line,
    Pie,
}

impl Kind {
    /// Вид и название: `line Погода за неделю`.
    pub(super) fn read(text: &str) -> (Self, &str) {
        let kinds = [
            ("bars", Self::Bars),
            ("line", Self::Line),
            ("pie", Self::Pie),
        ];
        let (word, title) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
        let known = kinds.into_iter().find(|(name, _)| *name == word);
        known.map_or((Self::Bars, text), |(_, kind)| (kind, title.trim()))
    }
}

/// Одно число графика: имя, значение и как мозг его написал.
#[derive(Clone, Debug)]
pub(super) struct Bar {
    name: Box<str>,
    value: f32,
    shown: Box<str>,
}

impl Bar {
    /// `Берлин | 3,8 млн`
    pub(super) fn read(text: &str) -> Option<Self> {
        let (name, shown) = text.split_once('|')?;
        let shown = shown.trim();
        let number: String = shown.chars().filter(|c| !c.is_whitespace()).collect();
        let number = number.replace(',', ".").replace('−', "-");
        let end = number.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-'));
        Some(Self {
            name: super::cut(name.trim(), 18),
            value: number[..end.unwrap_or(number.len())].parse().ok()?,
            shown: super::cut(shown, 18),
        })
    }
}

/// Где стоит подпись.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Spot {
    /// Сбоку, к части ведёт ниточка.
    Beside,
    /// Над частью.
    Over,
    /// Под частью.
    Under,
    /// Над всей картиной.
    Title,
    /// В этом месте картины.
    At(V3),
}

/// Нарисованный график: строки картины, подписи к её частям и крупная надпись.
#[derive(Default)]
pub(super) struct Chart {
    pub(super) lines: Vec<String>,
    pub(super) labels: Vec<(String, String, Spot)>,
    pub(super) big: Option<String>,
}

const INKS: [&str; 6] = ["mid", "deep", "mint", "sand", "warm", "dark"];

/// Столбики, линия или круг.
pub(super) fn chart(kind: Kind, title: &str, rows: &[Bar]) -> Option<Chart> {
    let values = rows.iter().map(|row| row.value);
    let most = values.clone().fold(1e-9, f32::max);
    let least = values.fold(0.0, f32::min);
    let best = rows.iter().position(|row| row.value >= most).unwrap_or(0);
    let ink = |i: usize, kinds: usize| if i == best { "accent" } else { INKS[i % kinds] };
    let mut chart = Chart::default();
    match kind {
        _ if rows.is_empty() => return None,
        Kind::Pie => chart.pie(rows, best, &|i| ink(i, 6)),
        Kind::Line => chart.line(rows, best, &|value| (value - least) / (most - least)),
        Kind::Bars => chart.bars(rows, &|i| ink(i, 2), &|value| {
            (value - least) / (most - least)
        }),
    }
    if !title.is_empty() {
        chart.label("s0", title, Spot::Title);
    }
    Some(chart)
}

impl Chart {
    fn draw(&mut self, line: String) {
        self.lines.push(line);
    }

    fn label(&mut self, part: &str, text: &str, spot: Spot) {
        self.labels.push((part.to_owned(), text.to_owned(), spot));
    }

    /// Имя и число у части: число сверху, имя под ней.
    fn name(&mut self, part: &str, row: &Bar) {
        self.label(part, &row.shown, Spot::Over);
        self.label(part, &row.name, Spot::Under);
    }

    fn bars<'a>(
        &mut self,
        rows: &[Bar],
        ink: &dyn Fn(usize) -> &'a str,
        share: &dyn Fn(f32) -> f32,
    ) {
        let count = rows.len() as f32;
        let (wide, step) = ((300.0 / count * 0.62).min(62.0), (300.0 / count).min(100.0));
        self.draw("part floor 0 0 0".to_owned());
        let floor = (count - 1.0) * step + wide + 34.0;
        self.draw(format!("box mid 0 2 0 {floor:.1} 4 70 2"));
        for (i, row) in rows.iter().enumerate() {
            let x = (i as f32 - (count - 1.0) / 2.0) * step;
            let high = (share(row.value) * 212.0 + 6.0).max(5.0);
            let (name, deep, up) = (format!("s{i}"), wide.min(46.0), 4.0 + high / 2.0);
            self.draw(format!("part {name} {x:.1} 4 0"));
            let ink = ink(i);
            self.draw(format!(
                "box {ink} {x:.1} {up:.1} 0 {wide:.1} {high:.1} {deep:.1} 4"
            ));
            self.name(&name, row);
        }
    }

    fn line(&mut self, rows: &[Bar], best: usize, share: &dyn Fn(f32) -> f32) {
        let count = rows.len() as f32;
        let step = (300.0 / count).min(100.0);
        let at = |i: usize| {
            let x = (i as f32 - (count - 1.0) / 2.0) * step;
            [x, share(rows[i].value) * 212.0 + 22.0]
        };
        self.draw("part floor 0 0 0".to_owned());
        self.draw(format!(
            "box mid 0 2 0 {:.1} 4 44 2",
            (count - 1.0) * step + 70.0
        ));
        for (i, row) in rows.iter().enumerate() {
            let ([x, y], name) = (at(i), format!("s{i}"));
            let ink = if i == best { "accent" } else { "deep" };
            self.draw(format!("part {name} {x:.1} {y:.1} 0"));
            self.draw(format!("ball {ink} {x:.1} {y:.1} 0 11 11 11"));
            let under = y - 12.0;
            self.draw(format!("rod mint {x:.1} {under:.1} 0 {x:.1} 6 0 1.6 1.6"));
            if let Some(before) = i.checked_sub(1) {
                let [px, py] = at(before);
                self.draw(format!("part r{i} {px:.1} {py:.1} 0"));
                self.draw(format!(
                    "rod dark {px:.1} {py:.1} 0 {x:.1} {y:.1} 0 4.6 4.6"
                ));
            }
            self.name(&name, row);
        }
    }

    fn pie<'a>(&mut self, rows: &[Bar], best: usize, ink: &dyn Fn(usize) -> &'a str) {
        const ROUND: f32 = 118.0;
        let whole: f32 = rows.iter().map(|row| row.value.max(0.0)).sum();
        let mut from = 0.0;
        for (i, row) in rows.iter().enumerate() {
            let share = row.value.max(0.0) / whole.max(1e-9);
            let on_edge = |turn: f32| {
                let (sin, cos) = (turn * std::f32::consts::TAU).sin_cos();
                [sin * ROUND, cos * ROUND]
            };
            // Самый большой кусок чуть выдвинут.
            let out = if i == best { 14.0 } else { 4.0 };
            let [x, y] = on_edge(from + share / 2.0).map(|v| v / ROUND * out);
            let (name, ink, y) = (format!("s{i}"), ink(i), y + 150.0);
            self.draw(format!("part {name} {x:.1} {y:.1} 0"));
            self.draw(if share > 0.999 {
                format!("cone {ink} 0 150 -18 118 118 36 tilt 90 0 0")
            } else {
                let ([ax, ay], [bx, by]) = (on_edge(from), on_edge(from + share));
                let long = i32::from(share > 0.5);
                format!(
                    "flat {ink} {x:.1} {y:.1} 0 40 \
                     M0 0 L{ax:.1} {ay:.1} A{ROUND} {ROUND} 0 {long} 1 {bx:.1} {by:.1} Z"
                )
            });
            let text = format!("{} {}", row.name, row.shown);
            self.label(&name, text.trim(), Spot::Beside);
            from += share;
        }
    }
}

/// `x^2 - 2x -3 5`: функция и от какого до какого `x`.
pub(super) fn plot_line(text: &str) -> Option<Chart> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let [function @ .., from, to] = &*words else {
        return None;
    };
    let number = |word: &str| word.replace(',', ".").replace('−', "-").parse::<f64>().ok();
    let (from, to) = (number(from)?, number(to)?);
    let is_right = from < to && to - from < 1e6 && from.abs() < 1e9;
    is_right
        .then(|| plot(&function.concat(), from, to))
        .flatten()
}

/// Кривая функции `text` от `from` до `to` с осями и делениями.
fn plot(text: &str, from: f64, to: f64) -> Option<Chart> {
    /// Во сколько отрезков ложится кривая и во сколько раз чаще она меряется.
    const PIECES: usize = 48;
    const FINER: usize = 4;
    let bare = ["y=", "f(x)="]
        .iter()
        .find_map(|head| text.strip_prefix(head));
    let bare = bare.unwrap_or(text);
    let curve = formula(bare)?;
    let steps = PIECES * FINER;
    let points: Vec<[f64; 2]> = (0..=steps)
        .map(|i| from + (to - from) * i as f64 / steps as f64)
        .map(|x| [x, curve.at(x)])
        .collect();
    let mut seen: Vec<f64> = points
        .iter()
        .map(|p| p[1])
        .filter(|y| y.is_finite())
        .collect();
    if seen.len() < 4 {
        return None;
    }
    seen.sort_unstable_by(f64::total_cmp);
    // Выбросы у разрывов не должны сплющить кривую.
    let near = |share: usize| seen[(seen.len() * share / 100).min(seen.len() - 1)];
    let (low, high) = (near(2).min(0.0), near(98).max(0.0));
    let high = if high - low < 1e-6 { low + 1.0 } else { high };
    let spare = (high - low) * 0.06;
    let (low, high) = (low - spare, high + spare);
    let across = |x: f64| ((x - from) / (to - from) * 300.0 - 150.0) as f32;
    let up = |y: f64| ((y - low) / (high - low) * 232.0 + 14.0) as f32;

    let mut chart = Chart::default();
    let (ax, ay) = (across(0.0).clamp(-150.0, 150.0), up(0.0).clamp(14.0, 246.0));
    chart.lines = vec![
        "part axes 0 0 -4".to_owned(),
        format!("rod deep -164 {ay:.1} -4 160 {ay:.1} -4 2 2"),
        format!("cone deep 160 {ay:.1} -4 6 .1 14 tilt 0 0 -90"),
        format!("rod deep {ax:.1} 2 -4 {ax:.1} 256 -4 2 2"),
        format!("cone deep {ax:.1} 256 -4 6 .1 14"),
    ];
    let (side, tall) = (
        round_step((to - from) / 6.0),
        round_step((high - low) / 5.0),
    );
    for x in marks(from, to, side).map(across) {
        let (a, b) = (ay - 5.0, ay + 5.0);
        chart.draw(format!(
            "rod deep {x:.1} {a:.1} -4 {x:.1} {b:.1} -4 1.5 1.5"
        ));
    }
    for y in marks(low, high, tall).map(up) {
        let (a, b) = (ax - 5.0, ax + 5.0);
        chart.draw(format!(
            "rod deep {a:.1} {y:.1} -4 {b:.1} {y:.1} -4 1.5 1.5"
        ));
    }

    // Там, где функции нет или она ушла за край, кривая рвётся.
    let is_seen = |p: &[f64; 2]| p[1].is_finite() && (low..=high).contains(&p[1]);
    let runs = points.chunk_by(|a, b| is_seen(a) && is_seen(b));
    for (number, run) in runs.filter(|run| run.len() > 1).enumerate() {
        let last = run.len() - 1;
        let kept = run.iter().enumerate();
        let kept = kept.filter(|(i, _)| i % FINER == 0 || *i == last);
        let mut path = String::new();
        for (_, [x, y]) in kept {
            // Запись в строку не отказывает.
            let _ = write!(path, " {:.1} {:.1} 8", across(*x), up(*y));
        }
        let [x, y] = run[0];
        let (x, y) = (across(x), up(y));
        chart.draw(format!("part curve{number} {x:.1} {y:.1} 8"));
        chart.draw(format!("tube accent 5 5{path}"));
    }
    let mut label = |text: &str, at| chart.label("axes", text, Spot::At(at));
    label("x", [172.0, ay - 4.0, 0.0]);
    label("y", [ax + 12.0, 262.0, 0.0]);
    if (from..=to).contains(&side) {
        label(&shown(side), [across(side), ay - 18.0, 0.0]);
    }
    if (low..=high).contains(&tall) {
        label(&shown(tall), [ax - 16.0, up(tall), 0.0]);
    }
    chart.big = Some(format!("y = {}", in_line(bare)));
    Some(chart)
}

/// Деления через ровный шаг; у нуля стоит ось.
fn marks(from: f64, to: f64, step: f64) -> impl Iterator<Item = f64> {
    let first = (from / step).ceil();
    let all = (0..40).map(move |i| (first + f64::from(i)) * step);
    all.take_while(move |v| *v <= to + 1e-9)
        .filter(move |v| v.abs() > step / 9.0)
}

/// Ближайший ровный шаг: 1, 2, 5 и те же с нулями.
fn round_step(step: f64) -> f64 {
    let ten = 10_f64.powf(step.log10().floor());
    let share = step / ten;
    let even = [(1.5, 1.0), (3.5, 2.0), (7.5, 5.0)];
    let found = even.into_iter().find(|(below, _)| share < *below);
    found.map_or(10.0, |(_, even)| even) * ten
}

/// Число, как его пишут на оси.
fn shown(value: f64) -> String {
    let digits = (2.0 - value.abs().log10().floor()).clamp(0.0, 6.0) as usize;
    let text = format!("{value:.digits$}");
    let text = if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        text
    };
    text.replace('.', ",").replace('-', "−")
}
