//! Большое число с подписью: «8 432 из 10 000». Менять его можно словами: «счёт теперь 370», «вес на
//! полкило меньше».

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::loose::{number, words};
use super::piece::{Caption, Desk, Piece, Tie, beside, digits_fit, digits_high, id};
use super::plan::Block;
use crate::deed::{Deed, Did};
use crate::kit::{Rect, Style, Ui};

/// Большое число.
pub(super) struct Number {
    n: usize,
    name: Caption,
    /// Каким оно было в описании.
    asked: String,
    /// Какое сейчас: его меняют словами.
    at: String,
    /// Слова до числа, само число и слова после: «около», «12,5», «кг».
    parts: [String; 3],
    note: String,
    most: f32,
}

/// Что помнится о числе.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct NumberKept {
    asked: String,
    at: String,
}

impl Number {
    const NOTE: Style = Style::new(15.0);
    const MOST: f32 = 66.0;

    pub(super) fn new(n: usize, name: String, at: String, note: String) -> Self {
        Self {
            n,
            name: Caption::new(name),
            asked: at.clone(),
            parts: split(&at),
            at,
            note,
            most: Self::MOST,
        }
    }

    fn put(&mut self, at: String) {
        self.parts = split(&at);
        self.at = at;
    }

    /// Те же слова вокруг другого числа: «12,5 кг», которым сказали «13», это «13 кг».
    fn around(&self, digits: &str) -> String {
        let [before, _, after] = &self.parts;
        let parts = [before, digits, after].into_iter();
        let parts: Vec<_> = parts.filter(|part| !part.is_empty()).collect();
        parts.join(" ")
    }

    /// Размер цифр и встанет ли подпись рядом с ними.
    fn fit(&self, ui: &mut Ui<'_>, wide: f32, most: f32) -> (f32, bool) {
        let [before, digits, after] = &self.parts;
        let mut words = 0.0;
        for text in [before, after] {
            if !text.is_empty() {
                words += ui.measure(text, Self::word(most), 400.0)[0] + 10.0;
            }
        }
        let size = digits_fit(ui, digits, (wide - words).max(wide * 0.4), most);
        let used = ui.digits_wide(digits, size) + words;
        let note = ui.measure(&self.note, Self::NOTE, 600.0)[0];
        (size, used + note + 14.0 <= wide)
    }

    fn word(size: f32) -> Style {
        Style::new(size * 0.4).strong()
    }
}

impl Piece for Number {
    fn high(&mut self, ui: &mut Ui<'_>, wide: f32) -> f32 {
        let (size, near) = self.fit(ui, wide, self.most);
        let below = if near || self.note.is_empty() {
            0.0
        } else {
            29.0
        };
        self.name.high(ui) + digits_high(size * ui.look.text) + below
    }

    fn asks(&self, ui: &mut Ui<'_>, wide: f32, most: f32) -> Tie {
        self.name.asks(self.fit(ui, wide, most.min(Self::MOST)).0)
    }

    fn tie(&mut self, tie: Tie) {
        self.name.tie(tie);
        self.most = tie.most;
    }

    fn least(&self) -> f32 {
        104.0
    }

    fn likes(&self) -> f32 {
        360.0
    }

    fn draw(&mut self, ui: &mut Ui<'_>, place: Rect, _desk: &mut Desk) {
        let (ink, soft) = (ui.look.ink, ui.look.soft);
        let y = self.name.draw(ui, place).y;
        let (size, near) = self.fit(ui, place.w, self.most);
        let [before, digits, after] = &self.parts;
        let mut x = place.x;
        if !before.is_empty() {
            x += beside(ui, before, Self::word(size), (x, y, size), place.w, ink) + 10.0;
        }
        if !digits.is_empty() {
            // Точки знака начинаются чуть правее его места: сдвигаем их к краю слов.
            let left = x - size * 0.06;
            x = left + ui.digits(id("number", self.n, 0), [left, y], digits, size, ink)[0] + 10.0;
        }
        let rest = (place.right() - x).max(1.0);
        if !after.is_empty() {
            x += beside(ui, after, Self::word(size), (x, y, size), rest, ink) + 12.0;
        }
        if near {
            let rest = (place.right() - x).max(1.0);
            beside(ui, &self.note, Self::NOTE, (x + 2.0, y, size), rest, soft);
        } else {
            let y = y + digits_high(size * ui.look.text) + 5.0;
            ui.words(&self.note, Self::NOTE, Rect { y, ..place }, soft);
        }
    }

    fn kept(&self, _now: f64) -> Value {
        let kept = NumberKept {
            asked: self.asked.clone(),
            at: self.at.clone(),
        };
        serde_json::to_value(kept).unwrap_or_default()
    }

    fn recall(&mut self, kept: &Value, _now: Option<f64>) {
        let Ok(kept) = NumberKept::deserialize(kept) else {
            return;
        };
        if kept.asked == self.asked {
            self.put(kept.at);
        }
    }

    fn live(&self, block: &mut Block, _now: f64) {
        if let Block::Number { at, .. } = block {
            at.clone_from(&self.at);
        }
    }

    fn takes(&self, deed: &Deed) -> bool {
        match deed {
            Deed::Set(value) => words(value).is_some(),
            Deed::By(value) => number(value).is_some_and(|by| added(&self.parts[1], by).is_some()),
            _ => false,
        }
    }

