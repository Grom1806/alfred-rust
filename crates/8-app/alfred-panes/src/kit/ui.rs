//! Рука хозяина и память кадра: где палец, что нажато, что ещё движется.

mod acts;
mod writing;

use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

use super::digits::Digits;
use super::edit::Field;
use super::icons::Flow;
use super::keys::Strokes;
use super::{Dot, Ink, Key, Letters, Mark, Rect, Scene, Style};
use crate::hidden::Hidden;
use crate::look::Palette;

use acts::Act;

pub use acts::Press;

/// Имя того, что можно нажать или что движется: слово и номер в ряду.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Id(pub &'static str, pub usize);

/// Как выглядит указатель.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cursor {
    /// Обычный.
    #[default]
    Arrow,
    /// Можно нажать.
    Hand,
    /// Можно вести.
    Cross,
    /// Можно писать.
    Text,
}

/// Держит ли рука вещь.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Grip {
    /// Нет.
    #[default]
    Free,
    /// Взяла на этом кадре.
    Taken,
    /// Держит.
    Held,
    /// Отпустила на этом кадре, где бы ни был указатель.
    Dropped,
}

/// Что рука делает с одной вещью.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Touch {
    /// Указатель над ней.
    pub hot: bool,
    /// Держит ли её рука.
    pub grip: Grip,
    /// Нажали: взяли и отпустили на ней же, или клавишей.
    pub clicked: bool,
    /// Где указатель.
    pub at: [f32; 2],
    /// Тепло от 0 до 1: плавно растёт, пока указатель над ней.
    pub warm: f32,
}

impl Touch {
    /// Вещь в руке.
    pub fn is_held(self) -> bool {
        self.grip != Grip::Free
    }

    /// Её ведут: взяли раньше и ещё не отпустили.
    pub fn is_led(self) -> bool {
        matches!(self.grip, Grip::Taken | Grip::Held)
    }
}

/// Прокрутка: где список и куда едет.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Scroll {
    pub(super) at: f32,
    to: f32,
    grip: f32,
}

/// Что мышь сделала на этом кадре. Быстрое нажатие приходит целиком: и взяли, и отпустили.
#[derive(Clone, Copy, Debug, Default)]
struct Mouse {
    pressed: Option<Press>,
    released: bool,
    wheel: f32,
}

/// Что выяснилось, пока окно описывало кадр.
#[derive(Clone, Copy, Debug, Default)]
struct Frame {
    /// Указатель уже достался кому-то сверху.
    taken: bool,
    /// Нужен следующий кадр.
    awake: bool,
    wake_at: Option<f64>,
    cursor: Cursor,
    /// Столько кнопок самого окна названо раньше страницы.
    own: usize,
}

/// Рука и всё, что помнится между кадрами.
#[derive(Default)]
pub struct Hands {
    /// Ещё не розданное кадрам.
    acts: VecDeque<Act>,
    at: Option<[f32; 2]>,
    mouse: Mouse,
    strokes: Strokes,
    held: Option<Id>,
    focus: Option<Id>,
    /// Клавиатура ушла к другому окну.
    away: bool,
    /// Рамка вокруг выбранного видна, только пока ходят клавишами.
    ring: bool,
    /// Всё, что можно выбрать, в том порядке, в каком окно это назвало.
    order: Vec<Id>,
    springs: HashMap<Id, f32>,
    pub(super) digits: HashMap<Id, Digits>,
    pub(super) flows: HashMap<Id, Flow>,
    /// Поле, в котором пишут. Прочие ничего не помнят: стёртое в них не вернуть, зато и личное не
    /// остаётся.
    pub(super) field: Option<Field>,
    /// Что поле просит положить в буфер Windows.
    pub(super) copied: Option<Hidden>,
    pub(super) scrolls: HashMap<Id, Scroll>,
    hover: Option<(Id, f64)>,
    now: f64,
    dt: f32,
    frame: Frame,
    /// Система просит обойтись без движений.
    pub calm: bool,
    /// Размер окна: подсказка не уходит за его край.
    pub room: [f32; 2],
}

