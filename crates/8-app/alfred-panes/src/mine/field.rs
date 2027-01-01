//! Одно поле: что в нём написано, что помнит Альфред и чем кончилась последняя просьба к нему.

use super::check;
use super::{Answer, Part};
use crate::hidden::Hidden;
use crate::line::Say;

/// Столько секунд ждём ответа.
const PATIENCE: f64 = 4.0;

/// Поле.
pub(super) struct Field {
    part: Part,
    /// Что сейчас написано.
    pub(super) text: Hidden,
    /// Что записано у Альфреда; пусто, если ничего.
    kept: Hidden,
    /// Запись есть, но прочитать её не вышло.
    unread: bool,
    /// Курсор стоит здесь.
    open: bool,
    state: State,
}

enum State {
    /// Просить пока не о чем.
    Calm,
    /// Просьба ушла, ответа ещё нет. Пустая просьба значит «забудь».
    Sent { text: Hidden, until: f64 },
    /// Альфред промолчал. Ответ ещё может прийти.
    Silent { text: Hidden },
    /// Не записано, и вот почему.
    Refused(String),
}

/// Что сказать под полем.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Note<'a> {
    /// Просто слова.
    Said(&'a str),
    /// Слова и «Ещё раз».
    Again(&'static str),
}

impl Field {
    pub(super) fn new(part: Part) -> Self {
        Self {
            part,
            text: Hidden::default(),
            kept: Hidden::default(),
            unread: false,
            open: false,
            state: State::Calm,
        }
    }

    /// Альфред прислал, что помнит. То, что хозяин сейчас пишет или уже отправил, не трогаем.
    pub(super) fn learn(&mut self, kept: Option<Hidden>, unread: bool) {
        let busy = self.is_dirty() || matches!(self.state, State::Sent { .. });
        self.kept = kept.unwrap_or_default();
        self.unread = unread && self.kept.is_empty();
        if !busy {
            self.text = self.kept.clone();
            self.state = State::Calm;
        }
    }

    /// Стоит ли в поле курсор. Вышли из него: есть ли что записать.
    pub(super) fn look(&mut self, open: bool, now: f64) -> Option<Say> {
        self.open = open;
        self.settle(now)
    }

    /// Текст сменили руками: прежние слова под полем уже не о нём.
    pub(super) fn touched(&mut self) {
        if !matches!(self.state, State::Sent { .. }) {
            self.state = State::Calm;
        }
    }

    /// Записать то, что вписано, если хозяин закончил и об этом ещё не просили.
    pub(super) fn settle(&mut self, now: f64) -> Option<Say> {
        if self.open || !matches!(self.state, State::Calm) {
            return None;
        }
        let text = self.text.text().trim();
        let clean = match self.part {
            _ if text.is_empty() => Ok(String::new()),
            Part::Email => check::email(text),
            Part::BirthDate => check::date(text, this_year()),
            _ => Ok(text.to_owned()),
        };
        match clean {
            Ok(clean) => {
                self.text = Hidden::new(clean);
                (self.text != self.kept).then(|| self.send(now))
            }
            Err(why) => {
                self.state = State::Refused(why.to_owned());
                None
            }
        }
    }

    /// Стереть и попросить забыть.
    pub(super) fn forget(&mut self, now: f64) -> Say {
        self.text = Hidden::default();
        self.send(now)
    }

    /// Попросить ещё раз о том, на что Альфред промолчал.
    pub(super) fn again(&mut self, now: f64) -> Option<Say> {
        match &self.state {
            State::Silent { text } if text.is_empty() => Some(self.forget(now)),
            State::Silent { .. } => {
                // Пока он молчал, написанное могли и поправить.
                self.state = State::Calm;
                self.look(false, now)
            }
            _ => None,
        }
    }

    fn send(&mut self, now: f64) -> Say {
        let text = self.text.clone();
        self.state = State::Sent {
            text: text.clone(),
            until: now + PATIENCE,
        };
        if text.is_empty() {
            Say::Forget(self.part)
        } else {
            Say::Keep {
                part: self.part,
                text,
            }
        }
    }

    /// Ответ Альфреда об этом поле.
    pub(super) fn answer(&mut self, answer: Answer) {
        let asked = match std::mem::replace(&mut self.state, State::Calm) {
            State::Sent { text, .. } | State::Silent { text } => Some(text),
            state => {
                self.state = state;
                None
            }
        };
        match answer {
            Answer::Kept { .. } => {
                if let Some(text) = asked {
                    self.kept = text;
                    self.unread = false;
                }
            }
            Answer::Gone { .. } => {
                if self.text == self.kept {
                    self.text = Hidden::default();
                }
                self.kept = Hidden::default();
                self.unread = false;
            }
            // Пока он отвечал, хозяин написал другое: отказ уже не об этом, новое уйдёт само.
            Answer::Refused { .. } if asked.as_ref().is_some_and(|text| *text != self.text) => {}
            Answer::Refused { why, .. } => {
                let gone = asked.is_some_and(|text| text.is_empty());
                self.state = State::Refused(if gone {
                    self.text = self.kept.clone();
                    format!("Не стёрлось: {why}")
                } else {
                    format!("Не записалось: {why}")
                });
            }
        }
    }

    /// Вышло ли время ждать. `true`: только что.
    pub(super) fn wait(&mut self, now: f64) -> bool {
        let State::Sent { text, until } = &self.state else {
            return false;
        };
        if now < *until {
            return false;
        }
        let text = text.clone();
        if text.is_empty() {
            self.text = self.kept.clone();
        }
        self.state = State::Silent { text };
        true
    }

    /// Когда ждать станет нечего.
    pub(super) fn until(&self) -> Option<f64> {
        match self.state {
            State::Sent { until, .. } => Some(until),
            _ => None,
        }
    }

    /// Окно закрывают: отправить и то, из чего не вышли, и то, на что не ответили.
    pub(super) fn leave(&mut self, now: f64) -> Option<Say> {
        let left = match &self.state {
            State::Sent { text, .. } => *text != self.text,
            State::Silent { .. } => true,
            _ => false,
        };
        if left {
            self.state = State::Calm;
        }
        self.look(false, now)
    }

    /// Вернуть записанное. `false`: оно и так здесь.
    pub(super) fn restore(&mut self) -> bool {
        let dirty = self.is_dirty();
        self.text = self.kept.clone();
        self.touched();
        dirty
    }

    /// Написано не то, что записано.
    fn is_dirty(&self) -> bool {
        self.text != self.kept
    }

    /// Есть ли что забывать.
    pub(super) fn is_known(&self) -> bool {
        let gone = matches!(&self.state, State::Sent { text, .. } if text.is_empty());
        !gone && (self.unread || !self.kept.is_empty())
    }

    /// Горит ли часть силуэта: записано и не стёрто.
    pub(super) fn is_lit(&self) -> bool {
        !self.kept.is_empty() && !self.text.text().trim().is_empty()
    }

    /// Какая доля части горит красным: пока пишут, тем больше, чем больше написано, а отправленное
    /// ждёт ответа всё красное.
    pub(super) fn live(&self) -> f32 {
        let count = self.text.text().trim().chars().count() as f32;
        match &self.state {
            State::Sent { text, .. } | State::Silent { text } => f32::from(!text.is_empty()),
            _ if self.is_dirty() && count > 0.0 => {
                (1.0 - (-1.7 * count / self.part.usual()).exp()).max(0.12)
            }
            _ => 0.0,
        }
    }

    /// Что сказать под полем.
    pub(super) fn note(&self) -> Option<Note<'_>> {
        Some(match &self.state {
            State::Refused(why) => Note::Said(why),
            State::Silent { text } if text.is_empty() => Note::Again("Не стёрлось."),
            State::Silent { .. } => Note::Again("Не записалось."),
            _ if self.unread && self.text.is_empty() => {
                Note::Said("Запись не читается, впишите заново")
            }
            _ => return None,
        })
    }
}

