//! Провожатый окна: кто узнаёт, что окно сейчас поедет, и говорит, когда готов ехать с ним.

use std::fmt;
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::Duration;

/// Окно, которое сейчас поедет. Края в точках всех экранов: левый, верхний, правый, нижний, без
/// невидимых полей рамки.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Carried {
    /// Дескриптор окна.
    pub window: u64,
    /// Где оно стоит.
    pub from: [i32; 4],
    /// Где встанет.
    pub to: [i32; 4],
}

/// Слово провожатого об окне, которое стоит и ждёт его.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grip {
    /// Держит окно: руки везут его плавно.
    Held,
    /// Не поедет: окно переставляется сразу.
    Free,
    /// Хозяин сказал «стоп»: окно остаётся, где стояло.
    Stay,
}

/// Кого позвать перед переносом окна.
///
/// Ответ `None`: провожать некому, и окно переставляется сразу. Иначе оно стоит и ждёт слова из
/// канала; закрытый канал значит то же, что [`Grip::Free`].
#[derive(Clone)]
pub struct Escort(Arc<dyn Fn(Carried) -> Option<Receiver<Grip>> + Send + Sync>);

impl Escort {
    /// Звать `call`. Она вызывается в потоке, который двигает окно, и сама его не держит: ждут
    /// только слова из канала, и недолго.
    pub fn new(call: impl Fn(Carried) -> Option<Receiver<Grip>> + Send + Sync + 'static) -> Self {
        Self(Arc::new(call))
    }

    /// Позвать и дождаться, пока он возьмётся за окно. Дольше `within` ждать нельзя: хозяин просил
    /// перенести окно, а не показать это красиво.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn holds(&self, carried: Carried, within: Duration) -> Grip {
        (self.0)(carried)
            .and_then(|word| word.recv_timeout(within).ok())
            .unwrap_or(Grip::Free)
    }
}

impl fmt::Debug for Escort {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Escort")
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use std::sync::Mutex;
    use std::sync::mpsc::sync_channel;
    use std::time::Instant;

    /// Провожатый, за которого говорит проверка.
    fn escort(word: Receiver<Grip>) -> Escort {
        let word = Mutex::new(Some(word));
        Escort::new(move |_| word.lock().unwrap().take())
    }

    #[test]
    fn a_window_waits_for_its_escort_only_while_he_may_still_come() {
        const BRIEF: Duration = Duration::from_millis(30);
        const LONG: Duration = Duration::from_secs(20);
        let carried = Carried {
            window: 5,
            from: [0, 0, 800, 600],
            to: [800, 0, 1600, 600],
        };
        let begun = Instant::now();
        for said in [Grip::Held, Grip::Free, Grip::Stay] {
            let (says, word) = sync_channel(1);
            says.send(said).unwrap();
            assert_eq!(escort(word).holds(carried, LONG), said);
        }
        // Ушёл, не сказав ни слова, и не приходил вовсе.
        let (says, word) = sync_channel(1);
        drop(says);
        assert_eq!(escort(word).holds(carried, LONG), Grip::Free);
        assert_eq!(Escort::new(|_| None).holds(carried, LONG), Grip::Free);
        // Молчит: окно стоит весь срок, но не дольше.
        let (_says, word) = sync_channel(1);
        assert_eq!(escort(word).holds(carried, BRIEF), Grip::Free);
        assert!((BRIEF..LONG).contains(&begun.elapsed()));
    }
}
