//! Звонок будильника и таймера: чьему тексту он положен и кто им звенит.

use std::sync::{Arc, OnceLock};

use alfred_domain::ALARM;

use crate::hands::tasks::TIMER_TEXT;

/// Что звенит.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BellKind {
    /// Будильник.
    Alarm,
    /// Таймер.
    Timer,
}

/// Звонок. Без него будильник и таймер один раз говорятся голосом.
pub(crate) trait Bell: Send + Sync {
    /// Зазвенеть.
    fn ring(&self, what: BellKind, text: &str);
    /// Смолкнуть и назвать, что звенело. `None`: было тихо.
    fn hush(&self) -> Option<String>;
}

/// Место для звонка: он появляется вместе с голосом.
pub(crate) type Bells = Arc<OnceLock<Box<dyn Bell>>>;

/// Положен ли тексту звонок. Обычное «напомни» говорится голосом.
pub(super) fn bell_for(text: &str) -> Option<BellKind> {
    let text = text.trim();
    if text.trim_end_matches('.') == TIMER_TEXT.trim_end_matches('.') {
        return Some(BellKind::Timer);
    }
    // Дальше может идти дело: «Будильник: таблетки», «Пора вставать, самолёт в девять».
    let (low, name) = (text.to_lowercase(), ALARM.to_lowercase());
    let alarm = [&name, "пора вставать"].iter().any(|name| {
        let rest = low.strip_prefix(name);
        rest.is_some_and(|rest| rest.is_empty() || rest.starts_with([':', ',', '.', '!']))
    });
    alarm.then_some(BellKind::Alarm)
}

#[cfg(feature = "voice")]
impl Bell for alfred_run::Ring {
    fn ring(&self, what: BellKind, text: &str) {
        let what = match what {
            BellKind::Alarm => alfred_run::RingWhat::Alarm,
            BellKind::Timer => alfred_run::RingWhat::Timer,
        };
        self.start(what, text);
    }

    fn hush(&self) -> Option<String> {
        self.quiet().map(|(_, text)| text.into())
    }
}

/// Звонок для проверок: помнит, что звенит.
#[cfg(test)]
#[derive(Clone, Default)]
pub(crate) struct FakeBell(pub(crate) Arc<std::sync::Mutex<Option<String>>>);

#[cfg(test)]
impl Bell for FakeBell {
    fn ring(&self, what: BellKind, text: &str) {
        *self.0.lock().unwrap() = Some(format!("{what:?} {text}"));
    }

    fn hush(&self) -> Option<String> {
        self.0.lock().unwrap().take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_alarms_and_timers_ring() {
        for alarm in [
            "Пора вставать!",
            "Будильник",
            "будильник: таблетки",
            "Пора вставать, самолёт",
        ] {
            assert_eq!(bell_for(alarm), Some(BellKind::Alarm), "{alarm}");
        }
        assert_eq!(bell_for(TIMER_TEXT), Some(BellKind::Timer));
        for quiet in ["Будильник купить", "позвонить маме", "Пора вставать и идти"]
        {
            assert_eq!(bell_for(quiet), None, "{quiet}");
        }
    }
}
