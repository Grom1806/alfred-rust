//! Карточка «Вид» плеера: к общей ([`crate::kit::dress`]) он добавляет узор, его место и то, какие
//! части показывать.

use super::Player;
use crate::face::Kind;
use crate::kit::dress::{self, Dress, End, ROW, pick};
use crate::kit::{Id, Rect, Style, Ui};
use crate::look::{Lay, Look, Part};

const FACES: [(Kind, &str); 4] = [
    (Kind::Coil, "Витки"),
    (Kind::Wave, "Волна"),
    (Kind::Dunes, "Дюны"),
    (Kind::Field, "Поле"),
];
const LAYS: [(Lay, &str); 4] = [
    (Lay::Left, "Слева"),
    (Lay::Right, "Справа"),
    (Lay::Top, "Сверху"),
    (Lay::Only, "Один узор"),
];
const PARTS: [(Part, &str); 8] = [
    (Part::Name, "Название"),
    (Part::Time, "Время"),
    (Part::Hops, "15 секунд"),
    (Part::Star, "Звезда"),
    (Part::Speed, "Скорость"),
    (Part::Volume, "Громкость"),
    (Part::Sleep, "Таймер сна"),
    (Part::List, "Список"),
];

impl Player {
    /// Нарисовать карточку поверх окна.
    pub(super) fn look_card(&mut self, ui: &mut Ui<'_>, body: Rect) {
        const TALL: f32 = 566.0;
        let dress = std::mem::take(&mut self.dress);
        let mut end = None;
        dress.card(ui, body, TALL, |card, ui, place| {
            self.choices(ui, place);
            self.sheet(card, ui, place);
            self.parts(ui, place);
            end = dress::ends(ui, *place);
        });
        self.dress = dress;
        match end {
            Some(End::Reset) => self.wear(Look::default()),
            Some(End::Done) => self.dress.shut(),
            None => {}
        }
    }

    fn change(&mut self, news: &Look) {
        let look = self.look.clone().with(news);
        self.wear(look);
    }

    /// Узор, его место и форма точек.
    fn choices(&mut self, ui: &mut Ui<'_>, place: &mut Rect) {
        let face = self.look.face.unwrap_or_default();
        let lay = self.look.lay.unwrap_or_default();
        if let Some(face) = pick(ui, "look face", *place, &FACES, face) {
            self.change(&Look {
                face: Some(face),
                ..Look::default()
            });
        }
        place.y += ROW;
        if let Some(lay) = pick(ui, "look lay", *place, &LAYS, lay) {
            self.change(&Look {
                lay: Some(lay),
                ..Look::default()
            });
        }
        place.y += ROW;
        if let Some(look) = dress::shape(ui, place, &self.look) {
            self.wear(look);
        }
    }

    /// Цвет листа и размеры.
    fn sheet(&mut self, card: &Dress, ui: &mut Ui<'_>, place: &mut Rect) {
        if let Some(look) = card.colors(ui, place, &self.look) {
            self.wear(look);
        }
        let rows = [
            ("Точки", 0.6, 1.3, self.look.grain),
            ("Буквы", 0.9, 1.2, self.look.text),
            ("Узор", 0.7, 1.3, self.look.wide),
        ];
        if let Some((n, to)) = dress::sizes(ui, place, &rows) {
            let mut news = Look::default();
            match n {
                0 => news.grain = Some(to),
                1 => news.text = Some(to),
                _ => news.wide = Some(to),
            }
            self.change(&news);
        }
    }

    /// Что показывать в окне: нажатое слово бледнеет, и часть уходит.
    fn parts(&mut self, ui: &mut Ui<'_>, place: &mut Rect) {
        const LINE: f32 = 32.0;
        let style = Style::new(14.5);
        let (mut x, mut y) = (place.x, place.y);
        for (n, (part, name)) in PARTS.into_iter().enumerate() {
            let [wide, high] = ui.measure(name, style, 200.0);
            if x + wide > place.right() {
                (x, y) = (place.x, y + LINE);
            }
            let word = Rect::new(x, y + (LINE - high) / 2.0, wide + 2.0, high);
            let touch = ui.button(Id("look part", n), word.inset(-6.0, -5.0));
            let off = self.look.hides(part);
            let ink = if off { ui.look.rail } else { ui.look.ink };
            ui.words(name, style, word, ink.mix(ui.look.accent, touch.warm * 0.6));
            if !off {
                ui.dotted(x, x + wide, y + LINE - 5.0, ink);
            }
            if touch.clicked {
                let mut hide = self.look.hide.clone().unwrap_or_default();
                if off {
                    hide.retain(|known| *known != part);
                } else {
                    hide.push(part);
                }
                self.change(&Look {
                    hide: Some(hide),
                    ..Look::default()
                });
            }
            x += wide + 16.0;
        }
        place.y = y + LINE + 10.0;
    }
}
