//! Что хозяин сделал с прошлого кадра, строго по порядку.
//!
//! Кадр рисуется реже, чем приходят нажатия, и в один кадр их может попасть несколько. Набранное до
//! щелчка принадлежит прежнему полю, а после щелчка уже новому, и перепутать их нельзя: в поле бывает
//! личное. Поэтому кадр берёт из очереди столько, сколько поймёт без путаницы, остальное ждёт
//! следующего.

use super::Hands;
use crate::hidden::Hidden;
use crate::kit::Key;
use crate::kit::keys::Stroke;

/// Как нажали.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    /// Один раз.
    Once,
    /// Второй раз подряд: в тексте это «всё слово».
    Twice,
    /// С клавишей Shift: в тексте это «отсюда и досюда».
    Reach,
}

/// Одно действие.
pub(super) enum Act {
    Point(Option<[f32; 2]>),
    Press(Press),
    Release,
    Roll(f32),
    Stroke(Stroke),
}

impl Hands {
    /// Указатель здесь; `None`: ушёл из окна.
    pub fn point(&mut self, at: Option<[f32; 2]>) {
        // Мышь шлёт сотни шагов в секунду, важен последний.
        if let Some(Act::Point(last)) = self.acts.back_mut() {
            *last = at;
        } else {
            self.acts.push_back(Act::Point(at));
        }
    }

    /// Нажали.
    pub fn press(&mut self) {
        self.press_as(Press::Once);
    }

    /// Нажали не просто так.
    pub fn press_as(&mut self, how: Press) {
        self.acts.push_back(Act::Press(how));
    }

    /// Отпустили.
    pub fn release(&mut self) {
        self.acts.push_back(Act::Release);
    }

    /// Крутнули колесо: шаги вниз положительные.
    pub fn roll(&mut self, steps: f32) {
        self.acts.push_back(Act::Roll(steps));
    }

    /// Нажали клавишу.
    pub fn key(&mut self, key: Key) {
        self.acts.push_back(Act::Stroke(Stroke::Key(key)));
    }

    /// Написали букву.
    pub fn write(&mut self, letter: char) {
        self.acts.push_back(Act::Stroke(Stroke::Letter(letter)));
    }

    /// Просят ли на начатом кадре вставить то, что лежит в буфере Windows.
    pub fn wants_clip(&self) -> bool {
        self.focus.is_some() && self.strokes.has(Key::Paste)
    }

    /// Вставить это. Буфер читают, когда до вставки дошёл кадр: скопированное перед ней уже там.
    pub fn paste(&mut self, text: &Hidden) {
        self.strokes.paste(text);
    }

    /// Отдать начатому кадру его долю.
    pub(super) fn deal(&mut self) {
        while let Some(act) = self.acts.pop_front() {
            if self.is_early(&act) {
                self.acts.push_front(act);
                return;
            }
            match act {
                Act::Point(at) => self.at = at,
                Act::Press(how) => {
                    self.mouse.pressed = Some(how);
                    self.ring = false;
                }
                Act::Release => self.mouse.released = true,
                Act::Roll(steps) => self.mouse.wheel += steps,
                Act::Stroke(Stroke::Key(Key::Tab(back))) => self.step_focus(back),
                Act::Stroke(stroke) => self.strokes.add(stroke),
            }
        }
    }

    /// Рано ли этому действию в тот же кадр, что и предыдущим.
    fn is_early(&self, act: &Act) -> bool {
        let clicked = self.mouse.pressed.is_some() || self.mouse.released;
        match act {
            // Вещь под рукой ищут там, где нажали и отпустили, а не там, куда рука ушла потом.
            Act::Point(at) => clicked && *at != self.at,
            Act::Press(_) | Act::Stroke(Stroke::Key(Key::Tab(_))) => {
                clicked || !self.strokes.is_empty()
            }
            Act::Stroke(Stroke::Key(Key::Paste)) => {
                clicked || self.strokes.has(Key::Copy) || self.strokes.has(Key::Cut)
            }
            Act::Stroke(_) => clicked,
            Act::Release => self.mouse.released,
            Act::Roll(_) => false,
        }
    }

    /// Выбрать следующее или, если назад, предыдущее.
    fn step_focus(&mut self, back: bool) {
        self.ring = true;
        if self.order.is_empty() {
            return;
        }
        let count = self.order.len();
        let now = self
            .focus
            .and_then(|id| self.order.iter().position(|o| *o == id));
        let next = match (now, back) {
            (Some(at), false) => (at + 1) % count,
            (Some(at), true) => (at + count - 1) % count,
            (None, false) => 0,
            (None, true) => count - 1,
        };
        self.focus = self.order.get(next).copied();
    }
}

#[cfg(test)]
mod tests {
    use super::super::Id;
    use super::*;

    /// Раздать всё по кадрам: где рука, нажали ли, отпустили ли и что набрано.
    fn frames(hands: &mut Hands) -> Vec<(f32, bool, bool, String)> {
        let mut made = Vec::new();
        loop {
            hands.begin(0.0);
            let x = hands.at.unwrap_or_default()[0];
            let (pressed, released) = (hands.mouse.pressed.is_some(), hands.mouse.released);
            made.push((x, pressed, released, hands.strokes.take_letters()));
            if hands.end().is_none() {
                return made;
            }
        }
    }

    #[test]
    fn what_was_typed_around_a_click_is_not_mixed() {
        let mut hands = Hands::default();
        hands.write('а');
        hands.write('б');
        for x in [1.0, 2.0] {
            hands.point(Some([x, 0.0]));
            hands.press();
            hands.release();
            hands.write('в');
        }
        hands.point(Some([8.0, 0.0]));
        hands.point(Some([9.0, 0.0]));
        let nothing = String::new;
        assert_eq!(
            frames(&mut hands),
            [
                (1.0, false, false, "аб".to_owned()),
                (1.0, true, true, nothing()),
                (2.0, false, false, "в".to_owned()),
                (2.0, true, true, nothing()),
                (9.0, false, false, "в".to_owned()),
            ]
        );
    }

    #[test]
    fn letters_typed_after_tab_go_to_the_next_field() {
        let mut hands = Hands {
            order: vec![Id("поле", 1), Id("поле", 2)],
            ..Hands::default()
        };
        hands.key(Key::Tab(false));
        hands.write('а');
        hands.key(Key::Tab(false));
        hands.begin(0.0);
        assert!(hands.is_chosen(Id("поле", 1)) && hands.strokes.take_letters() == "а");
        assert_eq!(hands.end(), Some(0.0));
    }
}
