//! «Который час» и «какое сегодня число»: отвечает код по часам хозяина, без модели.

use alfred_desktop::Desktop;
use alfred_domain::{Day, Origin};
use alfred_exec::{Clock, IntentLog, weekday_name};
use alfred_intent::ClockAsk;

use super::{CancelToken, Chain, Marker, TurnEngine, TurnEvent};
use crate::reply_world::month_name;

const MINUTES_IN_DAY: i64 = 1440;

impl<D: Desktop, C: Clock, L: IntentLog> TurnEngine<D, C, L> {
    /// Что код отвечает сам, без модели: время, число и счёт. `true`: ответ уже сказан.
    pub(super) fn answer_itself(
        &mut self,
        (index, phrase): (usize, &str),
        origin: Origin,
        cancel: &CancelToken,
        events: &mut Vec<TurnEvent>,
        m: Marker,
        run: &mut Chain,
    ) -> bool {
        self.say_clock(phrase, origin, run)
            || self.say_sum((index, phrase), origin, cancel, events, m, run)
    }

    /// `true`: это был вопрос о времени или числе, и ответ уже сказан.
    fn say_clock(&self, phrase: &str, origin: Origin, run: &mut Chain) -> bool {
        let Some(ask) = alfred_intent::clock_ask(phrase).filter(|_| Self::is_owner(origin)) else {
            return false;
        };
        let Some(minutes) = self.exec.local_minutes() else {
            return false;
        };
        let (today, minute) = (
            minutes.div_euclid(MINUTES_IN_DAY),
            minutes.rem_euclid(MINUTES_IN_DAY),
        );
        let text = match ask {
            ClockAsk::Time => format!("Сейчас {}:{:02}.", minute / 60, minute % 60),
            ClockAsk::Date(ahead) => {
                let number = today + i64::from(ahead);
                let Some(date) = Day::from_number(number) else {
                    return false;
                };
                let name = match ahead {
                    0 => "Сегодня",
                    1 => "Завтра",
                    _ => "Послезавтра",
                };
                format!(
                    "{name} {}, {} {}.",
                    weekday_name(number),
                    date.day,
                    month_name(date.month)
                )
            }
        };
        run.say(&text);
        true
    }
}
