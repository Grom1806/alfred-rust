//! То, чем хозяин говорит с Альфредом не словами: кнопки, ползунок, выбор одного из нескольких.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::loose::{is_time, number, words};
use super::piece::{Desk, Piece, beside, id};
use super::plan::{Block, Press};
use crate::deed::{Deed, Did, pick};
use crate::kit::{Rect, Side, SliderAsk, Style, Ui, spread};
use crate::line::Say;

/// Фраза с выбранным значением. Место для него отмечено скобками, а если их забыли, оно встаёт в
/// конец. Без фразы прибор только помнит значение: «Вес 60» из одного имени это не просьба.
fn phrase(say: &str, value: &str) -> Option<Say> {
    let say = say.trim();
    let said = if say.contains("{}") {
        say.replace("{}", value)
    } else {
        format!("{say} {value}")
    };
    (!say.is_empty()).then_some(Say::Ask(said))
}

/// Кнопки в ряд. Первая в окне главная, она залита чернилами.
pub(super) struct Buttons {
    n: usize,
    of: Vec<Press>,
    has_main: bool,
    /// Кнопка, которую нажали словами: по ней пробежит та же живая точка.
    pressed: Option<usize>,
}

impl Buttons {
    const HIGH: f32 = 46.0;
    const GAP: f32 = 10.0;
    const STYLE: Style = Style::new(16.0).strong().side(Side::Middle);

    pub(super) fn new(n: usize, of: Vec<Press>, has_main: bool) -> Self {
        Self {
            n,
            of,
            has_main,
            pressed: None,
        }
    }

    /// Места кнопок: в ряд, пока помещаются, потом следующий ряд.
    fn lay(&self, ui: &mut Ui<'_>, wide: f32) -> Vec<Rect> {
        let mut at = [0.0, 0.0];
        let mut placed = Vec::with_capacity(self.of.len());
        for press in &self.of {
            let [text, _] = ui.measure(&press.name, Self::STYLE, 600.0);
            let w = (text + 44.0).clamp(92.0_f32.min(wide), wide);
            if at[0] > 0.0 && at[0] + w > wide {
                at = [0.0, at[1] + Self::HIGH + Self::GAP];
            }
            placed.push(Rect::new(at[0], at[1], w, Self::HIGH));
            at[0] += w + Self::GAP;
        }
        placed
    }

    fn button(&self, ui: &mut Ui<'_>, i: usize, press: &Press, place: Rect) -> bool {
        let me = id("press", self.n, i);
        let is_said = self.pressed == Some(i);
        let touch = ui.button(me, place);
        let is_main = self.has_main && i == 0;
        let (ink, paper, mint, live) = (ui.look.ink, ui.look.paper, ui.look.mint, ui.look.live);
        let (sheet, words) = if is_main {
            (ink.mix(paper, touch.warm * 0.1), paper)
        } else {
            (mint.mix(ink, touch.warm * 0.07), ink)
        };
        let down = ui.spring(id("press down", self.n, i), f32::from(touch.is_led()), 24.0);
        let place = place.shrink(down * 1.5);
        ui.fill(place, 12.0, sheet);
        ui.line_in(&press.name, Self::STYLE, place.inset(14.0, 0.0), words);
        // Под рукой вдоль нижнего края проступают точки, а нажали, и по ним пробегает живая.
        let run = id("press run", self.n, i);
        if touch.clicked || is_said {
            ui.set_spring(run, 0.0);
        }
        let ran = ui.spring(run, 1.0, 4.6);
        let track = place.inset(16.0, 0.0);
        let y = place.bottom() - 8.0;
        let count = (track.w / 6.4).round().max(1.0);
        let head = track.x + track.w * ran;
        for step in 0..=count as usize {
            let x = track.x + track.w * step as f32 / count;
            let near = (-(x - touch.at[0]).powi(2) / 900.0).exp() * touch.warm;
            let tail = spread(90.0, 0.0, (head - x).abs()) * (1.0 - ran) * 1.6;
            ui.dot([x, y], 1.7 * near.max(tail.min(1.0)), words);
        }
        if ran < 0.99 {
            ui.dot([head, y], 3.6 * (1.0 - ran).powf(0.3), live);
        }
        if press.say.to_lowercase() != press.name.to_lowercase() {
            ui.tip(me, touch, place, &format!("Скажет: {}", press.say));
        }
        touch.clicked
    }
}

