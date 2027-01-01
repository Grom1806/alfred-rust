//! Время в окне: секундомер. Нить и кнопки у него те же, что у таймера.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::piece::{Caption, Desk, Piece, Tie, digits_fit, digits_high, id};
use super::plan::Block;
use super::time::{BEADS, CONTROLS, MOST, THREAD, controls, go_name, thread};
use crate::deed::{Deed, Did};
use crate::kit::{Rect, Ui};
use crate::player::clock as shown;

/// Секундомер.
pub(super) struct Watch {
    n: usize,
    name: Caption,
    /// Крупнее цифры не бывают.
    most: f32,
    /// Сколько натикало до последней остановки.
    passed: f64,
    /// Идёт с этого мига.
    since: Option<f64>,
    /// Пустить сразу.
    soon: bool,
}

/// Что помнится о секундомере.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct WatchKept {
    passed: f64,
    on: bool,
}

impl Watch {
    const RESET: &str = "Сбросить";

    pub(super) fn new(n: usize, name: String, go: bool) -> Self {
        Self {
            n,
            name: Caption::new(name),
            most: 0.0,
            passed: 0.0,
            since: None,
            soon: go,
        }
    }

    /// Начать не с нуля: секундомер переносят из другого окна, и столько он уже насчитал.
    pub(super) fn from(mut self, passed: f64) -> Self {
        self.passed = passed.clamp(0.0, MOST);
        self
    }

    fn passed(&self, now: f64) -> f64 {
        self.passed + self.since.map_or(0.0, |since| (now - since).max(0.0))
    }

    fn act(&mut self, what: usize, now: f64) {
        self.passed = if what == 0 { self.passed(now) } else { 0.0 };
        self.since = match (what, self.since) {
            (0, None) => Some(now),
            (0, Some(_)) | (_, None) => None,
            (_, Some(_)) => Some(now),
        };
    }

    /// Самая длинная надпись этого часа: от неё размер цифр, чтобы он не прыгал.
    fn widest(&self, now: f64) -> &'static str {
        match self.passed(now) {
            t if t < 600.0 => "0:00",
            t if t < 3_600.0 => "00:00",
            _ => "0:00:00",
        }
    }
}

impl Piece for Watch {
    fn high(&mut self, ui: &mut Ui<'_>, wide: f32) -> f32 {
        // Секундомер, который ещё не идёт, занимает столько же, сколько идущий.
        let size = digits_fit(ui, self.widest(ui.now()), wide * 0.84, self.most);
        self.name.high(ui) + digits_high(size * ui.look.text) + THREAD + CONTROLS
    }

    fn asks(&self, ui: &mut Ui<'_>, wide: f32, most: f32) -> Tie {
        let text = self.widest(ui.now());
        self.name.asks(digits_fit(ui, text, wide * 0.84, most))
    }

    fn tie(&mut self, tie: Tie) {
        self.name.tie(tie);
        self.most = tie.most;
    }

    fn least(&self) -> f32 {
        190.0
    }

    fn draw(&mut self, ui: &mut Ui<'_>, place: Rect, desk: &mut Desk) {
        let now = ui.now();
        let (ink, soft, live) = (ui.look.ink, ui.look.soft, ui.look.live);
        let mut y = self.name.draw(ui, place).y;
        let on = self.since.is_some();
        let passed = self.passed(now);
        let size = digits_fit(ui, self.widest(now), place.w * 0.84, self.most);
        let left = place.x - size * 0.06;
        let text = shown(passed as f32);
        let [wide, _] = ui.digits(id("watch", self.n, 0), [left, y], &text, size, ink);
        if !on && passed > 0.0 {
            // Остановлен: видно и десятые. На ходу они бы только мелькали.
            let tenth = format!(",{}", (passed * 10.0) as u64 % 10);
            let small = size * 0.46;
            let at = [left + wide + 2.0, y + (size - small) * 0.835];
            ui.digits(id("watch", self.n, 1), at, &tenth, small, soft);
        }
        y += digits_high(size * ui.look.text);
        let thin = Rect::new(place.x, y, place.w, THREAD);
        let second = passed % 60.0;
        let second = if on { second.floor() } else { second };
        let head = if on { live } else { ink };
        let share = second as f32 / (BEADS - 1) as f32;
        thread(
            ui,
            id("thread", self.n, 0),
            thin,
            share.min(1.0),
            head,
            None,
        );
        if on {
            ui.wake_in(1.001 - passed.fract());
        }
        let below = Rect::new(place.x, y + THREAD, place.w, CONTROLS);
        let words: &[&str] = if passed > 0.0 { &[Self::RESET] } else { &[] };
        if let (Some(what), _) = controls(ui, self.n, below, on, words) {
            self.act(what, now);
            desk.touched = true;
            ui.stay_awake();
        }
    }

    fn turn(&mut self, now: f64, _desk: &mut Desk) -> bool {
        let soon = std::mem::take(&mut self.soon);
        if soon && self.since.is_none() {
            self.since = Some(now);
        }
        soon
    }

    fn kept(&self, now: f64) -> Value {
        let kept = WatchKept {
            passed: self.passed(now),
            on: self.is_going(),
        };
        serde_json::to_value(kept).unwrap_or_default()
    }

    fn recall(&mut self, kept: &Value, now: Option<f64>) {
        let Ok(kept) = WatchKept::deserialize(kept) else {
            return;
        };
        // Просьба пустить закрытый секундомер начинает новый счёт.
        if self.soon && now.is_none() {
            return;
        }
        self.passed = kept.passed.clamp(0.0, MOST);
        self.since = now.filter(|_| kept.on);
    }

    fn live(&self, block: &mut Block, now: f64) {
        if let Block::Watch { run, .. } = block {
            *run = Some((self.passed(now).round(), self.is_going()));
        }
    }

    fn takes(&self, deed: &Deed) -> bool {
        matches!(deed, Deed::Go(_) | Deed::Reset)
    }

    fn names(&self, deed: &Deed) -> Vec<String> {
        if matches!(deed, Deed::Press(_)) {
            let names = [go_name(self.is_going()), Self::RESET];
            names.map(str::to_owned).to_vec()
        } else {
            Vec::new()
        }
    }

    fn does(&mut self, deed: &Deed, now: f64, desk: &mut Desk) -> Did {
        let was = (self.passed, self.is_going());
        match deed {
            Deed::Go(on) if *on != self.is_going() => self.act(0, now),
            Deed::Reset => self.act(1, now),
            Deed::Press(name) => self.act(usize::from(*name == Self::RESET), now),
            _ => {}
        }
        self.soon = false;
        if (self.passed, self.is_going()) == was && self.since != Some(now) {
            return Did::Same;
        }
        desk.touched = true;
        Did::Done
    }

    fn is_going(&self) -> bool {
        self.since.is_some() || self.soon
    }

    fn keys(&mut self, ui: &mut Ui<'_>, desk: &mut Desk) {
        if ui.take_key(crate::kit::Key::Space) {
            self.act(0, ui.now());
            desk.touched = true;
            ui.stay_awake();
        }
    }
}
