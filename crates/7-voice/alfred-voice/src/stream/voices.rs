//! Голоса по старшинству: отказавший уступает следующему и отдыхает, последним говорит сам
//! компьютер.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::config::VoiceConfig;
use super::local::LocalVoice;
use crate::VoiceError;

/// Нет связи: столько голос не спрашивают вовсе. Иначе без сети каждая фраза ответа держала бы
/// Альфреда до предела соединения.
const DOWN: Duration = Duration::from_secs(10);
/// Сервис занят или сбоит: столько говорят другие.
const BUSY: Duration = Duration::from_mins(1);
/// Речь сорвалась у самого сервиса: скоро это не изменится. Если других голосов нет, спрашивают
/// и его.
const REFUSED: Duration = Duration::from_mins(30);
/// Ключ, счёт, имя модели или второй срыв подряд: до завтра не изменится. Новый ключ хозяина отдых
/// снимает сразу.
const UNPAID: Duration = Duration::from_hours(24);

#[derive(Debug, Clone, Copy)]
struct Rest {
    until: Instant,
    lasts: Duration,
}

impl Rest {
    /// С сервисом нет связи.
    fn is_down(self) -> bool {
        self.lasts == DOWN
    }
}

#[derive(Debug)]
struct Voice {
    config: VoiceConfig,
    rest: Mutex<Option<Rest>>,
}

impl Voice {
    fn rest(&self) -> Option<Rest> {
        self.last_rest().filter(|r| r.until > Instant::now())
    }

    /// Отдых, после которого голос ещё ни разу не зазвучал.
    fn last_rest(&self) -> Option<Rest> {
        *self.rest.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn set(&self, rest: Option<Rest>) {
        *self.rest.lock().unwrap_or_else(PoisonError::into_inner) = rest;
    }
}

/// Все голоса.
#[derive(Debug)]
pub(super) struct Voices {
    /// Сервисы, первый старший.
    services: Vec<Voice>,
    pub(super) computer: Option<Arc<dyn LocalVoice>>,
}

impl Voices {
    pub(super) fn new(list: Vec<VoiceConfig>, computer: Option<Arc<dyn LocalVoice>>) -> Self {
        let rested = |config| Voice {
            config,
            rest: Mutex::new(None),
        };
        Self {
            services: list.into_iter().map(rested).collect(),
            computer,
        }
    }

    pub(super) fn get(&self, index: usize) -> Option<&VoiceConfig> {
        self.services.get(index).map(|v| &v.config)
    }

    /// Голос компьютера, если он есть. Пока сервисы отвечают, его не ищут.
    pub(super) fn local(&self) -> Option<&dyn LocalVoice> {
        self.computer.as_deref().filter(|c| c.exists())
    }

    /// Чей звук брать с диска: первый, кому сервис не отказал. Пропавшая сеть диску не помеха.
    /// Отказали все, а компьютер говорит сам: два голоса вперемешку не звучат.
    pub(super) fn usual(&self) -> Option<usize> {
        let is_refused = |v: &Voice| v.rest().is_some_and(|r| !r.is_down());
        let usual = self.services.iter().position(|v| !is_refused(v));
        usual.or_else(|| self.local().is_none().then_some(0))
    }

    /// Кого спрашивать: сначала готовые, за ними отказавшие. Скажет и сам компьютер: отказавших не
    /// спрашивают, фраза ждала бы их зря.
    pub(super) fn order(&self) -> Vec<usize> {
        let (mut ready, mut refused) = (Vec::new(), Vec::new());
        for (i, voice) in self.services.iter().enumerate() {
            match voice.rest() {
                None => ready.push(i),
                Some(rest) if !rest.is_down() => refused.push(i),
                Some(_) => {}
            }
        }
        if !refused.is_empty() && self.local().is_none() {
            ready.append(&mut refused);
        }
        ready
    }

    /// Связи не дождались ни с одним.
    pub(super) fn all_down(&self) {
        let why = VoiceError::Transport("сервер голоса не отвечает".into());
        for index in self.order() {
            self.failed(index, &why);
        }
    }

    /// Голос не ответил или отказал.
    pub(super) fn failed(&self, index: usize, why: &VoiceError) {
        let Some(voice) = self.services.get(index) else {
            return;
        };
        let lasts = match why {
            VoiceError::Transport(_) => DOWN,
            VoiceError::Status(408 | 429 | 500..) => BUSY,
            VoiceError::Status(400..) => UNPAID,
            VoiceError::Status(_) | VoiceError::Rejected(_) => {
                let is_again = voice.last_rest().is_some_and(|r| r.lasts >= REFUSED);
                if is_again { UNPAID } else { REFUSED }
            }
        };
        voice.set(Some(Rest {
            until: Instant::now() + lasts,
            lasts,
        }));
    }

    /// Голос зазвучал.
    pub(super) fn spoke(&self, index: usize) {
        if let Some(voice) = self.services.get(index) {
            voice.set(None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::config::Secret;
    use super::*;

    #[test]
    fn a_refused_voice_goes_last_and_a_lost_one_is_not_asked() {
        let key = Secret::new("k");
        let fish = || VoiceConfig::fish("", key.clone());
        let list = vec![fish(), fish(), VoiceConfig::eleven("v", key.clone())];
        let voices = Voices::new(list, None);
        voices.failed(0, &VoiceError::Status(402));
        assert_eq!(voices.order(), [1, 2, 0]);
        voices.failed(1, &VoiceError::Transport("нет сети".into()));
        assert_eq!(voices.order(), [2, 0]);
        assert_eq!(voices.usual(), Some(1), "пропала сеть, а звук на диске");
        voices.spoke(0);
        assert_eq!(voices.order(), [0, 2]);
    }

    #[test]
    fn a_voice_that_breaks_twice_in_a_row_rests_till_tomorrow() {
        let voices = Voices::new(vec![VoiceConfig::eleven("v", Secret::new("k"))], None);
        let lasts = |why| {
            voices.failed(0, &why);
            voices.services[0].last_rest().map(|r| r.lasts)
        };
        let broken = || VoiceError::Rejected("сервер вернул ошибку".into());
        assert_eq!(lasts(broken()), Some(REFUSED));
        assert_eq!(lasts(broken()), Some(UNPAID));
        voices.spoke(0);
        assert_eq!(lasts(VoiceError::Status(429)), Some(BUSY));
        assert_eq!(lasts(broken()), Some(REFUSED), "занятость не отказ");
    }
}