impl Piece for Buttons {
    fn high(&mut self, ui: &mut Ui<'_>, wide: f32) -> f32 {
        let last = self.lay(ui, wide).last().copied().unwrap_or_default();
        last.bottom()
    }

    fn least(&self) -> f32 {
        130.0
    }

    /// Лучше всего, когда все они стоят в один ряд.
    fn likes(&self) -> f32 {
        let one = |press: &Press| press.name.chars().count() as f32 * 9.8 + 44.0 + Self::GAP;
        let all: f32 = self.of.iter().map(one).sum();
        if all > 600.0 { 420.0 } else { all.max(380.0) }
    }

    fn draw(&mut self, ui: &mut Ui<'_>, place: Rect, desk: &mut Desk) {
        for (i, at) in self.lay(ui, place.w).into_iter().enumerate() {
            let Some(press) = self.of.get(i) else {
                continue;
            };
            if self.button(ui, i, press, at.moved(place.x, place.y)) {
                desk.says.push(Say::Ask(press.say.clone()));
            }
        }
        self.pressed = None;
    }

    fn names(&self, deed: &Deed) -> Vec<String> {
        let is_press = matches!(deed, Deed::Press(_));
        let of = self.of.iter().filter(|_| is_press);
        of.map(|press| press.name.clone()).collect()
    }

    fn does(&mut self, deed: &Deed, _now: f64, desk: &mut Desk) -> Did {
        let Deed::Press(name) = deed else {
            return Did::No;
        };
        let Some(at) = self.of.iter().position(|press| press.name == *name) else {
            return Did::No;
        };
        let say = self.of.get(at).map(|press| Say::Ask(press.say.clone()));
        desk.says.extend(say);
        self.pressed = Some(at);
        Did::Done
    }
}

/// Ползунок: фраза с числом уходит, когда его отпустили.
pub(super) struct Slider {
    n: usize,
    name: String,
    span: [f64; 2],
    step: Option<f64>,
    say: String,
    /// Где он стоял в описании.
    asked: f64,
    at: f64,
    /// Его ведёт рука.
    held: bool,
    /// Двигали клавишами: сказать, когда перестанут.
    due: Option<f64>,
}

/// Что помнится о ползунке.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct SliderKept {
    asked: f64,
    at: f64,
}

impl Slider {
    /// Строка с именем и числом.
    const TOP: f32 = 42.0;
    const TRACK: f32 = 38.0;
    const SIZE: f32 = 38.0;
    /// Столько секунд после клавиш ползунок считается отпущенным.
    const STILL: f64 = 0.6;

    pub(super) fn new(
        n: usize,
        name: String,
        span: [f64; 2],
        at: f64,
        step: Option<f64>,
        say: String,
    ) -> Self {
        Self {
            n,
            name,
            span,
            step,
            say,
            asked: at,
            at,
            held: false,
            due: None,
        }
    }

    /// Шаг, если его не назвали: у длинного ползунка целые, у короткого доли.
    fn step(&self) -> f64 {
        let [low, high] = self.span;
        self.step.unwrap_or(match high - low {
            span if span >= 10.0 => 1.0,
            span if span >= 1.5 => 0.1,
            _ => 0.01,
        })
    }

    fn near(&self, at: f64) -> f64 {
        let ([low, high], step) = (self.span, self.step());
        (((at - low) / step).round() * step + low).clamp(low, high)
    }

    fn text(&self, at: f64) -> String {
        let step = self.step();
        let signs = (0..3).find(|signs| {
            let whole = step * 10_f64.powi(*signs);
            (whole - whole.round()).abs() < 1e-6
        });
        let signs = signs.unwrap_or(3) as usize;
        format!("{at:.signs$}").replace('.', ",")
    }

