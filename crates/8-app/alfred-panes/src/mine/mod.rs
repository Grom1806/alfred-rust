//! «Мои данные»: имя, адрес, телефон, почта и дата рождения хозяина.
//!
//! Вписывает их он сам, руками: из речи и от Claude сюда ничего не идёт. Хранит их Альфред в
//! хранилище Windows, окно только показывает и отдаёт вписанное обратно.

mod check;
mod field;
mod figure;
mod view;

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::body::{Body, Manner};
use crate::hidden::Hidden;
use crate::kit::{Rect, Ui};
use crate::line::{Open, Order, Say};
use crate::look::{Look, Palette};
use crate::store::Store;

use field::Field;
use view::View;

/// Одно данное. Имена те же, под которыми его хранит Альфред.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Part {
    /// Имя.
    FirstName,
    /// Фамилия.
    LastName,
    /// Улица.
    Street,
    /// Номер дома и квартиры.
    House,
    /// Индекс.
    PostCode,
    /// Город.
    City,
    /// Страна.
    Country,
    /// Телефон.
    Phone,
    /// Электронная почта.
    Email,
    /// Дата рождения.
    BirthDate,
}

/// Что Альфред уже помнит.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Known {
    /// Данные со значениями.
    pub known: HashMap<Part, Hidden>,
    /// Записи, которые есть, но не прочитались: их можно вписать заново или стереть.
    pub unread: Vec<Part>,
}

/// Что вышло из просьбы запомнить или забыть.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum Answer {
    /// Записано.
    Kept {
        /// Что.
        kept: Part,
    },
    /// Стёрто.
    Gone {
        /// Что.
        gone: Part,
    },
    /// Не вышло.
    Refused {
        /// Что.
        refused: Part,
        /// Почему, словами для хозяина.
        why: String,
    },
}

/// Сколько данных.
const FIELDS: usize = 10;

/// Порядок полей: так их обходит Tab, и этим же номером помечена часть силуэта.
const ORDER: [Part; FIELDS] = [
    Part::FirstName,
    Part::LastName,
    Part::Street,
    Part::House,
    Part::PostCode,
    Part::City,
    Part::Country,
    Part::Phone,
    Part::Email,
    Part::BirthDate,
];

impl Part {
    /// Подпись над полем.
    const fn label(self) -> &'static str {
        match self {
            Self::FirstName => "Имя",
            Self::LastName => "Фамилия",
            Self::Street => "Улица",
            Self::House => "Дом",
            Self::PostCode => "Индекс",
            Self::City => "Город",
            Self::Country => "Страна",
            Self::Phone => "Телефон",
            Self::Email => "Почта",
            Self::BirthDate => "Дата рождения",
        }
    }

    /// Пример там, где непонятно, как писать; виден, пока в пустом поле стоит курсор.
    const fn hint(self) -> &'static str {
        match self {
            Self::Phone => "+49 30 1234567",
            Self::Email => "имя@почта.com",
            Self::BirthDate => "1 февраля 1999",
            _ => "",
        }
    }

    /// Сколько букв здесь обычно пишут.
    const fn usual(self) -> f32 {
        match self {
            Self::House => 3.0,
            Self::PostCode => 5.0,
            Self::Street | Self::Phone => 12.0,
            Self::Email => 18.0,
            Self::BirthDate => 10.0,
            _ => 7.0,
        }
    }
}

/// Окно «Мои данные».
pub struct Mine {
    fields: [Field; FIELDS],
    view: View,
    paint: Palette,
    says: Vec<Say>,
}

impl Mine {
    /// Показать то, что Альфред помнит.
    pub fn new(known: Known) -> Self {
        let mut made = Self {
            fields: ORDER.map(Field::new),
            view: View::default(),
            paint: Look::default().palette(),
            says: Vec::new(),
        };
        made.learn(known);
        made
    }

    fn learn(&mut self, mut news: Known) {
        for (part, field) in ORDER.iter().zip(&mut self.fields) {
            field.learn(news.known.remove(part), news.unread.contains(part));
        }
    }
}

impl Body for Mine {
    fn manner(&self) -> Manner {
        Manner {
            size: [900.0, 700.0],
            least: [380.0, 420.0],
            quiet: false,
            private: true,
        }
    }