impl Hands {
    /// Держат ли сейчас что-нибудь.
    pub fn is_holding(&self) -> bool {
        self.held.is_some()
    }

    /// Начать кадр в эту секунду.
    pub fn begin(&mut self, now: f64) {
        self.dt = ((now - self.now) as f32).clamp(0.0, 0.05);
        self.now = now;
        self.frame = Frame::default();
        self.deal();
        self.order.clear();
    }

    /// Закончить кадр. `Some(0.0)`: нужен сразу следующий, `Some(n)`: через столько секунд, `None`:
    /// ничего не движется.
    pub fn end(&mut self) -> Option<f64> {
        if self.mouse.pressed.is_some() && self.held.is_none() {
            // Нажали мимо всего: из поля вышли.
            self.focus = None;
        }
        if self.mouse.released {
            self.held = None;
        }
        let own = self.frame.own.min(self.order.len());
        self.order.rotate_left(own);
        // То, до чего никто не дотронулся, пропадает: на следующем кадре это уже не новость.
        self.mouse = Mouse::default();
        self.strokes.clear();
        if self.frame.awake || !self.acts.is_empty() {
            return Some(0.0);
        }
        self.frame.wake_at.map(|at| (at - self.now).max(0.0))
    }

    /// Выбрана ли эта вещь.
    pub(super) fn is_chosen(&self, id: Id) -> bool {
        self.focus == Some(id)
    }

    /// Выбрана ли она клавишами, а не мышью.
    pub(super) fn is_walked(&self, id: Id) -> bool {
        self.ring && self.is_chosen(id)
    }

    /// Каким быть указателю.
    pub fn cursor(&self) -> Cursor {
        self.frame.cursor
    }
}

/// Кадр, который окно сейчас описывает.
pub struct Ui<'a> {
    /// Что рисовать.
    pub scene: &'a mut Scene,
    /// Рука и память.
    pub hands: &'a mut Hands,
    /// Краски окна.
    pub look: &'a Palette,
    letters: &'a mut dyn Letters,
    clip: Option<Rect>,
    /// Рисуем на карточке поверх окна.
    above: bool,
}

impl<'a> Ui<'a> {
    /// Кадр с чистым листом.
    pub fn new(
        scene: &'a mut Scene,
        hands: &'a mut Hands,
        look: &'a Palette,
        letters: &'a mut dyn Letters,
    ) -> Self {
        scene.clear(look.paper, look.shape);
        Self {
            scene,
            hands,
            look,
            letters,
            clip: None,
            above: false,
        }
    }

    /// Секунда часов окна.
    pub fn now(&self) -> f64 {
        self.hands.now
    }

    /// Можно ли двигаться: система не просит покоя.
    pub fn may_move(&self) -> bool {
        !self.hands.calm
    }

    /// Нужен и следующий кадр.
    pub fn stay_awake(&mut self) {
        self.hands.frame.awake = true;
    }

    /// Проснуться через столько секунд.
    pub fn wake_in(&mut self, secs: f64) {
        let at = self.hands.now + secs.max(0.0);
        let sooner = self.hands.frame.wake_at.map_or(at, |was| was.min(at));
        self.hands.frame.wake_at = Some(sooner);
    }

    /// Рисовать и нажимать только внутри этого места, пока идёт `part`.
    pub fn within<T>(&mut self, place: Rect, part: impl FnOnce(&mut Self) -> T) -> T {
        let was = self.clip;
        self.clip = Some(was.map_or(place, |old| old.meet(place)));
        let made = part(self);
        self.clip = was;
        made
    }

