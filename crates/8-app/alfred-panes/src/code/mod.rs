//! Окно с кодом из почты: Альфред нашёл код и спрашивает, вставить ли.
//!
//! Окно тихое: клавиатуру не берёт, иначе код напечатался бы не туда. Код живёт в нём, пока оно
//! открыто, и нигде больше: ни файла, ни журнала, ни буфера обмена.

mod view;

use serde::Deserialize;

use crate::body::{Body, Manner};
use crate::hidden::Hidden;
use crate::kit::{Rect, Ui};
use crate::line::{Open, Order, Say};
use crate::look::{Look, Palette};
use crate::store::Store;

/// Больше строк в окно не ставим: столько Альфред и присылает.
const MOST: usize = 3;
/// Сколько код уходит на страницу, прежде чем окно закроется.
const LEAVE: f64 = 0.62;

/// Что пришло и сколько ждём ответа.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Card {
    /// Куда код встанет: «github.com», «Steam».
    #[serde(default)]
    pub place: String,
    /// Сколько секунд Альфред ждёт ответа. Это не срок самого кода: его знает только отправитель.
    #[serde(default = "minute")]
    pub left: f32,
    /// Коды: обычно один, несколько, когда непонятно, чей нужен.
    pub rows: Vec<Row>,
}

/// Один код.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    /// Кто прислал. Это пишет сам отправитель, поэтому только показываем.
    pub from: String,
    /// Сколько секунд назад пришло письмо, если видно.
    #[serde(default)]
    pub ago: Option<f32>,
    /// Отправитель похож на открытое место.
    #[serde(default)]
    pub ours: bool,
    /// Сам код.
    pub code: Hidden,
}

const fn minute() -> f32 {
    60.0
}

/// Окно с кодом.
pub struct Code {
    card: Card,
    paint: Palette,
    says: Vec<Say>,
    /// Когда окно открыто; известно с первого кадра.
    since: Option<f64>,
    /// Какую строку нажали и когда. Второй раз нажать нельзя.
    put: Option<(usize, f64)>,
    done: bool,
}

impl Code {
    /// Показать эти коды.
    pub fn new(mut card: Card) -> Self {
        card.rows.truncate(MOST);
        for row in &mut card.rows {
            row.from = plain(&row.from);
        }
        Self {
            done: card.rows.is_empty(),
            card,
            paint: Look::default().palette(),
            says: Vec::new(),
            since: None,
            put: None,
        }
    }

    /// Сколько секунд Альфред ещё ждёт.
    fn left(&self, now: f64) -> f64 {
        let since = self.since.unwrap_or(now);
        (f64::from(self.card.left) - (now - since)).max(0.0)
    }
}

/// Имя отправителя как простой текст: без переносов и знаков, которые меняют порядок букв. Иначе
/// чужое письмо выдало бы себя за другого.
fn plain(from: &str) -> String {
    let turns = |c: char| {
        matches!(c, '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}')
            || matches!(c, '\u{2060}'..='\u{206f}' | '\u{feff}')
    };
    let kept = from
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .filter(|c| !turns(*c));
    let kept: String = kept.collect();
    kept.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl Body for Code {
    fn manner(&self) -> Manner {
        let size = [view::WIDE, view::high(self.card.rows.len())];
        Manner {
            size,
            least: size,
            quiet: true,
            private: true,
        }
    }

    fn name(&self) -> &'static str {
        if self.card.rows.len() > 1 {
            "Коды из почты"
        } else {
            "Код из почты"
        }
    }

    fn paint(&self) -> Palette {
        self.paint.clone()
    }

    fn sign(&self, ui: &mut Ui<'_>, at: [f32; 2]) {
        view::sign(ui, at);
    }

    fn draw(&mut self, ui: &mut Ui<'_>, body: Rect) {
        if let Some(row) = self.show(ui, body)
            && self.put.is_none()
        {
            self.put = Some((row, ui.now()));
            self.says.push(Say::Put(row));
        }
    }

    fn take(&mut self, order: Order) {
        if let Order::Open(Open::Code(card)) = order {
            let paint = self.paint.clone();
            *self = Self {
                paint,
                ..Self::new(card)
            };
        }
    }

    fn says(&mut self) -> Vec<Say> {
        std::mem::take(&mut self.says)
    }

    fn wear(&mut self, look: Look) {
        self.paint = look.palette();
    }

    fn turn(&mut self, now: f64, _store: &Store) -> bool {
        self.since.get_or_insert(now);
        self.done |= match self.put {
            Some((_, at)) => now - at >= LEAVE,
            None => self.left(now) <= 0.0,
        };
        false
    }

    fn next_turn(&self, now: f64) -> Option<f64> {
        Some(match self.put {
            Some((_, at)) => at + LEAVE,
            None => now + self.left(now),
        })
    }

    fn is_done(&self) -> bool {
        self.done
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(left: f32, froms: &[&str]) -> Card {
        let rows = froms.iter().map(|from| Row {
            from: (*from).to_owned(),
            ago: None,
            ours: false,
            code: Hidden::new("482913".to_owned()),
        });
        Card {
            place: "github.com".to_owned(),
            left,
            rows: rows.collect(),
        }
    }

    #[test]
    fn the_window_leaves_by_itself_when_nobody_answers() {
        let store = Store::new(&std::env::temp_dir().join("alfred-code-test"));
        let mut code = Code::new(card(60.0, &["GitHub"]));
        code.turn(100.0, &store);
        assert_eq!(code.next_turn(100.0), Some(160.0));
        code.turn(159.0, &store);
        assert!(!code.is_done());
        code.turn(160.0, &store);
        assert!(code.is_done());
    }

    #[test]
    fn a_sender_cannot_turn_its_name_around() {
        let mut code = Code::new(card(60.0, &["moc.buhtig\u{202e}\n  Git\u{200b}Hub "]));
        let from = code.card.rows.remove(0).from;
        assert_eq!(from, "moc.buhtig GitHub");
    }
}
