//! Тревога: красная строка перед тем, чего не вернуть, и красное окно перед полным доступом.
//!
//! Альфред верит здесь не своей просьбе, а ответу лица. Строка отвечает с кадра, на котором её уже
//! можно прочесть, и срок «стоп» считается от него. Окно отвечает «да», только если хозяин нажал и
//! отпустил кнопку настоящей мышью: руки самого Альфреда до неё не достают.

use serde::{Deserialize, Serialize};

use crate::form::{Form, Rect};
use crate::math::lerp;
use crate::scene::{Page, Tone};

/// Красная строка: что Альфред сейчас сделает.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Warning {
    /// Номер, с которым вернётся ответ.
    pub id: u32,
    /// Слова; пусто, если строку пора убрать.
    #[serde(default)]
    pub text: Box<str>,
    /// Сколько миллисекунд ей гореть.
    #[serde(default)]
    pub ms: u32,
}

/// Красное окно с двумя кнопками.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Red {
    /// Номер, с которым вернётся ответ.
    pub id: u32,
    /// Заголовок; если нет ни его, ни текста, окно пора убрать.
    #[serde(default)]
    pub title: Box<str>,
    /// Чем грозит согласие.
    #[serde(default)]
    pub text: Box<str>,
    /// Согласиться. Эту кнопку нажимает только настоящая мышь.
    #[serde(default)]
    pub yes: Box<str>,
    /// Оставить как есть.
    #[serde(default)]
    pub no: Box<str>,
}

impl Red {
    /// Это просьба убрать окно, а не показать.
    pub fn is_empty(&self) -> bool {
        self.title.is_empty() && self.text.is_empty()
    }

    /// Лист, которым окно станет.
    pub fn page(&self) -> Page {
        Page {
            title: self.title.to_string(),
            text: self.text.to_string(),
            buttons: vec![self.yes.to_string(), self.no.to_string()],
            tone: Tone::Red,
            ..Page::default()
        }
    }
}

/// Чем ответило лицо.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Said {
    /// Строка на экране, её можно прочесть.
    Shown,
    /// Показать нельзя: хозяин занят во весь экран, экран заблокирован, пришло другое.
    Hidden,
    /// Хозяин согласился.
    Yes,
    /// Хозяин оставил как есть или не ответил.
    No,
}

/// Ответ о строке или об окне с номером `id`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Answer {
    /// Номер из просьбы.
    pub id: u32,
    /// Что ответило лицо.
    pub said: Said,
}

/// Капли смыкаются за столько секунд: предупреждение не ждёт красоты.
const CLOSES: f64 = 0.22;
/// С такой доли роста слова проступили целиком.
const READABLE: f32 = 1.12;
/// Больше этого рост капель на вид не меняет ничего.
const CLOSED: f32 = 1.3;
/// Столько строка ещё стоит, если срок вышел, а Альфред о ней молчит.
const LINGERS: f64 = 0.4;

/// Красная строка на экране.
#[derive(Debug)]
pub struct Strip {
    warning: Warning,
    /// Первый кадр с ней.
    born: Option<f64>,
    /// С этой секунды её видно, и отсюда идёт срок.
    seen: Option<f64>,
    /// С этой секунды она расходится.
    leaves: Option<f64>,
}

impl Strip {
    /// Ещё не показанная.
    pub fn new(warning: Warning) -> Self {
        Self {
            warning,
            born: None,
            seen: None,
            leaves: None,
        }
    }

    /// Её номер.
    pub fn id(&self) -> u32 {
        self.warning.id
    }

    /// Её слова.
    pub fn text(&self) -> &str {
        &self.warning.text
    }

    /// Ответа о ней ещё не было.
    pub fn is_awaited(&self) -> bool {
        self.seen.is_none()
    }

    /// Больше не нужна: начинает расходиться.
    pub fn leave(&mut self, now: f64) {
        self.leaves.get_or_insert(now);
    }

    /// Насколько сомкнулись капли в секунду `now`. `None`: строки на экране больше нет.
    pub fn grown(&mut self, now: f64) -> Option<f32> {
        let born = *self.born.get_or_insert(now);
        let burns = f64::from(self.warning.ms) / 1000.0;
        if self.seen.is_some_and(|seen| now - seen > burns + LINGERS) {
            self.leave(now);
        }
        let grown = (((now - born) / CLOSES) as f32).min(CLOSED);
        let Some(leaves) = self.leaves else {
            return Some(grown.max(0.01));
        };
        let left = grown - ((now - leaves) / CLOSES) as f32;
        (left > 0.0).then_some(left)
    }

