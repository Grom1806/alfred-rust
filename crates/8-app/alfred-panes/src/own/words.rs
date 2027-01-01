//! Слова: заголовок, абзац, лист для записей.

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::piece::{Caption, Desk, Piece, Spare, Tie, id};
use super::plan::Block;
use crate::deed::{Deed, Did, Way};
use crate::kit::{EditAsk, Rect, Style, Ui};

/// Заголовок.
pub(super) struct Head(pub(super) String);

impl Head {
    fn style(wide: f32) -> Style {
        Style {
            lead: 1.22,
            ..Style::new(if wide < 340.0 { 21.0 } else { 24.0 })
                .strong()
                .lines(3)
        }
    }
}

impl Piece for Head {
    fn high(&mut self, ui: &mut Ui<'_>, wide: f32) -> f32 {
        ui.measure(&self.0, Self::style(wide), wide)[1]
    }

    fn draw(&mut self, ui: &mut Ui<'_>, place: Rect, _desk: &mut Desk) {
        let ink = ui.look.ink;
        ui.words(&self.0, Self::style(place.w), place, ink);
    }
}

/// Абзац.
pub(super) struct Text(pub(super) String);

impl Text {
    const STYLE: Style = Style {
        lead: 1.5,
        ..Style::new(16.0).lines(0)
    };
}

impl Piece for Text {
    fn high(&mut self, ui: &mut Ui<'_>, wide: f32) -> f32 {
        ui.measure(&self.0, Self::STYLE, wide)[1]
    }

    fn draw(&mut self, ui: &mut Ui<'_>, place: Rect, _desk: &mut Desk) {
        // Чуть тише заголовка, но читать это надо легко.
        let ink = ui.look.ink.mix(ui.look.soft, 0.4);
        ui.words(&self.0, Self::STYLE, place, ink);
    }

    fn likes(&self) -> f32 {
        440.0
    }
}

/// Лист для записей. Хозяин пишет прямо в нём, и его слова описание окна никогда не стирает.
pub(super) struct Note {
    n: usize,
    name: Caption,
    /// Что было написано в описании.
    asked: String,
    /// `asked` это то, что мозг видел в самом листе, а не то, что он когда-то описал.
    seen: bool,
    text: String,
    /// Сколько места занял текст на прошлом кадре.
    high: f32,
    /// Прежние тексты, стёртые словами, последний в конце. Помнятся, пока окно открыто.
    gone: VecDeque<String>,
    /// Куда просили прокрутить длинную запись.
    roll: Option<Way>,
}

/// Что помнится о листе.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct NoteKept {
    asked: String,
    seen: bool,
    text: String,
}

impl Note {
    const SIZE: f32 = 16.0;
    /// Сколько прежних текстов помнит лист.
    const PAST: usize = 8;

    pub(super) fn new(n: usize, name: String, text: String) -> Self {
        Self {
            n,
            name: Caption::new(name),
            asked: text.clone(),
            seen: false,
            text,
            high: 0.0,
            gone: VecDeque::new(),
            roll: None,
        }
    }

    /// Лист в точку, как в тетради: шаг равен высоте строки, у руки точки чуть крупнее.
    fn dots(&self, ui: &mut Ui<'_>, sheet: Rect) {
        let step = Self::SIZE * ui.look.text * Style::new(Self::SIZE).lead;
        let (across, down) = ((sheet.w / step) as usize, ((sheet.h - 8.0) / step) as usize);
        let wide = sheet.w / across.max(1) as f32;
        // Руку забирает поле, которое рисуется следом; здесь нужно только, где она.
        let warm = ui.warmth(id("note", self.n, 0));
        let hand = ui.pointer().filter(|_| warm > 0.0);
        let rail = ui.look.rail;
        for row in 1..=down {
            for column in 0..=across {
                let at = [sheet.x + wide * column as f32, sheet.y + step * row as f32];
                let near = hand.map_or(0.0, |[x, y]| {
                    let far = (at[0] - x).powi(2) + (at[1] - y).powi(2);
                    (-far / 2_400.0).exp() * warm
                });
                ui.dot(at, 0.85 + near * 1.1, rail);
            }
        }
    }
}

impl Piece for Note {
    /// Длиннее этого запись прокручивается внутри своего листа.
    fn high(&mut self, ui: &mut Ui<'_>, _wide: f32) -> f32 {
        self.name.high(ui) + self.high.clamp(150.0, 340.0)
    }

    fn asks(&self, _ui: &mut Ui<'_>, _wide: f32, most: f32) -> Tie {
        self.name.asks(most)
    }

    fn tie(&mut self, tie: Tie) {
        self.name.tie(tie);
    }

    fn spare(&self) -> Spare {
        Spare::All
    }

    fn likes(&self) -> f32 {
        440.0
    }

    fn draw(&mut self, ui: &mut Ui<'_>, place: Rect, desk: &mut Desk) {
        let sheet = self.name.draw(ui, place);
        self.dots(ui, sheet);
        let ask = EditAsk {
            hint: "Пишите здесь",
            size: Self::SIZE,
            many: true,
        };
        if let Some(way) = self.roll.take() {
            ui.roll_edit(id("note", self.n, 0), way, sheet.h, self.high);
        }
        let done = ui.edit(id("note", self.n, 0), sheet, &mut self.text, &ask);
        self.high = done.high;
        if done.changed {
            desk.touched = true;
        }
    }

