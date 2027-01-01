//! «Нет, не так, а вот так» после сделанного: откат, исполнение как надо, мозг и границы.

use std::sync::Arc;

use alfred_desktop::FakeDesktop;
use alfred_domain::{Channel, Origin};
use alfred_exec::{FakeFiles, FakeTasks};
use alfred_system::{Kind, SettingValue};
use alfred_turn::{
    CancelToken, FakeSettings, FinalMode, ManualClock, MemoryIntentLog, SystemSettings, TurnConfig,
    TurnEngine, TurnInput, TurnReply,
};

struct Bench {
    e: TurnEngine<FakeDesktop, ManualClock, MemoryIntentLog>,
    settings: Arc<FakeSettings>,
    files: Arc<FakeFiles>,
    tasks: Arc<FakeTasks>,
}

fn bench() -> Bench {
    let settings = Arc::new(FakeSettings::new());
    let files = Arc::new(FakeFiles::with_names(&["отчёт.docx", "смета.xlsx"]));
    let tasks = Arc::new(FakeTasks::new());
    let cfg = TurnConfig {
        final_mode: FinalMode::AllClauses,
        ..TurnConfig::default()
    };
    let e = TurnEngine::new(
        FakeDesktop::new(),
        ManualClock::new(),
        MemoryIntentLog::new(),
        cfg,
    )
    .with_settings(Arc::<FakeSettings>::clone(&settings))
    .with_files(Arc::<FakeFiles>::clone(&files))
    .with_tasks(Arc::<FakeTasks>::clone(&tasks));
    Bench {
        e,
        settings,
        files,
        tasks,
    }
}

impl Bench {
    fn say(&mut self, text: &str) -> TurnReply {
        self.e.handle(
            TurnInput {
                text,
                origin: Origin::Owner {
                    channel: Channel::Voice,
                },
            },
            &CancelToken::new(),
        )
    }

    fn volume(&self) -> Option<SettingValue> {
        self.settings.read(Kind::Volume).ok()
    }
}

#[test]
fn a_correction_replaces_what_was_done() {
    let mut b = bench();
    b.say("поставь таймер на 5 минут");
    b.say("нет, на 10");
    assert_eq!(b.tasks.timers(), [600], "первый таймер снят");

    // Относительная просьба считается от прежнего значения, а не от испорченного.
    b.say("сделай потише");
    b.say("не то, погромче");
    assert_eq!(b.volume(), Some(SettingValue::Percent(60)));

    // Поправка к поправке.
    b.say("громкость на 40");
    b.say("нет, не на 40, а на 30");
    b.say("нет, на 20");
    assert_eq!(b.volume(), Some(SettingValue::Percent(20)));
}

#[test]
fn a_new_request_after_no_keeps_what_was_done() {
    let mut b = bench();
    b.say("громкость на 40");
    let r = b.say("нет, поставь таймер на 5 минут");
    assert!(!r.needs_brain);
    assert_eq!(b.tasks.timers(), [300]);
    assert_eq!(b.volume(), Some(SettingValue::Percent(40)));
}

#[test]
fn bare_not_that_asks_once() {
    let mut b = bench();
    b.say("поставь таймер на 5 минут");
    let r = b.say("нет, не так");
    assert_eq!(r.text, "Что исправить?");
    assert!(!r.needs_brain);
    b.say("на 7 минут");
    assert_eq!(b.tasks.timers(), [420]);
    // Без прошлого дела поправлять нечего: обычный путь.
    assert!(bench().say("нет, не так").needs_brain);
}

#[test]
fn an_unclear_correction_goes_to_the_brain_with_the_previous_task() {
    let mut b = bench();
    b.say("громкость на 40");
    let r = b.say("не так громко");
    assert!(r.needs_brain, "«громко» отдельно значило бы погромче");
    assert_eq!(b.volume(), Some(SettingValue::Percent(40)));
    let Some(to_brain) = b.e.checkpoint_resume("не так громко") else {
        panic!("прошлое дело потеряно");
    };
    assert!(to_brain.request.contains("громкость на 40"));
    assert!(to_brain.screen_block.contains("1 of them"));
    assert_eq!(to_brain.words, "громкость на 40 не так громко");
    // Обычная просьба прошлого дела мозгу не несёт.
    b.say("расскажи про море");
    assert!(b.e.checkpoint_resume("расскажи про море").is_none());
}

/// Мера после «нет»: понятное коду он делает поверх сделанного, а непонятное мозг получает вместе с
/// прошлым делом.
#[test]
fn a_measure_after_no_goes_on_from_what_was_done() {
    let mut b = bench();
    b.say("сделай потише");
    assert!(!b.say("нет, ещё тише").needs_brain);
    assert_eq!(b.volume(), Some(SettingValue::Percent(30)));

    b.say("включи тёмную тему");
    let fix = "хотя нет оставь как есть просто убавь немного яркость";
    assert!(b.say(fix).needs_brain);
    let to_brain = b.e.checkpoint_resume(fix).map(|r| r.request);
    assert!(to_brain.is_some_and(|r| r.contains("«включи тёмную тему»")));
}

/// Защита та же, что у просьбы с нуля; новую цель в прошлое удаление код не подставляет.
#[test]
fn a_correction_deletes_only_when_it_says_so() {
    let deleted = |b: &Bench| {
        b.files
            .calls()
            .iter()
            .filter(|c| c.starts_with("delete"))
            .count()
    };
    let mut plain = bench();
    let from_scratch = plain.say("удали файл смета").pending_consent.is_some();
    let mut b = bench();
    b.say("создай папку архив");
    let corrected = b.say("не так, удали файл смета");
    assert_eq!(corrected.pending_consent.is_some(), from_scratch);
    assert_eq!(deleted(&b), deleted(&plain));

    let mut b = bench();
    b.say("удали файл отчёт");
    let before = deleted(&b);
    assert!(b.say("нет, файл смета").needs_brain);
    assert_eq!(deleted(&b), before);
}

/// Новая просьба, похожая на поправку, прежнее дело не трогает.
#[test]
fn an_unrelated_request_takes_nothing_back() {
    let undone = |b: &Bench| b.files.calls().iter().any(|c| c.starts_with("undo"));
    for t in [
        "открой блокнот, а не хром",
        "поставь таймер на 5 минут, а не на 10",
    ] {
        let mut b = bench();
        b.say("создай папку архив");
        b.say(t);
        assert!(!undone(&b), "{t}");
    }
    let mut b = bench();
    b.say("создай папку архив");
    b.say("ой, создай папку фото");
    assert!(!undone(&b));

    b.say("напомни в 5 купить хлеб");
    b.say("ой, напомни в 7 позвонить маме");
    assert_eq!(b.tasks.reminders_at().len(), 2);
    b.say("громкость на 40");
    b.say("лучше сделай яркость 30");
    b.say("громкость на 40");
    b.say("сделай яркость 30, а не 40");
    assert_eq!(b.volume(), Some(SettingValue::Percent(40)));
}

#[test]
fn take_it_back_undoes_only_the_last_task() {
    for t in [
        "не так, верни как было",
        "неправильно, отмени",
        "нет, верни обратно",
    ] {
        let mut b = bench();
        b.say("громкость на 40");
        b.say("поставь таймер на 5 минут");
        assert_eq!(b.say(t).text, "Вернул как было.", "{t}");
        assert!(b.tasks.timers().is_empty(), "{t}");
        assert_eq!(b.volume(), Some(SettingValue::Percent(40)), "{t}");
    }
}