    /// Рисовать на карточке поверх окна. Звать её надо раньше того, что под ней: рука сначала
    /// достаётся верхнему.
    pub fn above<T>(&mut self, part: impl FnOnce(&mut Self) -> T) -> T {
        let was = std::mem::replace(&mut self.above, true);
        let made = part(self);
        self.above = was;
        made
    }

    fn mark(&mut self, mark: Mark) {
        if self.above {
            self.scene.card.push(mark);
        } else {
            self.scene.under.push(mark);
        }
    }

    /// Видно ли это место хоть краем.
    pub fn sees(&self, place: Rect) -> bool {
        self.clip.is_none_or(|clip| {
            let both = clip.meet(place);
            both.w > 0.0 && both.h > 0.0
        })
    }

    /// Точка. За краем её просто нет: у края список рассыпается сам.
    pub fn dot(&mut self, at: [f32; 2], r: f32, ink: Ink) {
        if r < 0.12 || self.clip.is_some_and(|clip| !clip.has(at)) {
            return;
        }
        let r = r * self.look.grain_of(r);
        let dots = if self.above {
            &mut self.scene.card_dots
        } else {
            &mut self.scene.dots
        };
        dots.push(Dot { at, r, ink });
    }

    /// Залить.
    pub fn fill(&mut self, place: Rect, round: f32, ink: Ink) {
        if ink.0[3] > 0 && self.sees(place) {
            self.mark(Mark::Fill {
                place,
                round,
                ink,
                clip: self.clip,
            });
        }
    }

    /// Черта.
    pub fn line(&mut self, a: [f32; 2], b: [f32; 2], thick: f32, ink: Ink) {
        self.mark(Mark::Line {
            ends: [a, b],
            thick,
            ink,
            clip: self.clip,
        });
    }

    /// Размер надписи, если уложить её в эту ширину.
    pub fn measure(&mut self, text: &str, style: Style, wide: f32) -> [f32; 2] {
        let style = self.sized(style);
        self.letters.measure(text, &style, wide)
    }

    /// Буквы крупнее или мельче, если так просил хозяин.
    fn sized(&self, style: Style) -> Style {
        Style {
            size: style.size * self.look.text,
            ..style
        }
    }

    /// Надпись; отвечает, сколько места заняла.
    pub fn words(&mut self, text: &str, style: Style, place: Rect, ink: Ink) -> [f32; 2] {
        if text.is_empty() {
            return [0.0; 2];
        }
        let style = self.sized(style);
        let size = self.letters.measure(text, &style, place.w);
        if self.sees(place) {
            self.mark(Mark::Words {
                text: Rc::from(text),
                style,
                place,
                ink,
                clip: self.clip,
            });
        }
        size
    }

    /// Надпись одной строкой посередине высоты этого места.
    pub fn line_in(&mut self, text: &str, style: Style, place: Rect, ink: Ink) -> f32 {
        let [wide, high] = self.measure(text, style, place.w);
        let place = Rect::new(place.x, place.y + (place.h - high) / 2.0, place.w, high);
        self.words(text, style, place, ink);
        wide
    }

    /// Что рука делает с этим местом. Кто спросил первым, тот и сверху.
    pub fn touch(&mut self, id: Id, place: Rect) -> Touch {
        let seen = self.clip.map_or(place, |clip| clip.meet(place));
        let hands = &mut *self.hands;
        let inside = hands.at.is_some_and(|at| seen.has(at));
        let free = hands.held.is_none_or(|held| held == id);
        let mut touch = Touch {
            hot: inside && free && !hands.frame.taken,
            at: hands.at.unwrap_or_default(),
            ..Touch::default()
        };
        if touch.hot {
            hands.frame.taken = true;
            if hands.mouse.pressed.is_some() && hands.held.is_none() {
                hands.held = Some(id);
                hands.focus = Some(id);
                touch.grip = Grip::Taken;
            }
        }
        if hands.held == Some(id) {
            if hands.mouse.released {
                touch.grip = Grip::Dropped;
                touch.clicked = inside;
            } else if touch.grip == Grip::Free {
                touch.grip = Grip::Held;
            }
        }
        let on = touch.hot || touch.is_held();
        touch.warm = self.spring(id, f32::from(on), 16.0);
        touch
    }

