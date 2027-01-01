//! Окно звонка. Динамика здесь нет: звонок звенит молча.

use std::sync::atomic::{AtomicBool, Ordering};

use alfred_run::{Around, Ring};
use alfred_voice::Manner;

use super::with_process::Fake;
use super::*;

/// Звонок без звука, которому `fake` показывает окно.
fn silent(fake: &Fake, is_full: fn() -> bool) -> Ring {
    let around = Around {
        manner: Manner::default(),
        voice: None,
        busy: Box::new(|| false),
    };
    let ring = Ring::new(around, || None);
    fake.panes.ringing(&ring, is_full);
    ring
}

/// Последняя просьба о звонке.
fn asked(fake: &Fake) -> Option<serde_json::Value> {
    let log = fake.log();
    let last = log.lines().rfind(|line| line.contains("\"ring\""))?;
    serde_json::from_str(last).ok()
}

#[test]
fn a_card_says_what_rings_and_leaves_out_the_obvious() {
    let shown = |what, text| {
        let card = Card::new(what, text, 485);
        (card.text, card.here)
    };
    let about = |text: &str| (text.to_owned(), false);
    let alarm = |text| shown(RingWhat::Alarm, text);
    assert_eq!(
        alarm("Будильник: принять таблетки"),
        about("принять таблетки")
    );
    assert_eq!(alarm("Будильник"), about(""));
    assert_eq!(alarm("Пора вставать"), about("Пора вставать"));
    let timer = |text| shown(RingWhat::Timer, text);
    assert_eq!(timer("Таймер сработал."), about(""));
    assert_eq!(timer("Таймер: Паста"), ("Паста".to_owned(), true));
    assert_eq!(Card::new(RingWhat::Alarm, "", 485).at, "8:05");
}

#[test]
fn a_press_in_the_window_hushes_the_ring_and_a_word_closes_the_window() {
    let mut fake = Fake::new("ring");
    let ring = silent(&fake, || false);
    ring.start(RingWhat::Alarm, "Будильник: нажми стоп");
    fake.until("нажато", |_| !ring.is_on());
    ring.start(RingWhat::Alarm, "Пора вставать");
    let shows = |fake: &Fake, text: &str| asked(fake).is_some_and(|line| line["text"] == text);
    fake.until("карточка", |fake| shows(fake, "Пора вставать"));
    assert!(ring.is_on() && ring.hush());
    fake.until("ушла", |fake| {
        asked(fake).is_some_and(|line| line["close"] == "ring")
    });
    // О карточке не говорят вслух, и «это окно» не она.
    assert_eq!(fake.panes.phrase(|why| panic!("{why}")), None);
    assert!(!fake.panes.is_open(&Pane::Ring));
}

#[test]
fn a_timer_of_an_own_window_rings_too() {
    let mut fake = Fake::new("ring-own");
    let ring = silent(&fake, || false);
    let plan = r#"{"name":"Чай","blocks":[{"timer":3,"go":true}]}"#;
    let line = Plan::read(plan).unwrap().line(None);
    fake.panes.ask(Order::Own("Чай".to_owned(), line));
    fake.until("звенит", |fake| {
        asked(fake).is_some_and(|line| line["here"] == true && line["text"] == "Чай")
    });
    assert!(ring.is_on());
}

#[test]
fn the_window_waits_until_the_game_is_over() {
    static GAME: AtomicBool = AtomicBool::new(true);
    let mut fake = Fake::new("ring-game");
    let ring = silent(&fake, || GAME.load(Ordering::Relaxed));
    ring.start(RingWhat::Timer, "Таймер сработал.");
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!((fake.runs(), ring.is_on()), (0, true));
    GAME.store(false, Ordering::Relaxed);
    fake.until("карточка", |fake| asked(fake).is_some());
    // Погашенный ради одного отбоя процесс не поднимают.
    let mut room = Room::default();
    room.order(Order::Ring(None));
    assert_eq!(room.raise_at(Instant::now()), None);
}

#[test]
fn nobody_hears_that_a_ring_had_no_window() {
    let mut room = Room::default();
    room.order(Order::Ring(Some(line::ring(&Card::new(
        RingWhat::Alarm,
        "",
        480,
    )))));
    room.send(Instant::now());
    room.over(End::Refused, Instant::now());
    assert!(room.take().is_empty() && room.is_idle());
}