    /// Какая доля срока ещё не вышла.
    pub fn left(&self, now: f64) -> f32 {
        let burns = f64::from(self.warning.ms.max(1)) / 1000.0;
        let passed = self.seen.map_or(0.0, |seen| (now - seen) / burns);
        1.0 - passed.clamp(0.0, 1.0) as f32
    }

    /// Кадр секунды `now` показан. `true`: он первый, на котором строку можно прочесть.
    pub fn shown(&mut self, now: f64) -> bool {
        let is_new = self.seen.is_none()
            && self.leaves.is_none()
            && self.grown(now).is_some_and(|grown| grown >= READABLE);
        if is_new {
            self.seen = Some(now);
        }
        is_new
    }

    /// Её место: посередине сверху, где ни лист, ни сцена дела не стоят.
    pub fn place(free: Rect, [wide, high]: [f32; 2]) -> Rect {
        const BELOW: f32 = 34.0;
        Rect {
            x: (free.x + (free.w - wide) / 2.0).round(),
            y: (free.y + BELOW).round(),
            w: wide,
            h: high,
        }
    }
}

/// Кнопка красного окна.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// Согласиться.
    Yes,
    /// Оставить как есть.
    No,
}

impl Key {
    /// Кнопка с этим номером на листе.
    pub fn numbered(number: usize) -> Option<Self> {
        [Self::Yes, Self::No].get(number).copied()
    }
}

/// Столько окно стоит открытым, прежде чем согласие заработает: щелчок, который хозяин начал ещё
/// до окна, согласием не станет.
const SHUT: f64 = 1.5;

/// Красное окно на экране: чья рука и что на нём нажала.
#[derive(Debug)]
pub struct Gate {
    id: u32,
    /// Когда лист сомкнулся и его стало можно прочесть.
    whole: Option<f64>,
    /// Кнопка, которую нажали и ещё не отпустили.
    held: Option<Key>,
}

impl Gate {
    /// Ещё не показанное окно.
    pub fn new(id: u32) -> Self {
        Self {
            id,
            whole: None,
            held: None,
        }
    }

    /// Номер окна.
    pub fn id(&self) -> u32 {
        self.id
    }

    /// Стоит ли лист целиком в секунду `now`.
    pub fn stands(&mut self, is_whole: bool, now: f64) {
        if is_whole {
            self.whole.get_or_insert(now);
        } else {
            // Лист пишется заново, например на другом экране: прочесть его ещё нельзя.
            self.whole = None;
            self.held = None;
        }
    }

    /// Насколько открыта кнопка согласия, от 0 до 1.
    pub fn opened(&self, now: f64) -> f32 {
        let since = self.whole.map_or(0.0, |whole| (now - whole) / SHUT);
        since.clamp(0.0, 1.0) as f32
    }

    /// Кнопка согласия ещё открывается, и это видно.
    pub fn is_opening(&self, now: f64) -> bool {
        const LAST_FRAME: f64 = 0.1;
        self.whole
            .is_some_and(|whole| now - whole < SHUT + LAST_FRAME)
    }

    /// На `key` нажали. `real`: настоящей мышью, а не программой.
    pub fn press(&mut self, key: Option<Key>, real: bool, now: f64) {
        let takes = |key: &Key| match key {
            Key::Yes => real && self.opened(now) >= 1.0,
            // Отказаться можно чем угодно: это безопасная сторона.
            Key::No => self.whole.is_some(),
        };
        self.held = key.filter(takes);
    }

    /// Кнопку мыши отпустили над `key`. Ответ, если это было нажатие целиком.
    pub fn release(&mut self, key: Option<Key>, real: bool) -> Option<Said> {
        let held = self.held.take()?;
        match held {
            _ if key != Some(held) => None,
            Key::Yes => real.then_some(Said::Yes),
            Key::No => Some(Said::No),
        }
    }
}

/// Красная точка у лица: полный доступ включён.
#[derive(Debug, Default)]
pub struct Spark {
    at: Option<[f32; 2]>,
    shown: f32,
}

impl Spark {
    /// Идёт к месту `to`, а без места гаснет. Ответ: где она и насколько видна.
    pub fn step(&mut self, to: Option<[f32; 2]>, dt: f32) -> Option<([f32; 2], f32)> {
        const FADES: f32 = 9.0;
        let soft = 1.0 - (-dt * FADES).exp();
        if let Some(to) = to {
            // Погасшая загорается сразу на новом месте, а не едет через весь экран.
            let from = self.at.filter(|_| self.shown > 0.05).unwrap_or(to);
            self.at = Some([0, 1].map(|i| lerp(from[i], to[i], soft)));
        }
        let wanted = if to.is_some() { 1.0 } else { 0.0 };
        self.shown = lerp(self.shown, wanted, soft);
        self.at
            .filter(|_| self.shown > 0.01)
            .map(|at| (at, self.shown))
    }