    fn does(&mut self, deed: &Deed, _now: f64, desk: &mut Desk) -> Did {
        let to = match deed {
            Deed::Set(value) => words(value).map(|said| match split(&said) {
                [before, digits, after] if before.is_empty() && after.is_empty() => {
                    self.around(&digits)
                }
                _ => said,
            }),
            Deed::By(value) => number(value)
                .and_then(|by| added(&self.parts[1], by))
                .map(|digits| self.around(&digits)),
            _ => None,
        };
        match to {
            None => Did::No,
            Some(to) if to == self.at => Did::Same,
            Some(to) => {
                self.put(to);
                desk.touched = true;
                Did::Done
            }
        }
    }

    fn hear(&mut self, block: &Block) {
        if let Block::Number { at, .. } = block {
            self.asked.clone_from(at);
        }
    }
}

/// Число, к которому прибавили: столько же знаков после запятой и те же пробелы между разрядами.
/// «3/5» и «10:30» это не число, их так не складывают.
fn added(digits: &str, by: f64) -> Option<String> {
    let plain = digits.trim_end_matches(['%', '°']);
    let sign = &digits[plain.len()..];
    let is_part = |c: char| c.is_ascii_digit() || c.is_whitespace() || ",.-+".contains(c);
    if !plain.chars().all(is_part) {
        return None;
    }
    let at = number(&Value::from(plain))?;
    let signs = |text: &str| {
        text.split_once(['.', ','])
            .map_or(0, |(_, rest)| rest.len())
    };
    let signs = signs(plain).max(signs(&by.to_string())).min(3);
    let text = format!("{:.signs$}", at + by).replace('.', ",");
    let (whole, rest) = text.split_once(',').unwrap_or((&text, ""));
    let mut made = String::new();
    let long = whole.trim_start_matches('-').len();
    for (i, c) in whole.chars().enumerate() {
        // Разряды отделяли пробелом: так и остаётся.
        let left = whole.len() - i;
        if plain.contains(char::is_whitespace) && left % 3 == 0 && left < long {
            made.push(' ');
        }
        made.push(c);
    }
    if !rest.is_empty() {
        made.push(',');
        made.push_str(rest);
    }
    Some(made + sign)
}

/// Слова до числа, число из знаков, которые есть у точек, и слова после.
fn split(at: &str) -> [String; 3] {
    let sign = |c: char| c.is_ascii_digit() || matches!(c, '-' | '+');
    let Some(from) = at.find(sign) else {
        return [at.trim().to_owned(), String::new(), String::new()];
    };
    let inside = |c: char| {
        c.is_ascii_digit() || ".,:/%°×+-=".contains(c) || (c.is_whitespace() && c != '\n')
    };
    let rest = &at[from..];
    let end = rest.find(|c| !inside(c)).unwrap_or(rest.len());
    let digits = rest[..end].trim();
    [
        at[..from].trim().to_owned(),
        digits.to_owned(),
        rest[end..].trim().to_owned(),
    ]
}

#[cfg(test)]
mod tests {
    use super::super::piece::desk;
    use super::*;

    #[test]
    fn a_number_is_told_from_the_words_around_it() {
        assert_eq!(split("8 432"), ["", "8 432", ""]);
        assert_eq!(split("12,5 кг"), ["", "12,5", "кг"]);
        assert_eq!(split("около 40%"), ["около", "40%", ""]);
        assert_eq!(split("готово"), ["готово", "", ""]);
    }

    #[test]
    fn a_number_is_changed_by_words_and_keeps_its_unit() {
        let mut desk = desk("Счёт");
        let mut after = |at: &str, deed: Deed| {
            let mut one = Number::new(0, String::new(), at.to_owned(), String::new());
            let did = one.takes(&deed).then(|| one.does(&deed, 0.0, &mut desk));
            (did.unwrap_or(Did::No), one.at)
        };
        let set = |to: &str| Deed::Set(Value::from(to));
        let by = |by: f64| Deed::By(Value::from(by));
        for (at, deed, to) in [
            ("250", Deed::Set(Value::from(370)), "370"),
            ("12,5 кг", set("13"), "13 кг"),
            ("около 40%", set("45%"), "около 45%"),
            ("250", set("370 очков"), "370 очков"),
            ("8 432", by(1_600.0), "10 032"),
            ("12,5 кг", by(-0.5), "12,0 кг"),
            ("40%", by(5.0), "45%"),
            ("-2°", by(3.0), "1°"),
        ] {
            assert_eq!(after(at, deed), (Did::Done, to.to_owned()), "{at}");
        }
        assert_eq!(after("250", set("250")).0, Did::Same);
        assert_eq!(after("3/5", by(1.0)).0, Did::No);
        assert_eq!(after("готово", by(1.0)).0, Did::No);
        // Сменённое помнится, пока о числе не сказали по-другому.
        let mut was = Number::new(0, String::new(), "250".to_owned(), String::new());
        was.does(&set("370"), 0.0, &mut desk);
        let kept = was.kept(0.0);
        let again = |asked: &str| {
            let mut one = Number::new(0, String::new(), asked.to_owned(), String::new());
            one.recall(&kept, None);
            one.at
        };
        assert_eq!((again("250"), again("90")), ("370".into(), "90".into()));
    }
}
