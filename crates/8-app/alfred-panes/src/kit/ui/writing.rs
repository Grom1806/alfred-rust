//! Всё, что нужно полям ввода: что досталось кадру, где стоит каждая буква и кто сейчас выбран.

use std::rc::Rc;

use super::{Cursor, Hands, Id, Press, Touch, Ui};
use crate::hidden::Hidden;
use crate::kit::keys::Strokes;
use crate::kit::{Letter, Rect, Style};

impl Hands {
    /// Что положить в буфер Windows.
    pub fn take_copied(&mut self) -> Option<Hidden> {
        self.copied.take()
    }

    /// Клавиатура пришла к окну или ушла к другому.
    pub fn listen(&mut self, on: bool) {
        self.away = !on;
    }

    /// Клавиатура у этого окна.
    pub(in crate::kit) fn listens(&self) -> bool {
        !self.away
    }

    /// Как нажали на этом кадре.
    pub(in crate::kit) fn pressed(&self) -> Option<Press> {
        self.mouse.pressed
    }

    /// Нажатия, доставшиеся этому кадру.
    pub(in crate::kit) fn strokes(&mut self) -> &mut Strokes {
        &mut self.strokes
    }
}

impl Ui<'_> {
    /// Где стоит каждый знак надписи, если уложить её в эту ширину.
    pub(in crate::kit) fn spell(&mut self, text: &str, style: Style, wide: f32) -> Rc<[Letter]> {
        let style = self.sized(style);
        self.letters.spell(text, &style, wide)
    }

    /// Из каких точек с таким шагом сложена надпись: так слово рассыпается, когда его больше нет.
    pub fn grains(&mut self, text: &str, style: Style, step: f32) -> Vec<[f32; 2]> {
        let style = self.sized(style);
        self.letters.grains(text, &style, step)
    }

    /// То же для поля: Tab до него доходит, а ввод и пробел оно берёт само.
    pub(in crate::kit) fn writable(&mut self, id: Id, place: Rect) -> Touch {
        let touch = self.touch(id, place);
        self.hands.order.push(id);
        if touch.hot {
            self.hands.frame.cursor = Cursor::Text;
        }
        touch
    }

    /// Указатель над этим местом, кому бы он ни достался, и рука ничего не держит.
    pub fn is_over(&self, place: Rect) -> bool {
        let seen = self.clip.map_or(place, |clip| clip.meet(place));
        self.hands.held.is_none() && self.hands.at.is_some_and(|at| seen.has(at))
    }

    /// Всё, что окно назвало до сих пор, это его собственные кнопки. Клавиша Tab сначала обходит
    /// страницу и только потом их.
    pub fn page_first(&mut self) {
        self.hands.frame.own = self.hands.order.len();
    }
}
