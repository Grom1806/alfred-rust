//! Время в окне: таймер. Главное в нём большие цифры, а под ними нить из шестидесяти точек, по которой
//! идёт живая. Такие же нить и кнопки у секундомера.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::loose::{secs, shift};
use super::piece::{Caption, Desk, Piece, Tie, digits_fit, digits_high, id};
use super::plan::Block;
use crate::deed::{Deed, Did};
use crate::kit::{Cursor, Icon, Id, Ink, Rect, Side, Style, Touch, Ui, mix};
use crate::line::Say;
use crate::player::clock as shown;

/// Точек на нити: столько секунд в минуте.
pub(super) const BEADS: usize = 60;
/// Высота нити вместе с воздухом вокруг.
pub(super) const THREAD: f32 = 34.0;
/// Высота кнопок под нитью.
pub(super) const CONTROLS: f32 = 48.0;
/// Дольше этого не звенит, даже если Альфред не сказал, что всё погашено.
const LONGEST: f64 = 250.0;
/// Дольше ста часов время не считаем: цифры не поместятся.
pub(super) const MOST: f64 = 359_999.0;

/// Нить: пройденное тёмное, впереди мелкие точки, на границе живая. `at` от 0 до 1.
pub(super) fn thread(
    ui: &mut Ui<'_>,
    me: Id,
    place: Rect,
    at: f32,
    live: Ink,
    wave: Option<f32>,
) -> Touch {
    let touch = ui.touch(me, place.inset(-6.0, 0.0));
    let step = place.w / BEADS as f32;
    let y = place.center()[1];
    let at = ui.spring(Id("thread at", me.1), at, 9.0);
    let head = mix(place.x + step / 2.0, place.right() - step / 2.0, at);
    let (ink, pale) = (ui.look.ink, ui.look.rail);
    let full = (step * 0.36).clamp(1.5, 2.6);
    for i in 0..BEADS {
        let x = place.x + (i as f32 + 0.5) * step;
        let near = (-(x - touch.at[0]).powi(2) / 420.0).exp() * touch.warm;
        let (mut r, paint) = if x <= head {
            (full, ink)
        } else {
            (full * 0.62, pale)
        };
        r += near * 1.7;
        if let Some(wave) = wave {
            // Время вышло: от середины к краям бегут волны.
            let far = (i as f32 / (BEADS - 1) as f32 - 0.5).abs() * 2.0;
            r = full * (0.75 + 0.75 * (0.5 + 0.5 * ((far * 1.6 - wave) * 6.3).cos()));
        }
        ui.dot([x, y], r, if wave.is_some() { live } else { paint });
    }
    if wave.is_none() {
        ui.dot([head, y], 5.4 + touch.warm * 0.8, live);
    }
    touch
}

/// Как называется кнопка с треугольником или чертами.
pub(super) const fn go_name(on: bool) -> &'static str {
    if on {
        "Остановить"
    } else {
        "Пустить"
    }
}

/// Кнопка «пустить или остановить» и слова справа от неё. Отвечает, что нажали: 0 кнопку, дальше
/// слова по порядку, и где эти слова кончились.
pub(super) fn controls(
    ui: &mut Ui<'_>,
    n: usize,
    place: Rect,
    on: bool,
    words: &[&str],
) -> (Option<usize>, f32) {
    let button = Rect::new(place.x - 11.0, place.y, 48.0, CONTROLS);
    let ink = ui.look.ink;
    let icon = if on { Icon::Pause } else { Icon::Play };
    let name = go_name(on);
    let mut asked = ui
        .icon_button(id("time go", n, 0), button, icon, 28.0, ink, name)
        .then_some(0);
    let mut x = button.right() + 14.0;
    for (i, text) in words.iter().enumerate() {
        let (clicked, wide) = ui.link(id("time do", n, i), [x, place.y + 13.0], text, 15.0);
        if clicked {
            asked = Some(i + 1);
        }
        x += wide + 22.0;
    }
    (asked, x)
}

/// Что с таймером.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Run {
    /// Стоит, осталось столько.
    Still(f64),
    /// Пустить, как только станет известно, который час.
    Soon(f64),
    /// Идёт и кончится в этот миг.
    Going(f64),
    /// Кончился в этот миг и звенит.
    Rings(f64),
    /// Кончился, и хозяин об этом знает.
    Over,
}

/// Таймер.
pub(super) struct Timer {
    n: usize,
    name: Caption,
    /// Крупнее цифры не бывают.
    most: f32,
    /// Сколько было в описании.
    asked: f64,
    /// Сколько всего сейчас: минуту могли добавить.
    all: f64,
    run: Run,
    /// В описании просили пустить его сразу.
    go: bool,
    /// Какая секунда на экране.
    seen: u32,
}

