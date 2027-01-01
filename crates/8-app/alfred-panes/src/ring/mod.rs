//! Окно звонка: что звенит и кнопка «Стоп».
//!
//! Звук играет сам Альфред, а окно показывает его и гасит рукой. Оно тихое, как окно с кодом: приходит
//! само, и клавиша, которую хозяин нажимает в своей работе, звонок не погасит. Слова в нём хозяин
//! писал себе, поэтому окно личное: на снимок для ИИ они не попадают.

mod view;

use serde::Deserialize;

use crate::body::{Body, Manner};
use crate::hidden::Hidden;
use crate::kit::{Rect, Ui};
use crate::line::{Open, Order, Say};
use crate::look::{Look, Palette};
use crate::store::Store;

/// Столько прежних звонков без ответа помещается под последним.
const BEFORE: usize = 2;
/// Длиннее слова в окно не помещаются: их уже сказал голос.
const LONGEST: usize = 120;

/// Что звенит.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum What {
    /// Будильник.
    Alarm,
    /// Таймер.
    Timer,
}

/// Звонок.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Card {
    /// Что звенит.
    pub what: What,
    /// Который был час, когда зазвенело: «8:00».
    #[serde(default)]
    pub at: String,
    /// О чём хозяин просил напомнить. Пусто: просто разбудить или отсчитать время.
    #[serde(default)]
    pub text: Hidden,
    /// Отзвенело, и никто не отозвался.
    #[serde(default)]
    pub missed: bool,
    /// Вышло время в своём окне. Оно на экране, и карточка о том же нужна, только если его уже
    /// закрыли.
    #[serde(default)]
    pub here: bool,
}

impl Card {
    fn is(&self, other: &Self) -> bool {
        (self.what, &self.at, &self.text) == (other.what, &other.at, &other.text)
    }
}

/// Окно звонка.
pub struct Ring {
    card: Card,
    /// Прежние звонки, на которые никто не отозвался, последний первым.
    before: Vec<Card>,
    paint: Palette,
    says: Vec<Say>,
    /// Когда зазвенело; известно с первого кадра.
    since: Option<f64>,
    done: bool,
}

impl Ring {
    /// Показать этот звонок.
    pub fn new(mut card: Card) -> Self {
        card.text = tidy(&card.text);
        Self {
            card,
            before: Vec::new(),
            paint: Look::default().palette(),
            says: Vec::new(),
            since: None,
            done: false,
        }
    }

    /// Зазвенело следующее. Прежнее остаётся строкой под ним: хозяин его ещё не видел.
    fn turn_to(&mut self, mut card: Card) {
        card.text = tidy(&card.text);
        let was = std::mem::replace(&mut self.card, card);
        if !was.is(&self.card) {
            self.before.insert(0, was);
            self.before.truncate(BEFORE);
        }
        self.since = None;
    }

    /// Хозяин отозвался. Отзвеневшее гасить уже незачем.
    fn heard(&mut self) {
        if !self.card.missed && !self.done {
            self.says.push(Say::Heard);
        }
    }

    /// О чём звонок.
    fn words(&self) -> &str {
        match (self.card.what, self.card.text.text()) {
            (What::Timer, "") => "Время вышло",
            (_, text) => text,
        }
    }
}

/// Слова хозяина с большой буквы и не длиннее, чем помещается.
fn tidy(text: &Hidden) -> Hidden {
    let words = text.text().split_whitespace();
    let mut kept = String::new();
    let mut long = 0;
    for word in words {
        long += word.chars().count() + 1;
        if long > LONGEST {
            kept.push('…');
            break;
        }
        if kept.is_empty() {
            let mut letters = word.chars();
            kept.extend(letters.next().into_iter().flat_map(char::to_uppercase));
            kept.push_str(letters.as_str());
        } else {
            kept.push(' ');
            kept.push_str(word);
        }
    }
    Hidden::new(kept)
}

impl Body for Ring {
    fn manner(&self) -> Manner {
        let size = [view::WIDE, view::high(self)];
        Manner {
            size,
            least: size,
            quiet: true,
            private: true,
        }
    }

    fn name(&self) -> &'static str {
        match self.card.what {
            What::Alarm => "Будильник",
            What::Timer => "Таймер",
        }
    }

    fn paint(&self) -> Palette {
        self.paint.clone()
    }

    fn sign(&self, ui: &mut Ui<'_>, at: [f32; 2]) {
        self.bell(ui, at);
    }

    fn draw(&mut self, ui: &mut Ui<'_>, body: Rect) {
        if self.show(ui, body) {
            self.heard();
            self.done = true;
        }
    }

    fn take(&mut self, order: Order) {
        if let Order::Open(Open::Ring(card)) = order {
            self.turn_to(card);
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
        false
    }

    fn dismissed(&mut self) {
        self.heard();
    }

    fn is_done(&self) -> bool {
        self.done
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(at: &str, text: &str, missed: bool) -> Card {
        Card {
            what: What::Alarm,
            at: at.to_owned(),
            text: Hidden::new(text.to_owned()),
            missed,
            here: false,
        }
    }

    fn open(ring: &mut Ring, card: Card) {
        ring.take(Order::Open(Open::Ring(card)));
    }

    #[test]
    fn closing_a_ringing_card_says_heard_and_a_missed_one_says_nothing() {
        let mut ring = Ring::new(card("8:00", "принять таблетки", false));
        assert_eq!(ring.words(), "Принять таблетки");
        ring.dismissed();
        assert_eq!(ring.says(), [Say::Heard]);
        open(&mut ring, card("8:00", "принять таблетки", true));
        ring.dismissed();
        assert!(ring.says().is_empty() && ring.before.is_empty());
    }

    #[test]
    fn a_ring_that_nobody_answered_stays_under_the_next_one() {
        let mut ring = Ring::new(card("8:00", "", false));
        for (at, text) in [("8:01", "чай"), ("9:00", "врач"), ("9:30", "")] {
            open(&mut ring, card(at, text, false));
        }
        let before: Vec<&str> = ring.before.iter().map(|card| &*card.at).collect();
        assert_eq!((&*ring.card.at, before), ("9:30", vec!["9:00", "8:01"]));
        assert!(ring.manner().size[1] > Ring::new(card("9:30", "", false)).manner().size[1]);
    }

    #[test]
    fn long_words_end_on_a_whole_word() {
        let long = Hidden::new("позвонить в поликлинику ".repeat(10));
        let kept = tidy(&long);
        assert!(
            kept.text().chars().count() <= LONGEST + 1,
            "{}",
            kept.text()
        );
        assert!(kept.text().starts_with("Позвонить") && kept.text().ends_with("у…"));
    }
}
