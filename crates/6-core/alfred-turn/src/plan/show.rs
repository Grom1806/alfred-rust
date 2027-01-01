//! Рассказ с живой картиной: вместо дел слова и линии.
//!
//! Рассказывает второй мозг, рук у него нет: исполнителя в [`TurnEngine::run_show`] не бывает, и
//! что бы он ни написал, на компьютере хозяина ничего не изменится. Обычный мозг может только
//! попросить его строкой `show` ([`Rounds::take_show`]).

use alfred_desktop::Desktop;
use alfred_domain::{Stage, TurnEvent};
use alfred_exec::{CancelToken, Clock, IntentLog};
use alfred_plan::{LineSplitter, ShowLine, ShowReader};

use super::claims::claims_deed;
use super::spoken::worth_telling;
use super::{Rounds, Run};
use crate::TurnEngine;
use crate::marks::Marker;

/// Просьба обычного мозга рассказать.
#[derive(Debug, Default)]
pub(super) struct Asked {
    /// Рассказчик есть: строка `show` своя, а не лишняя.
    allowed: bool,
    about: Option<Box<str>>,
}

impl Rounds {
    /// Дело, в котором мозг может отдать слово рассказчику.
    #[must_use]
    pub fn with_show() -> Self {
        let mut rounds = Self::default();
        rounds.show.allowed = true;
        rounds
    }

    /// Забрать вопрос, на который мозг попросил ответить рассказом.
    pub fn take_show(&mut self) -> Option<Box<str>> {
        self.show.about.take()
    }
}

impl Run<'_> {
    pub(super) fn may_show(&self) -> bool {
        self.rounds.as_ref().is_some_and(|r| r.show.allowed)
    }

    pub(super) fn wants_show(&self) -> bool {
        self.rounds.as_ref().is_some_and(|r| r.show.about.is_some())
    }

    /// Мозг попросил рассказать: `done` он может и не дописать.
    pub(super) fn ask_show(&mut self, about: Box<str>) {
        if let Some(r) = self.rounds.as_mut() {
            r.answered();
            r.show.about = Some(about);
        }
        self.finished = true;
    }
}

/// На что рассказывают.
#[derive(Debug, Clone, Copy)]
pub struct ShowTask<'a> {
    /// Слова хозяина.
    pub asked: &'a str,
    /// Просьбу уже исполнил обычный мозг, осталось рассказать.
    pub handed: bool,
}

/// Что вышло из рассказа.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShowReply {
    /// Сказанное хозяину.
    pub text: String,
    /// События хода для журнала.
    pub events: Vec<TurnEvent>,
    /// Рассказа нет: просьбу надо исполнить, это дело обычного мозга.
    pub act: bool,
}

/// Рассказ, который ещё читается.
struct Telling<'a> {
    task: ShowTask<'a>,
    reader: ShowReader,
    text: String,
    /// Нарисованное до первой фразы: картине нужен звук, к которому она привязана.
    early: Vec<Box<str>>,
    act: bool,
    tell: &'a mut dyn FnMut(ShowLine<'_>),
}

impl Telling<'_> {
    fn line(&mut self, line: &str) {
        if self.act {
            return;
        }
        match self.reader.line(line) {
            Some(ShowLine::Say(text)) => {
                let first = self.text.is_empty() && !self.task.handed;
                if claims_deed(text, self.task.asked, first) {
                    // Начал с дела, которого сделать не может: значит, просили не рассказать.
                    self.act = first;
                    return;
                }
                let Some(text) = worth_telling(text, self.task.asked) else {
                    return;
                };
                if !self.text.is_empty() {
                    self.text.push(' ');
                }
                self.text.push_str(&text);
                (self.tell)(ShowLine::Say(&text));
                for line in self.early.drain(..) {
                    (self.tell)(ShowLine::Draw(&line));
                }
            }
            Some(ShowLine::Draw(line)) if self.text.is_empty() => self.early.push(line.into()),
            Some(ShowLine::Draw(line)) => (self.tell)(ShowLine::Draw(line)),
            Some(ShowLine::Act) => self.act = true,
            None => {}
        }
    }
}

impl<D: Desktop, C: Clock, L: IntentLog> TurnEngine<D, C, L> {
    /// Прочитать рассказ по кускам ответа мозга: каждая строка уходит в `tell`, как дописана.
    pub fn run_show<I, S>(
        &mut self,
        chunks: I,
        task: ShowTask<'_>,
        cancel: &CancelToken,
        tell: &mut dyn FnMut(ShowLine<'_>),
    ) -> ShowReply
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
        let mut show = Telling {
            task,
            reader: ShowReader::new(task.asked),
            text: String::new(),
            early: Vec::new(),
            act: false,
            tell,
        };
        let mut splitter = LineSplitter::new();
        let mut lines: Vec<Box<str>> = Vec::new();
        let mut first = true;
        for chunk in chunks {
            if std::mem::take(&mut first) {
                m.mark(self.exec.clock().now(), Stage::BrainFirstToken, &mut events);
            }
            splitter.push(chunk.as_ref(), &mut lines);
            lines.drain(..).for_each(|line| show.line(&line));
            if show.act || cancel.is_cancelled() {
                break;
            }
        }
        if !show.act && !cancel.is_cancelled() {
            splitter.finish(&mut lines);
            lines.drain(..).for_each(|line| show.line(&line));
        }
        m.mark(self.exec.clock().now(), Stage::EndLine, &mut events);
        m.mark(self.exec.clock().now(), Stage::Finished, &mut events);
        events.push(TurnEvent::Finished { turn });
        ShowReply {
            // Мозг промолчал: пусть ответит другой, тишина хозяину ничего не скажет.
            act: show.act || show.text.is_empty() && !cancel.is_cancelled(),
            text: show.text,
            events,
        }
    }
}