/// Что помнится о таймере.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct TimerKept {
    asked: f64,
    all: f64,
    rest: f64,
    on: bool,
    go: bool,
}

impl Timer {
    pub(super) fn new(n: usize, name: String, secs: f64, go: bool) -> Self {
        Self {
            n,
            name: Caption::new(name),
            most: 0.0,
            asked: secs,
            all: secs,
            run: if go {
                Run::Soon(secs)
            } else {
                Run::Still(secs)
            },
            go,
            seen: 0,
        }
    }

    /// Начать не с начала: таймер переносят из другого окна, и столько на нём осталось.
    pub(super) fn from(mut self, left: f64) -> Self {
        if left >= 1.0 {
            self.all = self.all.max(left);
            self.run = if self.go {
                Run::Soon(left)
            } else {
                Run::Still(left)
            };
        }
        self
    }

    fn rest(&self, now: f64) -> f64 {
        match self.run {
            Run::Still(rest) | Run::Soon(rest) => rest,
            Run::Going(until) => (until - now).max(0.0),
            Run::Rings(_) | Run::Over => 0.0,
        }
    }

    fn text(&self, now: f64) -> String {
        shown((self.rest(now) - 0.02).ceil() as f32)
    }

    /// Что стоит под нитью.
    const WORDS: [&str; 2] = ["Заново", "Ещё минута"];
    /// А это вместо кнопки «пустить», пока звенит.
    const STOP: &str = "Стоп";

    fn act(&mut self, what: usize, now: f64) {
        let rest = self.rest(now);
        let on = self.is_going();
        self.run = match what {
            // «Стоп» только гасит звонок: пустить снова это другое нажатие.
            0 if self.rings() => Run::Over,
            0 if on => Run::Still(rest),
            // Доиграл до конца: пускаем с начала.
            0 if rest <= 0.0 => Run::Going(now + self.all),
            0 => Run::Going(now + rest),
            1 => {
                self.all = self.asked;
                if on || rest <= 0.0 {
                    Run::Going(now + self.all)
                } else {
                    Run::Still(self.all)
                }
            }
            _ => {
                self.add(60.0, now);
                self.run
            }
        };
    }

    /// Прибавить времени, а с минусом убавить. Вышедшее время от этого снова идёт.
    fn add(&mut self, secs: f64, now: f64) {
        let rest = (self.rest(now) + secs).clamp(1.0, MOST);
        self.all = self.all.max(rest);
        self.run = match self.run {
            Run::Going(_) | Run::Rings(_) | Run::Over => Run::Going(now + rest),
            Run::Soon(_) => Run::Soon(rest),
            Run::Still(_) => Run::Still(rest),
        };
    }

    /// Другое время вместо прежнего: с него же начнёт и «Заново».
    fn set(&mut self, secs: f64, now: f64) {
        let secs = secs.round().clamp(1.0, MOST);
        (self.asked, self.all) = (secs, secs);
        self.run = match self.run {
            Run::Going(_) => Run::Going(now + secs),
            Run::Soon(_) => Run::Soon(secs),
            Run::Still(_) | Run::Rings(_) | Run::Over => Run::Still(secs),
        };
    }

    /// Кнопки, пока звенит: «Стоп» и рядом «Ещё минута», остальное сейчас ни к чему. Отвечает так же,
    /// как [`controls`].
    fn stop(&self, ui: &mut Ui<'_>, place: Rect, beat: f32) -> (Option<usize>, f32) {
        const WIDE: f32 = 116.0;
        const HIGH: f32 = 40.0;
        let button = Rect::new(place.x, place.y + 3.0, WIDE.min(place.w), HIGH);
        let touch = ui.button(id("time stop", self.n, 0), button);
        let push = id("time push", self.n, 0);
        ui.grainy(push, button, Self::STOP, touch, |_| beat * 0.6);
        let x = button.right() + 18.0;
        let more = id("time do", self.n, 1);
        let (clicked, wide) = ui.link(more, [x, place.y + 13.0], Self::WORDS[1], 15.0);
        let asked = touch.clicked.then_some(0).or(clicked.then_some(2));
        (asked, x + wide + 22.0)
    }
}

impl Piece for Timer {
    fn high(&mut self, ui: &mut Ui<'_>, wide: f32) -> f32 {
        let size = digits_fit(ui, &shown(self.all as f32), wide, self.most);
        self.name.high(ui) + digits_high(size * ui.look.text) + THREAD + CONTROLS
    }

