//! «Что мы делали вчера», «итоги дня», «на чём я остановился»: коротко, вслух и без мозга. Что
//! было, помнит память просьб ([`MemoryHands::past`]), оборванное дело помнит точка продолжения.
//!
//! [`MemoryHands::past`]: alfred_exec::MemoryHands::past

use std::fmt::Write as _;

use alfred_desktop::Desktop;
use alfred_domain::TurnEvent;
use alfred_exec::{Clock, IntentLog, Past, PastDeed};

use crate::engine::TurnEngine;
use crate::input::{TurnInput, TurnReply};
use crate::reply_world::plural;

/// Длиннее оборванная просьба вслух не читается, знаков.
const SAID_CHARS: usize = 70;

impl<D: Desktop, C: Clock, L: IntentLog> TurnEngine<D, C, L> {
    /// Спрашивает ли хозяин о прошедшем. Такой вопрос оборванного дела не закрывает: после него
    /// говорят «продолжи».
    pub(crate) fn past_asked(&self, input: TurnInput<'_>) -> Option<Past> {
        let memory = self.exec.memory()?;
        input
            .origin
            .speaks_for_owner()
            .then(|| memory.past(input.text))?
    }

    /// Ответ о прошедшем.
    pub(crate) fn past_told(&mut self, past: &Past) -> TurnReply {
        let left = self
            .unfinished()
            .filter(|_| past.left_off && past.till_now)
            .map(|request| {
                // Память просьб с паролем не хранит, а точка продолжения хранит просьбу как есть.
                if alfred_memory::is_sensitive(&request) {
                    return "Вы остановились на просьбе, где есть пароль или код, вслух её не читаю. Она не закончена. Скажите «продолжи», и я доделаю.".to_owned();
                }
                let mut said: String = request.chars().take(SAID_CHARS).collect();
                if said.len() < request.len() {
                    said.push('…');
                }
                format!("Вы остановились на просьбе «{said}», она не закончена. Скажите «продолжи», и я доделаю.")
            });
        let turn = self.ids.turn();
        TurnReply {
            text: left.unwrap_or_else(|| told(past)),
            events: vec![
                TurnEvent::Started { turn, chars: 0 },
                TurnEvent::Finished { turn },
            ],
            tail: None,
            needs_brain: false,
            pending_consent: None,
            page: None,
        }
    }
}

fn quoted(deed: &PastDeed) -> String {
    let end = if deed.failed {
        " (не вышло)"
    } else {
        ""
    };
    format!("«{}»{end}", deed.said)
}

/// Прошедшее словами.
fn told(past: &Past) -> String {
    let when = if past.when.is_empty() {
        "За последний месяц"
    } else {
        &past.when
    };
    let mut text: String = when.chars().take(1).flat_map(char::to_uppercase).collect();
    text.extend(when.chars().skip(1));
    let Some(last) = past.deeds.last() else {
        text.push_str(
            " ваших дел у меня не записано. Мелочи вроде громкости и то, что вы делали сами, я не записываю.",
        );
        return text;
    };
    if past.left_off {
        return format!("Последнее дело было {}: {}.", last.when, quoted(last));
    }
    let _ = write!(
        text,
        " у меня {} {} {}",
        plural(past.total, "записана", "записано", "записано"),
        past.total,
        plural(past.total, "ваша просьба", "ваши просьбы", "ваших просьб")
    );
    if let Some((from, to)) = &past.hours {
        let _ = if from == to {
            write!(text, ", в {from}")
        } else {
            write!(text, ", с {from} до {to}")
        };
    }
    text.push_str(if past.total > past.deeds.len() {
        ". Главные: "
    } else {
        ": "
    });
    // За один день часы уже названы, за неделю важен день.
    let deeds: Vec<String> = past
        .deeds
        .iter()
        .map(|d| match past.hours {
            Some(_) => quoted(d),
            None => format!("{} {}", d.when, quoted(d)),
        })
        .collect();
    text.push_str(&deeds.join(", "));
    text.push('.');
    text
}
