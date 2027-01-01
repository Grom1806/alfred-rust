//! Строка таблицы «помнить обо мне в каждом разговоре»: какими словами хозяин её меняет.
//!
//! Включено: мозг в начале разговора узнаёт о хозяине главное, и здоровье тоже. Это уходит модели,
//! поэтому решает хозяин.

use alfred_desktop::Desktop;
use alfred_domain::{Guard, Safety, Stand};
use alfred_exec::{Clock, IntentLog};

use crate::engine::TurnEngine;

/// Без этих слов фраза не о листке.
const NAMED: &[&str] = &["обо", "мне", "каждом", "разговоре"];
const VERBS: &[&str] = &["помни", "помнить", "память"];
const OFF: &[&str] = &["не", "перестань", "хватит", "выключи", "отключи"];
const EXTRA: &[&str] = &["включи", "снова", "опять", "больше", "теперь", "пожалуйста"];

/// «Не помни обо мне в каждом разговоре». Незнакомое слово или вопрос значат другую просьбу.
pub(crate) fn choice(words: &[String], asks: bool) -> Option<Stand> {
    let has = |list: &[&str]| words.iter().any(|w| list.contains(&w.as_str()));
    let known = |w: &String| {
        w == "в"
            || [NAMED, VERBS, OFF, EXTRA]
                .iter()
                .any(|l| l.contains(&w.as_str()))
    };
    let named = NAMED.iter().all(|n| words.iter().any(|w| w == n));
    if asks || !named || !has(VERBS) || !words.iter().all(known) {
        return None;
    }
    Some(if has(OFF) { Stand::Closed } else { Stand::Own })
}

/// Возврат обычной таблицы оставляет выбор хозяина о листке. Строгая закрывает и его.
pub(crate) fn kept(new: Safety, old: Safety) -> Safety {
    if new == Safety::STANDARD {
        new.with(Guard::About, old.of(Guard::About))
    } else {
        new
    }
}

/// Ответ на перемену.
pub(crate) const fn changed(stand: Stand) -> &'static str {
    match stand {
        Stand::Own => {
            "Хорошо. Главное о вас, и здоровье тоже, буду помнить в каждом разговоре. \
Для этого оно уходит модели."
        }
        Stand::Ask | Stand::Closed => {
            "Хорошо. Больше не рассказываю модели о вас в начале каждого разговора. \
Запомненное остаётся и пойдёт в дело, только когда просьба прямо о нём."
        }
    }
}

/// Строка для ответа на «какая у тебя защита».
pub(crate) fn tell(table: Safety) -> &'static str {
    match table.of(Guard::About) {
        Stand::Own => "Главное о вас помню в каждом разговоре.",
        Stand::Ask | Stand::Closed => "О вас в каждом разговоре модели не рассказываю.",
    }
}

impl<D: Desktop, C: Clock, L: IntentLog> TurnEngine<D, C, L> {
    /// Передать выбор памяти: листок для мозга собирает она.
    pub(crate) fn share_about(&mut self) {
        let on = self.policy_mut().safety().of(Guard::About) == Stand::Own;
        if let Some(memory) = self.exec.memory() {
            memory.keep_in_mind(on);
        }
    }
}