    fn asks(&self, ui: &mut Ui<'_>, wide: f32, most: f32) -> Tie {
        let text = shown(self.all as f32);
        self.name.asks(digits_fit(ui, &text, wide, most))
    }

    fn tie(&mut self, tie: Tie) {
        self.name.tie(tie);
        self.most = tie.most;
    }

    fn least(&self) -> f32 {
        210.0
    }

    fn draw(&mut self, ui: &mut Ui<'_>, place: Rect, desk: &mut Desk) {
        let now = ui.now();
        let (ink, live) = (ui.look.ink, ui.look.live);
        let (is_over, rings) = match self.run {
            Run::Rings(since) => (true, Some((now - since) as f32)),
            run => (run == Run::Over, None),
        };
        let mut y = self.name.draw(ui, place).y;
        let size = digits_fit(ui, &shown(self.all as f32), place.w, self.most);
        let beats = rings.filter(|_| ui.may_move());
        let beat = beats.map_or(0.0, |t| 0.5 - 0.5 * (t * 5.2).cos());
        let paint = if is_over { live.mix(ink, beat) } else { ink };
        if beats.is_some() {
            ui.stay_awake();
        }
        let left = place.x - size * 0.06;
        let text = self.text(now);
        let key = id("time", self.n, 0);
        ui.digits(key, [left, y], &text, size, paint);
        y += digits_high(size * ui.look.text);
        let thin = Rect::new(place.x, y, place.w, THREAD);
        let share = (self.rest(now) / self.all.max(1.0)) as f32;
        let going = matches!(self.run, Run::Going(_));
        let head = if going { live } else { ink };
        let wave = is_over.then(|| beats.map_or(0.0, |t| t * 0.9));
        let color = if wave.is_some() { live } else { head };
        let touch = thread(ui, id("thread", self.n, 0), thin, share, color, wave);
        if touch.hot || touch.is_held() {
            ui.cursor(Cursor::Cross);
        }
        if touch.is_held() {
            // За нить таймер тянут: ставят, сколько осталось.
            let step = if self.all >= 600.0 { 15.0 } else { 5.0 };
            let part = ((touch.at[0] - thin.x) / thin.w).clamp(0.0, 1.0);
            let rest = (f64::from(part) * self.all / step).round() * step;
            let rest = rest.clamp(step.min(self.all), self.all);
            self.run = if going {
                Run::Going(now + rest)
            } else {
                Run::Still(rest)
            };
            desk.touched = true;
        }
        let below = Rect::new(place.x, y + THREAD, place.w, CONTROLS);
        let (asked, x) = if rings.is_some() {
            self.stop(ui, below, beat)
        } else {
            controls(ui, self.n, below, going, &Self::WORDS)
        };
        if is_over {
            const STYLE: Style = Style::new(15.0).strong().side(Side::Right);
            let accent = ui.look.accent;
            let [wide, _] = ui.measure("Время вышло", STYLE, 300.0);
            if x + wide <= below.right() {
                ui.line_in("Время вышло", STYLE, below, accent);
            }
        }
        if let Some(what) = asked {
            self.act(what, now);
            desk.touched = true;
            ui.stay_awake();
        }
    }

    fn turn(&mut self, now: f64, desk: &mut Desk) -> bool {
        match self.run {
            Run::Soon(rest) => {
                self.run = Run::Going(now + rest);
                true
            }
            Run::Going(until) if until <= now => {
                self.run = Run::Rings(now);
                let name = if self.name.text.is_empty() {
                    &desk.name
                } else {
                    &self.name.text
                };
                desk.says.push(Say::Rang(name.clone()));
                desk.touched = true;
                true
            }
            Run::Going(until) => {
                // Сменилась секунда: она стоит и в названии окна.
                let second = (until - now - 0.02).ceil() as u32;
                std::mem::replace(&mut self.seen, second) != second
            }
            Run::Rings(since) if now - since >= LONGEST => {
                self.run = Run::Over;
                true
            }
            Run::Still(_) | Run::Rings(_) | Run::Over => false,
        }
    }

    fn next_turn(&self, now: f64) -> Option<f64> {
        match self.run {
            Run::Soon(_) => Some(now),
            Run::Going(until) => {
                let rest = (until - now).max(0.0);
                // Цифра сменится, когда от остатка отойдёт целая секунда.
                Some(until - (rest - 0.02).ceil().max(1.0) + 1.021)
                    .map(|at| if rest <= 1.02 { until } else { at.max(now) })
            }
            Run::Rings(since) => Some(since + LONGEST),
            Run::Still(_) | Run::Over => None,
        }
    }