    /// То же для кнопки: её можно выбрать клавишей Tab и нажать пробелом или вводом.
    pub fn button(&mut self, id: Id, place: Rect) -> Touch {
        let mut touch = self.touch(id, place);
        self.hands.order.push(id);
        if touch.hot {
            self.hands.frame.cursor = Cursor::Hand;
        }
        if self.hands.is_walked(id) {
            touch.clicked |= self.take_key(Key::Enter) || self.take_key(Key::Space);
            self.ring(place);
        }
        touch
    }

    /// Выбрать эту вещь, как если бы её нажали; `None`: не выбирать ничего.
    pub fn choose(&mut self, id: Option<Id>) {
        self.hands.focus = id;
    }

    /// Рамка из точек вокруг выбранного клавишами.
    fn ring(&mut self, place: Rect) {
        const STEP: f32 = 5.0;
        let place = place.shrink(1.0);
        let ink = self.look.accent;
        let (across, down) = (
            (place.w / STEP).round().max(1.0),
            (place.h / STEP).round().max(1.0),
        );
        for i in 0..=across as usize {
            let x = place.x + place.w * i as f32 / across;
            self.dot([x, place.y], 1.1, ink);
            self.dot([x, place.bottom()], 1.1, ink);
        }
        for i in 1..down as usize {
            let y = place.y + place.h * i as f32 / down;
            self.dot([place.x, y], 1.1, ink);
            self.dot([place.right(), y], 1.1, ink);
        }
    }

    /// Где указатель, если он над окном.
    pub fn pointer(&self) -> Option<[f32; 2]> {
        self.hands.at
    }

    /// Каким быть указателю над этим.
    pub fn cursor(&mut self, cursor: Cursor) {
        self.hands.frame.cursor = cursor;
    }

    /// Нажали ли клавишу; второй раз её никто не получит.
    pub fn take_key(&mut self, key: Key) -> bool {
        self.hands.strokes.take_key(key)
    }

    /// Написанное с прошлого кадра.
    pub fn take_typed(&mut self) -> String {
        self.hands.strokes.take_letters()
    }

    /// Число, которое само плавно идёт к цели.
    pub fn spring(&mut self, id: Id, to: f32, speed: f32) -> f32 {
        const NEAR: f32 = 0.004;
        let calm = self.hands.calm;
        let k = 1.0 - (-self.hands.dt * speed).exp();
        let at = self.hands.springs.entry(id).or_insert(to);
        *at += (to - *at) * if calm { 1.0 } else { k };
        if (to - *at).abs() < NEAR {
            *at = to;
        } else {
            self.hands.frame.awake = true;
        }
        *at
    }

    /// Насколько тепла эта вещь: указатель над ней или только что был.
    pub fn warmth(&self, id: Id) -> f32 {
        self.hands.springs.get(&id).copied().unwrap_or(0.0)
    }

    /// Поставить такое число сразу, без движения.
    pub fn set_spring(&mut self, id: Id, at: f32) {
        self.hands.springs.insert(id, at);
    }

