//! Первое знакомство на живом микрофоне: один раз, до начала обычной работы.

use std::path::Path;
use std::sync::mpsc::sync_channel;
use std::time::Duration;

use alfred_desktop::Desktop;
use alfred_ear::{Ear, Recognizer};
use alfred_fuzzy::Hotwords;
use alfred_turn::{Clock, IntentLog, Probe, TurnEngine};
use alfred_voice::Tts;
use alfred_voice_records::{FIRST_PHRASES, FirstPhrases, Outcome};

use super::MIC_QUEUE;
use super::watch::open_mic;
use crate::speech::face::Face;
use crate::speech::first::{First, same_words};
use crate::speech::hearing::HOME;

/// Сколько ждать начала фразы.
const PATIENCE: Duration = Duration::from_secs(15);

/// Попросить прочитать фразы, если этого ещё не было. Любой сбой: обычная работа без знакомства.
pub(super) fn meet<R: Recognizer, T: Tts, D: Desktop, C: Clock, L: IntentLog>(
    data: &Path,
    ear: &mut Ear<R>,
    tts: &mut T,
    engine: &mut TurnEngine<D, C, L>,
    face: Option<&Face>,
) -> FirstPhrases {
    let store = FirstPhrases::new(&data.join(HOME));
    // Поднятый после падения Альфред нужен хозяину сразу, а не для знакомства.
    if !store.is_due() || std::env::var_os(crate::app::guard::RAISED).is_some() {
        return store;
    }
    let (tx, mic) = sync_channel(MIC_QUEUE);
    // Без микрофона знакомиться не с кем: о нём скажет обычный запуск.
    let Ok(_open) = open_mic(&tx) else {
        return store;
    };
    let mut hot = Hotwords::new();
    engine.fill_hotwords(&mut hot);
    let mut understood = |asked: &str, heard: &str| {
        let heard = hot.correct(heard).text;
        // Понял, если слова те же или дело вышло то же самое («ютуб» и «youtube»).
        same_words(asked, &heard)
            || matches!(engine.probe(asked), known @ Probe::Known { kind: Some(_), .. }
                if known == engine.probe(&heard))
    };
    let show = |phrase: &str| {
        eprintln!("прочитайте вслух: {phrase}");
        if let Some(f) = face {
            f.hold(phrase);
        }
    };
    let done = First {
        ear,
        mic: &mic,
        tts,
        show: face.is_some().then_some(&show as &dyn Fn(&str)),
        understood: &mut understood,
        store: &store,
        patience: PATIENCE,
    }
    .run();
    match done {
        Ok(Outcome::Done(n)) => eprintln!(
            "первое знакомство: понял {n} из {}, записи в {}",
            FIRST_PHRASES.len(),
            store.dir().display()
        ),
        Ok(Outcome::Skipped | Outcome::Later) => {}
        Err(e) => eprintln!("первое знакомство не записалось: {}", e.kind()),
    }
    store
}