    fn tell(&mut self, desk: &mut Desk) {
        self.due = None;
        self.held = false;
        desk.says.extend(phrase(&self.say, &self.text(self.at)));
    }
}

impl Piece for Slider {
    fn high(&mut self, _ui: &mut Ui<'_>, _wide: f32) -> f32 {
        Self::TOP + Self::TRACK
    }

    fn least(&self) -> f32 {
        180.0
    }

    fn draw(&mut self, ui: &mut Ui<'_>, place: Rect, desk: &mut Desk) {
        let now = ui.now();
        let track = Rect::new(
            place.x - 9.0,
            place.y + Self::TOP,
            place.w + 18.0,
            Self::TRACK,
        );
        let ask = SliderAsk {
            name: &self.name,
            low: self.span[0] as f32,
            high: self.span[1] as f32,
            at: self.at as f32,
            usual: None,
        };
        match ui.slider(id("slide", self.n, 0), track, &ask) {
            Some(to) => {
                let to = f64::from(to);
                self.held = ui.hands.is_holding();
                let step = self.step();
                let near = self.near(to);
                // Стрелка двигает хотя бы на один шаг, каким бы крупным он ни был.
                let is_same = (near - self.at).abs() < step / 2.0;
                self.at = if is_same && !self.held {
                    self.near(self.at + step.copysign(to - self.at))
                } else {
                    near
                };
                self.due = Some(now + Self::STILL);
                desk.touched = true;
            }
            None if self.held || self.due.is_some_and(|due| due <= now) => self.tell(desk),
            None => {}
        }
        if let Some(due) = self.due {
            ui.wake_in(due - now);
        }
        let (ink, text) = (ui.look.ink, self.text(self.at));
        let wide = ui.digits_wide(&text, Self::SIZE);
        // Число прижато к правому краю, а имя стоит на одной с ним линии.
        let digits = id("slide at", self.n, 0);
        let left = place.right() - wide - 1.0;
        ui.digits(digits, [left, place.y], &text, Self::SIZE, ink);
        let from = (place.x, place.y, Self::SIZE);
        beside(
            ui,
            &self.name,
            Style::new(16.0),
            from,
            place.w - wide - 20.0,
            ink,
        );
    }

    fn kept(&self, _now: f64) -> Value {
        let kept = SliderKept {
            asked: self.asked,
            at: self.at,
        };
        serde_json::to_value(kept).unwrap_or_default()
    }

    fn recall(&mut self, kept: &Value, _now: Option<f64>) {
        let Ok(kept) = SliderKept::deserialize(kept) else {
            return;
        };
        if (kept.asked - self.asked).abs() < 1e-9 {
            self.at = self.near(kept.at);
        }
    }

    fn live(&self, block: &mut Block, _now: f64) {
        if let Block::Slider { at, .. } = block {
            *at = self.at;
        }
    }

    fn takes(&self, deed: &Deed) -> bool {
        match deed {
            Deed::Set(value) | Deed::By(value) => number(value).is_some() && !is_time(value),
            _ => false,
        }
    }

    fn does(&mut self, deed: &Deed, _now: f64, desk: &mut Desk) -> Did {
        let to = match deed {
            Deed::Set(value) => number(value),
            Deed::By(value) => number(value).map(|by| self.at + by),
            _ => None,
        };
        let to = to.map_or(self.at, |to| self.near(to));
        if (to - self.at).abs() < 1e-9 {
            return Did::Same;
        }
        self.at = to;
        self.tell(desk);
        desk.touched = true;
        Did::Done
    }

    fn hear(&mut self, block: &Block) {
        if let Block::Slider { at, .. } = block {
            self.asked = *at;
        }
    }
}

/// Выбор одного: остановки на нити из точек, живая точка катится к выбранной.
pub(super) struct Choice {
    n: usize,
    name: String,
    of: Vec<String>,
    say: String,
    asked: usize,
    at: usize,
}

/// Что помнится о выборе.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct ChoiceKept {
    /// Что было выбрано в описании.
    asked: String,
    at: String,
}

