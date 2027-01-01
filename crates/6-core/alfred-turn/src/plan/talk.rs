//! Беседа: кто её начинает и что из слов собеседника звучит.
//!
//! Начинает обычный мозг строкой `talk on`, и только когда поговорить захотел сам хозяин. Дальше
//! отвечает собеседник, а рук у него нет: исполнителя в [`TurnEngine::run_talk`] не бывает, и что
//! бы он ни написал, на компьютере хозяина ничего не изменится.

use std::cell::Cell;
use std::rc::Rc;

use alfred_desktop::Desktop;
use alfred_domain::{Origin, Stage, TurnEvent};
use alfred_exec::{CancelToken, Clock, IntentLog};
use alfred_plan::{LineSplitter, TalkLine, TalkReader, TalkSaid};

use super::claims::claims_deed;
use super::spoken::{only_ready, sentences, words, worth_telling};
use super::{Flow, Rounds, Run};
use crate::TurnEngine;
use crate::marks::Marker;
use crate::provenance::talk_asked;

/// Беседа, в которую мозг может перейти.
#[derive(Debug, Default)]
pub(super) struct Begun {
    /// Общий с вызывающим признак; `None`: собеседника нет.
    told: Option<Rc<Cell<bool>>>,
    /// Она уже идёт.
    goes: bool,
}

/// Собеседника просят о деле. Сказанное по имени к нему не попадает.
const CALL_ME: &str = "Чтобы я что-то сделал, назовите меня по имени.";

impl Rounds {
    /// Дело, из которого мозг может начать беседу. `begun` станет истиной раньше, чем прозвучит
    /// первая её фраза.
    #[must_use]
    pub fn with_talk(mut self, begun: Rc<Cell<bool>>) -> Self {
        self.talk.told = Some(begun);
        self
    }

    /// Беседа уже идёт: `talk on` её не начинает, а отдаёт эти слова собеседнику.
    #[must_use]
    pub const fn within_talk(mut self, on: bool) -> Self {
        self.talk.goes = on;
        self
    }
}

/// Что дальше с беседой.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TalkEnd {
    /// Идёт дальше. Сюда же молчание, обрыв ответа и отмена.
    Goes,
    /// Окончена, прощание уже прозвучало.
    Over,
    /// Сказали не ему.
    NotMine,
}

/// Ответ собеседника.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TalkReply {
    /// Сказанное хозяину; пусто, если он молча слушает.
    pub text: String,
    /// События хода для журнала, без единого слова беседы.
    pub events: Vec<TurnEvent>,
    /// Что дальше.
    pub end: TalkEnd,
}

/// Хвастает ли собеседник делом на компьютере. Здесь, в отличие от рассказа, сомнение решается в
/// пользу слов: он пересказывает чужие поступки, и в «Я слышу, что он удалил вашу переписку»
/// удалил не Альфред. Поэтому «я» считается только внутри своей части фразы.
fn boasts(text: &str, asked: &str) -> bool {
    let did = |s: &str| claims_deed(s, asked, only_ready(s));
    sentences(text).any(|s| {
        !s.ends_with('?') && !words(s).iter().any(|w| w == "бы") && did(s) && s.split(',').any(did)
    })
}

/// Ответ, который ещё читается. Движка здесь нет: собеседнику нечем что-то сделать.
struct Talking<'a> {
    asked: &'a str,
    reader: TalkReader,
    text: String,
    end: TalkEnd,
    say: &'a mut dyn FnMut(&str),
}

impl Talking<'_> {
    /// Строки, дописанные к этому времени. Отмена проверяется перед каждой: хозяин уже говорит
    /// дальше, и остаток ответа прозвучал бы поверх его слов.
    fn read(&mut self, lines: &mut Vec<Box<str>>, cancel: &CancelToken) -> Flow {
        for line in lines.drain(..) {
            if cancel.is_cancelled() || self.line(&line) == Flow::Stop {
                return Flow::Stop;
            }
        }
        if cancel.is_cancelled() {
            Flow::Stop
        } else {
            Flow::Go
        }
    }

    fn line(&mut self, line: &str) -> Flow {
        match self.reader.line(line) {
            Some(TalkSaid::Say(text)) if !boasts(text, self.asked) => {
                if let Some(text) = worth_telling(text, self.asked) {
                    self.sound(&text);
                }
            }
            // Прощание может стоять и после этой строки.
            Some(TalkSaid::Talk(TalkLine::Off)) => self.end = TalkEnd::Over,
            Some(TalkSaid::Talk(TalkLine::Act)) if self.text.is_empty() => self.sound(CALL_ME),
            Some(TalkSaid::Done) => return Flow::Stop,
            Some(TalkSaid::NotMine) => {
                self.end = TalkEnd::NotMine;
                return Flow::Stop;
            }
            Some(TalkSaid::Say(_) | TalkSaid::Talk(_)) | None => {}
        }
        Flow::Go
    }

    fn sound(&mut self, text: &str) {
        if !self.text.is_empty() {
            self.text.push(' ');
        }
        self.text.push_str(text);
        (self.say)(text);
    }
}