    fn brief(&self, now: f64) -> Option<String> {
        match self.run {
            Run::Going(_) => Some(self.text(now)),
            Run::Rings(_) | Run::Over => Some("Время вышло".to_owned()),
            Run::Still(_) | Run::Soon(_) => None,
        }
    }

    fn kept(&self, now: f64) -> Value {
        let kept = TimerKept {
            asked: self.asked,
            all: self.all,
            rest: self.rest(now),
            on: self.is_going(),
            go: self.go,
        };
        serde_json::to_value(kept).unwrap_or_default()
    }

    fn recall(&mut self, kept: &Value, now: Option<f64>) {
        let Ok(kept) = TimerKept::deserialize(kept) else {
            return;
        };
        let is_other = (kept.asked - self.asked).abs() > 0.5;
        let is_over = kept.rest <= 0.0;
        // Другое время ставят на ходу: шедший таймер не встаёт от того, что рядом поправили окно.
        if is_other && kept.on && now.is_some() {
            self.run = Run::Soon(self.rest(0.0));
        }
        // Просьба пустить закрытый начинает его с начала.
        if is_other || (self.go && (now.is_none() || is_over)) {
            return;
        }
        self.all = kept.all.clamp(1.0, MOST);
        let rest = if is_over {
            self.all
        } else {
            kept.rest.min(self.all)
        };
        self.run = match now {
            Some(now) if kept.on => Run::Going(now + rest),
            // Пускают то, что стояло, но не то, что хозяин остановил сам.
            Some(_) if self.go && !kept.go => Run::Soon(rest),
            _ => Run::Still(rest),
        };
    }

    fn again(&mut self) {
        if self.go && matches!(self.run, Run::Rings(_) | Run::Over) {
            self.run = Run::Soon(self.all);
        }
    }

    fn live(&self, block: &mut Block, now: f64) {
        if let Block::Timer { secs, run, .. } = block {
            *secs = self.all.round();
            *run = Some((self.rest(now).round(), self.is_going()));
        }
    }

    fn takes(&self, deed: &Deed) -> bool {
        match deed {
            Deed::Go(_) | Deed::Reset => true,
            Deed::Set(value) | Deed::By(value) => secs(value).is_some(),
            _ => false,
        }
    }

    fn names(&self, deed: &Deed) -> Vec<String> {
        let go = go_name(self.is_going());
        let mut names = vec![if self.rings() { Self::STOP } else { go }];
        names.extend(Self::WORDS);
        let is_press = matches!(deed, Deed::Press(_));
        names.retain(|_| is_press);
        names.into_iter().map(str::to_owned).collect()
    }

    fn does(&mut self, deed: &Deed, now: f64, desk: &mut Desk) -> Did {
        let (was, all) = (self.run, self.all);
        match deed {
            Deed::Go(true) if !self.is_going() => self.act(0, now),
            // Вышедшее время остановить значит услышать: таймер снова готов.
            Deed::Go(false) => {
                self.run = match self.run {
                    Run::Going(_) | Run::Soon(_) => Run::Still(self.rest(now)),
                    Run::Rings(_) | Run::Over => Run::Still(self.all),
                    Run::Still(rest) => Run::Still(rest),
                }
            }
            Deed::Reset => self.act(1, now),
            Deed::Set(value) => self.set(secs(value).unwrap_or(self.all), now),
            Deed::By(value) => self.add(shift(value).unwrap_or(0.0), now),
            Deed::Press(name) if *name == Self::WORDS[0] => self.act(1, now),
            Deed::Press(name) if *name == Self::WORDS[1] => self.act(2, now),
            Deed::Press(_) => self.act(0, now),
            _ => {}
        }
        if self.run == was && (self.all - all).abs() < 0.01 {
            return Did::Same;
        }
        desk.touched = true;
        Did::Done
    }

    fn is_going(&self) -> bool {
        matches!(self.run, Run::Going(_) | Run::Soon(_))
    }

    fn rings(&self) -> bool {
        matches!(self.run, Run::Rings(_))
    }

    fn hushed(&mut self) {
        if self.rings() {
            self.run = Run::Over;
        }
    }

    fn hear(&mut self, block: &Block) {
        if let Block::Timer { secs, go, .. } = block {
            (self.asked, self.go) = (*secs, *go);
        }
    }

    fn keys(&mut self, ui: &mut Ui<'_>, desk: &mut Desk) {
        if ui.take_key(crate::kit::Key::Space) {
            self.act(0, ui.now());
            desk.touched = true;
            ui.stay_awake();
        }
    }
}

#[cfg(test)]
mod tests;
