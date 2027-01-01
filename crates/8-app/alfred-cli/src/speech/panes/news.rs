//! Что окна рассказали: кому из ждущих это отдать, что оставить в очереди и какие окна сейчас
//! открыты.

use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, SendError, Sender, channel};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use alfred_turn::NoSound;

use super::line::{Did, Inside, Pane};
use super::own::Owns;
use super::ring::Bell;
use super::room::Room;

/// Что случилось в окнах.
#[derive(Debug, PartialEq)]
pub(crate) enum Pressed {
    /// Вставить код из письма с этим номером. Карточка уже уходит сама.
    Code(usize),
    /// Хозяин закрыл карточку, или на ней вышел срок.
    CodeClosed,
    /// Карточка не открылась или упала. Это не ответ: вопрос хозяин ещё слышит голосом.
    CodeLost,
    /// Кнопка своего окна: это слова хозяина, как если бы он сказал их вслух.
    Ask(String),
    /// В своём окне вышло время таймера с этим именем.
    Rang(String),
    /// Заиграла эта запись, звук уже слышен.
    Playing {
        title: String,
        author: String,
        section: String,
        /// Ноль, пока длина неизвестна.
        secs: f64,
    },
    Paused,
    /// Записи кончились.
    Ended,
    /// Такого в плеере нет.
    NothingFound(String),
    /// Просили играть, а звука нет.
    NoSound(NoSound),
    /// Плеер подкручен, а `false`: отметить нечего.
    Turned(bool),
    Opened(Pane),
    Closed(Pane),
    /// Вид окна сменился.
    Dressed(Pane),
    /// Чего в описании своего окна не понято.
    Skipped {
        name: String,
        parts: Vec<String>,
    },
    /// Что в своём окне сейчас.
    Inside {
        name: String,
        blocks: Inside,
    },
    /// Дела в окне кончились.
    Did(Did),
    /// Хозяин вошёл в это окно, а `None`: вышел.
    Front(Option<Pane>),
    /// Что видно в плеере.
    Listed(Inside),
    /// Не вышло с этим окном, а без окна со всеми сразу. Фразу можно сказать хозяину.
    Failed(Option<Pane>, &'static str),
}

impl Pressed {
    pub(super) const fn is_about_code(&self) -> bool {
        matches!(self, Self::Code(_) | Self::CodeClosed | Self::CodeLost)
    }

    /// Ответ ли это тому, кто просил об этом окне; без окна просили закрыть все.
    fn is_about(&self, waited: Option<&Pane>) -> bool {
        let Some(waited) = waited else {
            return matches!(self, Self::Closed(_));
        };
        match self {
            Self::Opened(pane)
            | Self::Closed(pane)
            | Self::Dressed(pane)
            | Self::Did(Did { pane, .. })
            | Self::Failed(Some(pane), _) => pane.is(waited),
            Self::Playing { .. } | Self::NothingFound(_) | Self::NoSound(_) | Self::Turned(_) => {
                *waited == Pane::Player
            }
            Self::Skipped { name, .. } => Pane::Own(name.clone()).is(waited),
            _ => false,
        }
    }

    /// Нужно только тому, кто просил, или запомнено и так: очередь это не держит, и вслух об этом
    /// не говорят.
    const fn is_quiet(&self) -> bool {
        matches!(
            self,
            Self::Skipped { .. }
                | Self::Inside { .. }
                | Self::Did(_)
                | Self::Front(_)
                | Self::Listed(_)
        )
    }
}

/// Тот, кто ждёт ответа окна: ему и отвечать, а не вслух второй раз.
struct Wait {
    id: u64,
    pane: Option<Pane>,
    tx: Sender<Pressed>,
}

/// Что процесс рассказал и что ещё никто не забрал.
#[derive(Default)]
pub(super) struct News {
    pub(super) pressed: VecDeque<Pressed>,
    /// Карточка с кодом, о которой ждут ответа.
    card: u64,
    waits: Vec<Wait>,
    last_wait: u64,
    pub(super) own: Owns,
}

impl News {
    pub(super) fn add(&mut self, mut pressed: Pressed) {
        self.own.learn(&pressed);
        if let Pressed::Failed(None, why) = pressed
            && !self.waits.is_empty()
        {
            for wait in &self.waits {
                let _ = wait.tx.send(Pressed::Failed(None, why));
            }
            return;
        }
        let mut waits = self.waits.iter();
        if let Some(wait) = waits.find(|wait| pressed.is_about(wait.pane.as_ref())) {
            match wait.tx.send(pressed) {
                Ok(()) => return,
                Err(SendError(back)) => pressed = back,
            }
        }
        if !pressed.is_quiet() {
            self.pressed.push_back(pressed);
        }
    }

    /// Забрать только ответ о коде.
    pub(super) fn take_code(&mut self) -> Option<Pressed> {
        let at = self.pressed.iter().position(Pressed::is_about_code)?;
        self.pressed.remove(at)
    }
}

#[derive(Default)]
pub(super) struct Heard {
    news: Mutex<News>,
    pub(super) bell: Bell,
}

impl Heard {
    pub(super) fn news(&self) -> MutexGuard<'_, News> {
        self.news.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Прежняя карточка больше не нужна. Нажатие на ней могли ещё не забрать, а номера строк у новой
    /// свои: вставился бы не тот код.
    pub(super) fn next_card(&self) -> u64 {
        let mut news = self.news();
        news.pressed.retain(|pressed| !pressed.is_about_code());
        news.card += 1;
        news.card
    }

    pub(super) fn learn(&self, room: &mut Room) {
        let mut news = self.news();
        let is_late = room.card() != news.card;
        for pressed in room.take() {
            if !(is_late && pressed.is_about_code()) {
                news.add(pressed);
            }
        }
    }

    /// Слушать ответы об этом окне, пока о нём просят, но не дольше `within`.
    pub(super) fn hear(&self, pane: Option<Pane>, within: Duration) -> Hearing<'_> {
        let (tx, rx) = channel();
        let mut news = self.news();
        news.last_wait += 1;
        let id = news.last_wait;
        news.waits.push(Wait { id, pane, tx });
        Hearing {
            heard: self,
            id,
            rx,
            until: Instant::now() + within,
        }
    }
}

/// Ответы об одном окне. Кончаются они вместе со сроком.
pub(super) struct Hearing<'h> {
    heard: &'h Heard,
    id: u64,
    rx: Receiver<Pressed>,
    until: Instant,
}

impl Iterator for Hearing<'_> {
    type Item = Pressed;

    fn next(&mut self) -> Option<Pressed> {
        let left = self.until.saturating_duration_since(Instant::now());
        self.rx.recv_timeout(left).ok()
    }
}

impl Drop for Hearing<'_> {
    fn drop(&mut self) {
        let mut news = self.heard.news();
        news.waits.retain(|wait| wait.id != self.id);
        // Просьба уже кончилась, а это было не о ней.
        let rest = self.rx.try_iter().filter(|pressed| !pressed.is_quiet());
        news.pressed.extend(rest);
    }
}