impl Choice {
    const NAME: f32 = 34.0;
    /// Высота выбора в ряд: слова и нить под ними.
    const ROW: f32 = 52.0;
    /// Высота одной строки, если они стоят столбиком.
    const LINE: f32 = 40.0;
    const STYLE: Style = Style::new(16.0);

    pub(super) fn new(n: usize, name: String, of: Vec<String>, at: usize, say: String) -> Self {
        Self {
            n,
            name,
            of,
            say,
            asked: at,
            at,
        }
    }

    /// Какую остановку назвали.
    fn find(&self, value: &Value) -> Option<usize> {
        pick(&words(value)?, self.of.iter().map(String::as_str))
    }

    fn choose(&mut self, at: usize, desk: &mut Desk) {
        self.at = at;
        desk.touched = true;
        let of = self.of.get(at).map_or("", String::as_str);
        desk.says.extend(phrase(&self.say, of));
    }

    /// Шаг между остановками, если все слова встают в ряд.
    fn step(&self, ui: &mut Ui<'_>, wide: f32) -> Option<f32> {
        const MOST: f32 = 132.0;
        let step = (wide / (self.of.len().max(2) - 1) as f32).min(MOST);
        let mut widest: f32 = 0.0;
        for name in &self.of {
            widest = widest.max(ui.measure(name, Self::STYLE.strong(), 600.0)[0]);
        }
        (widest + 16.0 <= step && self.of.len() <= 8).then_some(step)
    }

    fn named(&self) -> f32 {
        if self.name.is_empty() {
            0.0
        } else {
            Self::NAME
        }
    }

    /// Нить с остановками от `from`; `step`: насколько следующая дальше вправо или вниз. Живая точка
    /// на ней стоит у выбранной.
    fn rail(&self, ui: &mut Ui<'_>, from: [f32; 2], [dx, dy]: [f32; 2]) {
        const EVERY: f32 = 6.6;
        let long = dx + dy;
        let along = |t: f32| [from[0] + dx * t, from[1] + dy * t];
        let at = ui.spring(id("choice at", self.n, 0), self.at as f32, 13.0);
        let (ink, pale, live) = (ui.look.ink, ui.look.rail, ui.look.live);
        let last = self.of.len().saturating_sub(1) as f32;
        let count = (last * long / EVERY).round().max(1.0);
        for i in 0..=count as usize {
            let t = i as f32 / count * last;
            let near = (-((t - at) * long).powi(2) / 260.0).exp();
            ui.dot(along(t), 1.2 + near * 1.3, pale.mix(ink, near));
        }
        for i in 0..self.of.len() {
            let warm = ui.warmth(id("choice", self.n, i));
            ui.dot(along(i as f32), 3.0 + warm * 1.2, ink);
        }
        ui.dot(along(at), 6.2, live);
    }

    /// Слово одной остановки. Отвечает, нажали ли.
    fn stop(&self, ui: &mut Ui<'_>, i: usize, area: Rect, words: Rect) -> bool {
        let touch = ui.button(id("choice", self.n, i), area);
        let is_open = i == self.at;
        let (ink, soft) = (ui.look.ink, ui.look.soft);
        let paint = if is_open {
            ink
        } else {
            soft.mix(ink, touch.warm)
        };
        let style = if is_open {
            Self::STYLE.strong()
        } else {
            Self::STYLE
        };
        if let Some(name) = self.of.get(i) {
            ui.line_in(name, style, words, paint);
        }
        touch.clicked
    }
}

impl Piece for Choice {
    fn high(&mut self, ui: &mut Ui<'_>, wide: f32) -> f32 {
        let of = match self.step(ui, wide - 12.0) {
            Some(_) => Self::ROW,
            None => Self::LINE * self.of.len() as f32,
        };
        self.named() + of
    }

    fn least(&self) -> f32 {
        170.0
    }

