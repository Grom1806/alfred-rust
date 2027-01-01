//! Окно звонка: вместе со звуком хозяин видит, что звенит, а «Стоп» в окне гасит звук. Вышло время в
//! своём окне, и звенит так же.

use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use alfred_domain::ALARM;
use alfred_run::{Ring, RingNews, RingWhat};
use alfred_tasks::{SystemWall, WallClock as _};

use super::Panes;
use super::line::{self, Said};
use super::process::Post;
use super::room::Order;
use crate::hands::tasks::{TIMER_TEXT, local_minute};

/// С этого начинаются слова звонка, когда время вышло в своём окне; дальше имя таймера.
const OWN: &str = "Таймер: ";

/// Звонок со стороны окон.
#[derive(Default)]
pub(super) struct Bell(OnceLock<(Ring, fn() -> bool)>);

impl Bell {
    /// Хозяин отозвался в окне, или в своём окне вышло время.
    pub(super) fn learn(&self, said: &Said) {
        let Some((ring, _)) = self.0.get() else {
            return;
        };
        match said {
            Said::Heard => {
                ring.hush();
            }
            Said::Rang(name) => ring.start(RingWhat::Timer, &format!("{OWN}{name}")),
            _ => {}
        }
    }

    /// Перед хозяином что-то на весь экран: окно подождёт, а звук он слышит и так.
    pub(super) fn is_in_the_way(&self) -> bool {
        self.0.get().is_some_and(|(_, is_full)| is_full())
    }
}

/// Что показать о звонке. Текст писал хозяин, поэтому `Debug` нет.
#[derive(Clone)]
pub(super) struct Card {
    pub(super) what: RingWhat,
    /// Который был час: «8:00».
    pub(super) at: String,
    /// О чём, если сказано.
    pub(super) text: String,
    /// Отзвенело без ответа.
    pub(super) missed: bool,
    /// Время вышло в своём окне: оно и выйдет вперёд, а карточка нужна, только если его закрыли.
    pub(super) here: bool,
}

impl Card {
    pub(super) fn new(what: RingWhat, text: &str, minute: i64) -> Self {
        let own = text.strip_prefix(OWN);
        // Что это будильник или таймер, окно говорит и само.
        let (name, rest) = text.split_once(':').unwrap_or((text, ""));
        let about = if name.trim().to_lowercase() == ALARM.to_lowercase() {
            rest
        } else if text == TIMER_TEXT {
            ""
        } else {
            own.unwrap_or(text)
        };
        Self {
            what,
            at: format!("{}:{:02}", minute / 60, minute % 60),
            text: about.trim().to_owned(),
            missed: false,
            here: own.is_some(),
        }
    }
}

impl Panes {
    /// Показывать звонок окном. `is_full`: перед хозяином игра или фильм на весь экран, и поверх них
    /// ничего не появляется.
    pub(crate) fn ringing(&self, ring: &Ring, is_full: fn() -> bool) {
        // Второй раз не зовут, а позвали бы, остался бы первый звонок.
        let _ = self.heard.bell.0.set((ring.clone(), is_full));
        // Звонок живёт дольше окон и держать их открытыми не должен.
        let door = Arc::downgrade(&self.door);
        let last: Mutex<Option<Card>> = Mutex::default();
        ring.said(move |news| {
            let mut last = last.lock().unwrap_or_else(PoisonError::into_inner);
            match news {
                RingNews::Started { what, text } => {
                    let minute = local_minute(SystemWall.now());
                    *last = Some(Card::new(*what, text, minute));
                }
                RingNews::Hushed => *last = None,
                RingNews::Missed => {
                    if let Some(card) = &mut *last {
                        card.missed = true;
                    }
                }
            }
            let line = last.as_ref().map(line::ring);
            if let Some(door) = door.upgrade() {
                let _ = door.0.send(Post::Do(Order::Ring(line)));
            }
        });
    }
}