    fn kept(&self, _now: f64) -> Value {
        let kept = NoteKept {
            asked: self.asked.clone(),
            seen: self.seen,
            text: self.text.clone(),
        };
        serde_json::to_value(kept).unwrap_or_default()
    }

    fn recall(&mut self, kept: &Value, _now: Option<f64>) {
        let Ok(kept) = NoteKept::deserialize(kept) else {
            return;
        };
        if self.asked == kept.asked {
            self.text = kept.text;
            return;
        }
        let own = kept.text.trim_end();
        // Хозяин здесь ничего не писал: лист такой, каким его описали сейчас.
        if own.is_empty() || kept.text == kept.asked {
            return;
        }
        let news = self.asked.trim();
        let more = news.strip_prefix(kept.asked.trim());
        // Альфред переписал то, что видел, а хозяин писал дальше: его слова остаются после новых.
        let after = kept.text.strip_prefix(&*kept.asked);
        if let (true, None, Some(after)) = (kept.seen, more, after) {
            self.text = format!("{}{after}", self.asked);
            return;
        }
        // Альфред дописал своё: оно встаёт под словами хозяина, а не вместо них.
        let more = more.unwrap_or(news).trim();
        self.text = if own.contains(more) {
            own.to_owned()
        } else {
            format!("{own}\n{more}")
        };
    }

    fn live(&self, block: &mut Block, _now: f64) {
        if let Block::Note { text, .. } = block {
            text.clone_from(&self.text);
        }
    }

    fn takes(&self, deed: &Deed) -> bool {
        match deed {
            Deed::Back => !self.gone.is_empty(),
            Deed::Add(_) | Deed::Write(_) | Deed::Clear(false) | Deed::Scroll(_) => true,
            _ => false,
        }
    }

    fn does(&mut self, deed: &Deed, _now: f64, desk: &mut Desk) -> Did {
        let text = match deed {
            Deed::Scroll(way) => {
                self.roll = Some(*way);
                return Did::Done;
            }
            Deed::Back => match self.gone.pop_back() {
                Some(was) => was,
                None => return Did::Same,
            },
            Deed::Add(more) => {
                // Дописанное встаёт под словами хозяина, и его сразу видно.
                self.roll = Some(Way::Bottom);
                let own = self.text.trim_end();
                let line = if own.is_empty() { "" } else { "\n" };
                format!("{own}{line}{more}")
            }
            Deed::Write(text) => text.clone(),
            _ => String::new(),
        };
        if text == self.text {
            return Did::Same;
        }
        let was = std::mem::replace(&mut self.text, text);
        if !was.trim().is_empty() && !matches!(deed, Deed::Add(_)) {
            self.gone.retain(|old| *old != was);
            if matches!(deed, Deed::Back) {
                // Нынешнее не пропадает: «верни» обойдёт все прежние и дойдёт до него.
                self.gone.push_front(was);
            } else {
                self.gone.push_back(was);
            }
            if self.gone.len() > Self::PAST {
                self.gone.pop_front();
            }
        }
        desk.touched = true;
        desk.grown = true;
        Did::Done
    }

    fn hear(&mut self, block: &Block) {
        if let Block::Note { text, .. } = block {
            self.asked.clone_from(text);
            self.seen = true;
        }
    }

    fn keys(&mut self, ui: &mut Ui<'_>, desk: &mut Desk) {
        let typed = ui.take_typed();
        if !typed.trim().is_empty() {
            self.text.push_str(&typed);
            ui.choose(Some(id("note", self.n, 0)));
            ui.stay_awake();
            desk.touched = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_description_never_erases_what_was_written_by_hand() {
        let mut was = Note::new(0, String::new(), "Купить мёд".to_owned());
        was.text.push_str("\nПозвонить");
        let kept = was.kept(0.0);
        let after = |asked: &str| {
            let mut note = Note::new(0, String::new(), asked.to_owned());
            note.recall(&kept, None);
            note.text
        };
        assert_eq!(after("Купить мёд"), "Купить мёд\nПозвонить");
        assert_eq!(after("Взять зонт"), "Купить мёд\nПозвонить\nВзять зонт");
        assert_eq!(after(""), "Купить мёд\nПозвонить");
        // Лист, в котором хозяин ничего не писал, слушается описания.
        let kept = Note::new(0, String::new(), "Старое".to_owned()).kept(0.0);
        let mut note = Note::new(0, String::new(), "Новое".to_owned());
        note.recall(&kept, None);
        assert_eq!(note.text, "Новое");
        // Альфред видел «Купить мёд», а «Позвонить» хозяин дописал, пока он думал.
        was.hear(&Block::Note {
            name: String::new(),
            text: "Купить мёд".to_owned(),
        });
        let kept = was.kept(0.0);
        let mut note = Note::new(0, String::new(), "Купить чай".to_owned());
        note.recall(&kept, None);
        assert_eq!(note.text, "Купить чай\nПозвонить");
    }
}