    fn name(&self) -> &'static str {
        "Мои данные"
    }

    fn paint(&self) -> Palette {
        self.paint.clone()
    }

    fn sign(&self, ui: &mut Ui<'_>, at: [f32; 2]) {
        let lit = self.fields.iter().filter(|field| field.is_lit()).count();
        figure::sign(ui, at, lit as f32 / FIELDS as f32);
    }

    fn draw(&mut self, ui: &mut Ui<'_>, body: Rect) {
        self.show(ui, body);
    }

    fn take(&mut self, order: Order) {
        match order {
            Order::Open(Open::Mine(known)) => self.learn(known),
            Order::Mine(answer) => {
                let (Answer::Kept { kept: part }
                | Answer::Gone { gone: part }
                | Answer::Refused { refused: part, .. }) = answer;
                let at = ORDER.iter().position(|known| *known == part);
                if let Some(field) = at.and_then(|at| self.fields.get_mut(at)) {
                    field.answer(answer);
                }
            }
            _ => {}
        }
    }

    fn says(&mut self) -> Vec<Say> {
        std::mem::take(&mut self.says)
    }

    fn wear(&mut self, look: Look) {
        self.paint = look.palette();
    }

    fn turn(&mut self, now: f64, _store: &Store) -> bool {
        let mut fresh = false;
        for field in &mut self.fields {
            fresh |= field.wait(now);
        }
        fresh
    }

    fn next_turn(&self, _now: f64) -> Option<f64> {
        let ends = self.fields.iter().filter_map(Field::until);
        ends.min_by(f64::total_cmp)
    }

    fn leave(&mut self, now: f64, _store: &Store) {
        for field in &mut self.fields {
            self.says.extend(field.leave(now));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::HEAD;
    use crate::kit::{Hands, Key, Letters, Scene, Style};

    /// Все буквы шириной в полвысоты.
    struct Even;

    impl Letters for Even {
        fn measure(&mut self, text: &str, style: &Style, wide: f32) -> [f32; 2] {
            let long = text.chars().count() as f32 * style.size * 0.5;
            let rows = if style.lines == 1 {
                1.0
            } else {
                (long / wide).ceil()
            };
            [long, rows * style.size * style.lead]
        }
    }

    struct Desk {
        mine: Mine,
        hands: Hands,
        scene: Scene,
        size: [f32; 2],
        now: f64,
    }

    impl Desk {
        fn open(size: [f32; 2]) -> Self {
            let mut desk = Self {
                mine: Mine::new(Known::default()),
                hands: Hands::default(),
                scene: Scene::default(),
                size,
                now: 0.0,
            };
            desk.settle();
            desk
        }

        /// Рисовать, пока окно просит.
        fn settle(&mut self) {
            let (paint, mut letters) = (self.mine.paint(), Even);
            for _ in 0..200 {
                self.now += 0.016;
                self.hands.begin(self.now);
                let mut ui = Ui::new(&mut self.scene, &mut self.hands, &paint, &mut letters);
                let [wide, high] = self.size;
                self.mine
                    .draw(&mut ui, Rect::new(0.0, HEAD, wide, high - HEAD));
                if self.hands.end() != Some(0.0) {
                    return;
                }
            }
            panic!("окно не успокоилось за три секунды");
        }

        fn write(&mut self, text: &str, key: Key) {
            for letter in text.chars() {
                self.hands.write(letter);
            }
            self.hands.key(key);
            self.settle();
        }
    }

    #[test]
    fn fields_are_filled_one_by_one_without_a_mouse() {
        for size in [[900.0, 700.0], [380.0, 420.0]] {
            let mut desk = Desk::open(size);
            desk.write("", Key::Tab(false));
            desk.write("Анна", Key::Enter);
            desk.write("Каримова", Key::Tab(false));
            desk.write("Садовая", Key::Tab(true));
            let said: Vec<String> = desk.mine.says().iter().map(said).collect();
            assert_eq!(
                said,
                [
                    r#"{"keep":{"part":"first-name","text":"Анна"}}"#,
                    r#"{"keep":{"part":"last-name","text":"Каримова"}}"#,
                    r#"{"keep":{"part":"street","text":"Садовая"}}"#,
                ]
            );
        }
    }

    #[test]
    fn a_part_of_the_figure_leads_to_its_field() {
        let mut desk = Desk::open([900.0, 700.0]);
        desk.write("", Key::Tab(false));
        desk.hands.write('Я');
        // Рука у нижнего края силуэта: там страна. Всё это в одном кадре, и буквы не путаются.
        desk.hands.point(Some([210.0, 694.0]));
        desk.hands.press();
        desk.hands.release();
        desk.write("Герм", Key::Escape);
        let said_now =
            |desk: &mut Desk| -> Vec<String> { desk.mine.says().iter().map(said).collect() };
        assert_eq!(
            said_now(&mut desk),
            [r#"{"keep":{"part":"first-name","text":"Я"}}"#]
        );
        desk.write("Германия", Key::Enter);
        assert_eq!(
            said_now(&mut desk),
            [r#"{"keep":{"part":"country","text":"Германия"}}"#]
        );
    }

    fn said(say: &Say) -> String {
        serde_json::to_string(say).unwrap()
    }
}