    /// Нужны ли ей ещё кадры, чтобы дойти до места `to`.
    pub fn moves(&self, to: Option<[f32; 2]>) -> bool {
        match (self.at, to) {
            (Some(at), Some(to)) => self.shown < 0.99 || (at[0] - to[0]).hypot(at[1] - to[1]) > 0.3,
            (None, Some(_)) => true,
            (_, None) => self.shown > 0.01,
        }
    }
}

/// Место красной точки у того, что собрано; `None`, если лица сейчас не видно.
pub fn corner(form: &Form) -> Option<[f32; 2]> {
    const INSIDE: f32 = 16.0;
    match form {
        Form::Away { .. } | Form::Rope { .. } => None,
        // Последняя точка волны.
        Form::Wave { room } => Some([room.x + room.w + 14.0, room.middle()[1]]),
        Form::Page { window: sheet }
        | Form::Figure {
            page: Some(sheet), ..
        } => Some([sheet.x + sheet.w - INSIDE, sheet.y + INSIDE]),
        Form::Figure {
            guest: Some(guest), ..
        } => {
            // У картины показа: справа от неё, у самой земли.
            const HALF: f32 = 168.0;
            let [x, y] = guest.view.foot;
            Some([x + HALF * guest.view.grow, y - INSIDE])
        }
        Form::Figure { taken, .. } => Some([taken.x + taken.w, taken.y + INSIDE]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_real_hand_on_an_open_button_says_yes() {
        let click = |down: (Option<Key>, bool, f64), up: (Option<Key>, bool)| {
            let mut gate = Gate::new(7);
            gate.stands(true, 10.0);
            gate.press(down.0, down.1, down.2);
            gate.release(up.0, up.1)
        };
        let (yes, no) = (Some(Key::Yes), Some(Key::No));
        assert_eq!(click((yes, true, 11.6), (yes, true)), Some(Said::Yes));
        // Нажала программа: целиком, только нажала или только отпустила.
        assert_eq!(click((yes, false, 11.6), (yes, false)), None);
        assert_eq!(click((yes, false, 11.6), (yes, true)), None);
        assert_eq!(click((yes, true, 11.6), (yes, false)), None);
        // Щелчок, который шёл ещё до окна, и палец, соскользнувший с другой кнопки.
        assert_eq!(click((yes, true, 11.4), (yes, true)), None);
        assert_eq!(click((no, true, 11.6), (yes, true)), None);
        assert_eq!(click((None, true, 11.6), (yes, true)), None);
        assert_eq!(click((no, false, 10.1), (no, false)), Some(Said::No));

        // Окно переехало на другой экран: ждать нужно заново.
        let mut gate = Gate::new(7);
        gate.stands(true, 0.0);
        gate.stands(false, 5.0);
        gate.stands(true, 6.0);
        gate.press(yes, true, 7.0);
        assert_eq!(gate.release(yes, true), None);
    }

    #[test]
    fn the_time_to_stop_runs_from_the_first_readable_frame() {
        let mut strip = Strip::new(Warning {
            id: 3,
            text: "Отправлю Ивану".into(),
            ms: 3000,
        });
        // Первый кадр пришёл поздно, и срок от этого не укоротился.
        let mut now = 100.0;
        while !strip.shown(now) {
            assert!(strip.is_awaited() && strip.left(now) > 0.999);
            now += 0.016;
        }
        assert!((0.2..0.3).contains(&(now - 100.0)), "{now}");
        assert!((strip.left(now + 1.5) - 0.5).abs() < 0.01);
        assert!(strip.grown(now + 3.0).is_some());
        // Альфред о ней забыл: уходит сама, и «видно» о ней больше не скажут.
        let gone = (0..100).find(|i| strip.grown(now + 3.0 + f64::from(*i) * 0.02).is_none());
        assert!(gone.is_some_and(|i| i < 45), "{gone:?}");
        assert!(!strip.shown(now + 5.0));

        // «Стоп» раньше, чем её успели прочесть: ответа «видно» не будет.
        let mut strip = Strip::new(strip.warning);
        strip.grown(0.0);
        strip.leave(0.1);
        assert!((0..50).all(|i| !strip.shown(0.1 + f64::from(i) * 0.02)));
    }
}