impl<D: Desktop, C: Clock, L: IntentLog> TurnEngine<D, C, L> {
    /// Строка `talk …` обычного мозга. Начать беседу может только `on`, и только со слов хозяина:
    /// `off` и `act` говорит собеседник.
    pub(super) fn talk_line(&self, line: TalkLine, cancel: &CancelToken, run: &Run<'_>) {
        let own = run.origin
            == Origin::Model {
                foreign_seen: false,
            };
        let Some(rounds) = run.rounds.as_ref() else {
            return;
        };
        // Идущую беседу начал сам хозяин, и чужому тексту на экране начинать уже нечего. Отказ
        // оставил бы его слова без ответа. «Мне скучно» о разговоре словами не говорит: решает судья.
        let asked = || {
            talk_asked(&self.check_task, self.smart.foreign())
                || self.he_asked("start a conversation with him", cancel)
        };
        if line == TalkLine::On
            && (rounds.talk.goes || own && asked())
            && let Some(begun) = rounds.talk.told.as_ref()
        {
            begun.set(true);
        }
    }

    /// Прочитать ответ собеседника по кускам: каждая фраза уходит в `say`, как дописана.
    ///
    /// Строки дел ничего не делают и не звучат. После отмены не звучит ничего, и сам ответ уже
    /// ничего не решает.
    pub fn run_talk<I, S>(
        &mut self,
        chunks: I,
        asked: &str,
        cancel: &CancelToken,
        say: &mut dyn FnMut(&str),
    ) -> TalkReply
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        self.early.forget_partial();
        let turn = self.ids.turn();
        let m = Marker::new(turn, self.exec.clock().now(), self.cfg.marks);
        let mut events = Vec::with_capacity(2 + m.extra(4));
        events.push(TurnEvent::Started { turn, chars: 0 });
        m.mark(self.exec.clock().now(), Stage::Heard, &mut events);
        let mut partner = Talking {
            asked,
            reader: TalkReader::new(asked),
            text: String::new(),
            end: TalkEnd::Goes,
            say,
        };
        let mut splitter = LineSplitter::new();
        let mut lines: Vec<Box<str>> = Vec::new();
        let mut first = true;
        let mut flow = Flow::Go;
        for chunk in chunks {
            if std::mem::take(&mut first) {
                m.mark(self.exec.clock().now(), Stage::BrainFirstToken, &mut events);
            }
            splitter.push(chunk.as_ref(), &mut lines);
            flow = partner.read(&mut lines, cancel);
            if flow == Flow::Stop {
                break;
            }
        }
        if flow == Flow::Go {
            splitter.finish(&mut lines);
            partner.read(&mut lines, cancel);
        }
        m.mark(self.exec.clock().now(), Stage::EndLine, &mut events);
        m.mark(self.exec.clock().now(), Stage::Finished, &mut events);
        events.push(TurnEvent::Finished { turn });
        TalkReply {
            text: partner.text,
            events,
            end: if cancel.is_cancelled() {
                TalkEnd::Goes
            } else {
                partner.end
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::boasts;

    #[test]
    fn he_retells_deeds_of_others_and_does_not_boast_of_his_own() {
        for said in [
            "Открыл почту.",
            "Хорошо, я отправил письмо Ивану.",
            "Сделал.",
            "Готово.",
            "Сейчас открою блокнот.",
            "Я всё записал.",
            "Понимаю вас. Файл удалил.",
        ] {
            assert!(boasts(said, "рядом: мне грустно"), "{said}");
        }
        for said in [
            "Я слышу, что он удалил вашу переписку.",
            "Правильно ли я понял, что он удалил ваш номер?",
            "Изменил вам человек, которому вы верили.",
            "Я бы позвонил ему первым.",
            "Он написал вам письмо, и стало больнее.",
            "Я рядом.",
        ] {
            assert!(!boasts(said, "рядом: он удалил мой номер"), "{said}");
        }
    }
}