    fn draw(&mut self, ui: &mut Ui<'_>, place: Rect, desk: &mut Desk) {
        let (name, rest) = place.cut_top(self.named());
        let ink = ui.look.ink;
        ui.words(&self.name, Self::STYLE, name, ink);
        let mut asked = None;
        if let Some(step) = self.step(ui, place.w - 12.0) {
            let from = [rest.x + 6.0, rest.y + 38.0];
            for i in 0..self.of.len() {
                let x = from[0] + step * i as f32;
                let of = self.of.get(i).map_or("", String::as_str);
                let [wide, _] = ui.measure(of, Self::STYLE.strong(), 600.0);
                // Крайние слова не выходят за поля, остальные стоят над своей остановкой.
                let left = (x - wide / 2.0).min(place.right() - wide).max(place.x);
                let words = Rect::new(left, rest.y, wide + 4.0, 26.0);
                let area = Rect::new(x - step / 2.0, rest.y - 4.0, step, Self::ROW + 6.0);
                if self.stop(ui, i, area, words) {
                    asked = Some(i);
                }
            }
            self.rail(ui, from, [step, 0.0]);
        } else {
            for i in 0..self.of.len() {
                let y = rest.y + Self::LINE * i as f32;
                let area = Rect::new(rest.x - 6.0, y, rest.w + 12.0, Self::LINE);
                let words = Rect::new(rest.x + 30.0, y, rest.w - 30.0, Self::LINE);
                if self.stop(ui, i, area, words) {
                    asked = Some(i);
                }
            }
            let from = [rest.x + 8.0, rest.y + Self::LINE / 2.0];
            self.rail(ui, from, [0.0, Self::LINE]);
        }
        if let Some(at) = asked {
            self.choose(at, desk);
            ui.stay_awake();
        }
    }

    fn kept(&self, _now: f64) -> Value {
        let named = |at: usize| self.of.get(at).cloned().unwrap_or_default();
        let kept = ChoiceKept {
            asked: named(self.asked),
            at: named(self.at),
        };
        serde_json::to_value(kept).unwrap_or_default()
    }

    fn recall(&mut self, kept: &Value, _now: Option<f64>) {
        let Ok(kept) = ChoiceKept::deserialize(kept) else {
            return;
        };
        if self.of.get(self.asked) == Some(&kept.asked) {
            let at = self.of.iter().position(|of| *of == kept.at);
            self.at = at.unwrap_or(self.at);
        }
    }

    fn live(&self, block: &mut Block, _now: f64) {
        if let Block::Choice { at, .. } = block {
            *at = self.at;
        }
    }

    fn takes(&self, deed: &Deed) -> bool {
        matches!(deed, Deed::Set(value) if self.find(value).is_some())
    }

    fn names(&self, deed: &Deed) -> Vec<String> {
        if matches!(deed, Deed::Press(_)) {
            self.of.clone()
        } else {
            Vec::new()
        }
    }

    fn does(&mut self, deed: &Deed, _now: f64, desk: &mut Desk) -> Did {
        let to = match deed {
            Deed::Set(value) => self.find(value),
            Deed::Press(name) => self.of.iter().position(|of| of == name),
            _ => None,
        };
        match to {
            Some(at) if at == self.at => Did::Same,
            Some(at) => {
                self.choose(at, desk);
                Did::Done
            }
            None => Did::No,
        }
    }

    fn hear(&mut self, block: &Block) {
        if let Block::Choice { at, .. } = block {
            self.asked = *at;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_phrase_gets_its_value_even_if_its_place_was_forgotten() {
        let said = |say| match phrase(say, "40") {
            Some(Say::Ask(text)) => text,
            _ => String::new(),
        };
        assert_eq!(said("громкость {} из ста"), "громкость 40 из ста");
        assert_eq!(said("громкость"), "громкость 40");
        assert_eq!(said(" "), "");
    }

    #[test]
    fn a_slider_stops_only_at_its_steps() {
        let slider = |span, step| Slider::new(0, String::new(), span, 0.0, step, String::new());
        let volume = slider([0.0, 100.0], None);
        assert_eq!(volume.text(volume.near(39.6)), "40");
        let speed = slider([0.5, 2.0], Some(0.25));
        assert_eq!(speed.text(speed.near(1.31)), "1,25");
        let share = slider([0.0, 5.0], None);
        assert_eq!(share.text(share.near(2.34)), "2,3");
    }
}