    /// Прокрутка места `area`, в котором лежит `tall`: насколько всё сдвинуто вверх. Справа полоска,
    /// её можно вести.
    pub fn scroll(&mut self, id: Id, area: Rect, tall: f32) -> f32 {
        const STEP: f32 = 84.0;
        let far = (tall - area.h).max(0.0);
        let mut scroll = self.hands.scrolls.get(&id).copied().unwrap_or_default();
        if far > 0.0 {
            let high = (area.h * area.h / tall).max(28.0);
            let run = area.h - high;
            let bar = Rect::new(
                area.right() - 10.0,
                area.y + run * (scroll.at / far).min(1.0),
                10.0,
                high,
            );
            // Полоска не поле и не кнопка: пока её ведут, пишут там же, где писали.
            let focus = self.hands.focus;
            let touch = self.touch(Id(id.0, usize::MAX - id.1), bar);
            self.hands.focus = focus;
            if touch.grip == Grip::Taken {
                scroll.grip = touch.at[1] - bar.y;
            }
            if touch.is_held() {
                scroll.to = (touch.at[1] - scroll.grip - area.y) / run.max(1.0) * far;
                scroll.at = scroll.to.clamp(0.0, far);
            }
            let ink = self.look.line.mix(self.look.soft, touch.warm);
            let x = area.right() - 3.0;
            self.line(
                [x, bar.y + 3.0],
                [x, bar.bottom() - 3.0],
                3.0 + touch.warm,
                ink,
            );
        }
        if self.hands.mouse.wheel != 0.0 && self.hands.at.is_some_and(|at| area.has(at)) {
            scroll.to += self.hands.mouse.wheel * STEP;
            self.hands.mouse.wheel = 0.0;
        }
        self.glide(id, scroll, far)
    }

    /// Довезти прокрутку до цели.
    fn glide(&mut self, id: Id, mut scroll: Scroll, far: f32) -> f32 {
        scroll.to = scroll.to.clamp(0.0, far);
        let k = 1.0 - (-self.hands.dt * 18.0).exp();
        scroll.at += (scroll.to - scroll.at) * if self.hands.calm { 1.0 } else { k };
        if (scroll.to - scroll.at).abs() < 0.3 {
            scroll.at = scroll.to;
        } else {
            self.hands.frame.awake = true;
        }
        self.hands.scrolls.insert(id, scroll);
        scroll.at
    }

    /// Прокрутить туда, где это место списка видно.
    pub fn scroll_to(&mut self, id: Id, to: f32) {
        self.hands.scrolls.entry(id).or_default().to = to;
        self.stay_awake();
    }

    /// Подсказка, если указатель постоял над вещью.
    pub fn tip(&mut self, id: Id, touch: Touch, near: Rect, text: &str) {
        const AFTER: f64 = 0.55;
        let since = match self.hands.hover {
            Some((of, since)) if of == id => since,
            _ if touch.hot => self.hands.now,
            _ => return,
        };
        if !touch.hot || touch.is_held() {
            self.hands.hover = None;
            return;
        }
        self.hands.hover = Some((id, since));
        let left = AFTER - (self.hands.now - since);
        if left > 0.0 {
            self.wake_in(left);
        } else {
            self.label([near.center()[0], near.y - 6.0], text);
        }
    }

    /// Плашка с надписью; низ её середины в точке `at`.
    pub fn label(&mut self, at: [f32; 2], text: &str) {
        let style = Style::new(13.5).strong();
        let [wide, high] = self.measure(text, style, 320.0);
        let place = Rect::new(
            at[0] - wide / 2.0 - 9.0,
            at[1] - high - 8.0,
            wide + 18.0,
            high + 8.0,
        );
        self.plate(place, text, style);
    }

    /// Плашка в этом месте, но не дальше края окна.
    fn plate(&mut self, place: Rect, text: &str, style: Style) {
        let [wide, high] = self.hands.room;
        let place = Rect::new(
            place.x.min(wide - place.w - 4.0).max(4.0),
            place.y.min(high - place.h - 4.0).max(4.0),
            place.w,
            place.h,
        );
        let style = self.sized(style);
        self.scene.over.push(Mark::Fill {
            place,
            round: 8.0,
            ink: self.look.ink,
            clip: None,
        });
        self.scene.over.push(Mark::Words {
            text: Rc::from(text),
            style,
            place: Rect::new(place.x + 9.0, place.y + 4.0, place.w, place.h),
            ink: self.look.paper,
            clip: None,
        });
    }
}