/// Какой сейчас год. Ошибиться можно только в новогоднюю ночь.
fn this_year() -> u32 {
    const YEAR: u64 = 31_556_952;
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    1970 + (since.map_or(0, |since| since.as_secs()) / YEAR) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept(part: Part) -> Answer {
        Answer::Kept { kept: part }
    }

    fn keep(part: Part, text: &str) -> Say {
        let text = Hidden::new(text.to_owned());
        Say::Keep { part, text }
    }

    fn write(field: &mut Field, text: &str) {
        field.look(true, 0.0);
        text.clone_into(field.text.edit());
        field.touched();
    }

    #[test]
    fn a_field_is_kept_once_when_left() {
        let mut field = Field::new(Part::City);
        write(&mut field, " Берлин ");
        assert_eq!(field.look(true, 1.0), None);
        assert!(field.live() > 0.0 && !field.is_lit());
        assert_eq!(field.look(false, 1.0), Some(keep(Part::City, "Берлин")));
        assert_eq!(field.look(false, 1.1), None);
        field.answer(kept(Part::City));
        assert_eq!(field.look(false, 1.2), None);
        assert!(field.is_lit() && field.live() == 0.0 && field.until().is_none());
        // Стёрли руками и вышли: это «забудь».
        write(&mut field, "");
        assert_eq!(field.look(false, 2.0), Some(Say::Forget(Part::City)));
        field.answer(Answer::Gone { gone: Part::City });
        assert!(!field.is_lit() && !field.is_known());
        assert_eq!(field.look(false, 3.0), None);
    }

    #[test]
    fn a_date_goes_out_clean_and_a_strange_one_stays() {
        let mut field = Field::new(Part::BirthDate);
        write(&mut field, "1 февраля");
        assert_eq!(field.look(false, 0.0), None);
        assert!(matches!(field.note(), Some(Note::Said(_))));
        assert_eq!(field.look(false, 0.1), None);
        write(&mut field, "1 февраля 1999");
        assert_eq!(field.note(), None);
        assert_eq!(
            field.look(false, 0.2),
            Some(keep(Part::BirthDate, "01.02.1999"))
        );
        field.answer(kept(Part::BirthDate));
        // То же самое другими словами заново не отправляется.
        write(&mut field, "1.2.99");
        assert_eq!(field.look(false, 0.3), None);
        assert_eq!(field.text.text(), "01.02.1999");
    }

    #[test]
    fn silence_is_said_and_a_late_answer_still_counts() {
        let mut field = Field::new(Part::Phone);
        write(&mut field, "112");
        field.look(false, 10.0);
        assert_eq!(field.until(), Some(14.0));
        // Пока он молчит, номер успели дописать: ещё раз просят уже о новом.
        write(&mut field, "1120");
        assert_eq!(field.look(false, 11.0), None);
        assert!(!field.wait(13.9) && field.wait(14.0) && !field.wait(15.0));
        assert_eq!(field.note(), Some(Note::Again("Не записалось.")));
        assert_eq!(field.look(false, 15.0), None);
        assert_eq!(field.again(16.0), Some(keep(Part::Phone, "1120")));
        field.wait(20.0);
        field.answer(kept(Part::Phone));
        assert!(field.is_lit() && field.note().is_none());
    }

    #[test]
    fn a_refusal_of_old_text_does_not_hold_back_the_new_one() {
        let mut field = Field::new(Part::Phone);
        let refuse = || Answer::Refused {
            refused: Part::Phone,
            why: "слишком коротко".to_owned(),
        };
        write(&mut field, "112");
        assert!(field.look(false, 0.0).is_some());
        write(&mut field, "030 1234567");
        assert_eq!(field.look(false, 0.5), None);
        field.answer(refuse());
        assert_eq!(field.note(), None);
        assert_eq!(
            field.look(false, 0.6),
            Some(keep(Part::Phone, "030 1234567"))
        );
        field.answer(refuse());
        assert!(field.note().is_some());
        assert_eq!(field.look(false, 0.7), None);
    }

    #[test]
    fn what_could_not_be_forgotten_comes_back() {
        let mut field = Field::new(Part::Street);
        field.learn(Some(Hidden::new("Садовая".to_owned())), false);
        assert_eq!(field.forget(0.0), Say::Forget(Part::Street));
        assert!(!field.is_lit() && !field.is_known());
        let why = "хранилище закрыто".to_owned();
        let refused = Part::Street;
        field.answer(Answer::Refused { refused, why });
        assert_eq!(field.text.text(), "Садовая");
        assert_eq!(
            field.note(),
            Some(Note::Said("Не стёрлось: хранилище закрыто"))
        );
        field.forget(1.0);
        assert!(field.wait(5.0) && field.is_lit());
        assert_eq!(field.note(), Some(Note::Again("Не стёрлось.")));
        assert_eq!(field.again(6.0), Some(Say::Forget(Part::Street)));
    }

    #[test]
    fn escape_and_a_reopened_window_do_not_mix_up_the_text() {
        let mut field = Field::new(Part::LastName);
        field.learn(None, true);
        assert!(field.is_known() && field.note().is_some());
        write(&mut field, "Кар");
        assert_eq!(field.note(), None);
        field.learn(Some(Hidden::new("Каримова".to_owned())), false);
        assert_eq!(field.text.text(), "Кар");
        assert!(field.restore() && !field.restore());
        assert_eq!(field.text.text(), "Каримова");
        assert_eq!(field.leave(9.0), None);
        write(&mut field, "Каримов");
        assert_eq!(field.leave(9.0), Some(keep(Part::LastName, "Каримов")));
    }
}
