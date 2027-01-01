//! Окно с кодом из почты в голосовом цикле: вымышленная программа просит код, код лежит в кармане.
#![allow(clippy::unwrap_used)]

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use alfred_desktop::{ElementState, FakeDesktop, FakeUiHands, UiElement, UiRect, UiRole, UiScript};
use alfred_domain::AppId;
use alfred_ear::{Ear, FRAME, FakeRecognizer, VadConfig};
use alfred_pocket::{Letter, Part, Pocket, Secret, Sender as From, Shelf, ShelfError};
use alfred_run::{AudioFrame, CodeOf, CodePane, VoiceLoop};
use alfred_turn::{CodeCard, CodeClick, ManualClock, MemoryIntentLog, TurnConfig, TurnEngine};
use alfred_voice::FakeTts;

const CODE: &str = "482913";

struct Bare;

impl Shelf for Bare {
    fn read(&self, _: Part) -> Result<Option<Secret>, ShelfError> {
        Ok(None)
    }
    fn write(&mut self, _: Part, _: &str) -> Result<(), ShelfError> {
        Ok(())
    }
    fn erase(&mut self, _: Part) -> Result<(), ShelfError> {
        Ok(())
    }
}

/// Окно, которое записывает, что ему велели, и нажимает, что велит проверка.
struct Glass(Arc<Mutex<Vec<String>>>, Receiver<CodeClick>);

impl CodePane for Glass {
    fn show(&mut self, card: &CodeCard, code_of: &mut CodeOf<'_>) {
        for (i, row) in card.rows.iter().enumerate() {
            code_of(i, &mut |code| {
                let line = format!("{} {} {code}", card.place, row.from);
                self.0.lock().unwrap().push(line);
            });
        }
    }
    fn hide(&mut self) {
        self.0.lock().unwrap().push("убрано".to_owned());
    }
    fn clicked(&mut self) -> Option<CodeClick> {
        self.1.try_recv().ok()
    }
}

type Loop = VoiceLoop<FakeRecognizer, FakeTts, &'static FakeDesktop, ManualClock, MemoryIntentLog>;

struct Rig {
    lp: Loop,
    desk: &'static FakeDesktop,
    glass: Arc<Mutex<Vec<String>>>,
    click: Sender<CodeClick>,
    /// Кнопка другого окна: её слова это новая просьба.
    press: Sender<String>,
}

fn rig() -> Rig {
    let desk: &'static FakeDesktop = Box::leak(Box::new(FakeDesktop::new()));
    let window = desk.add_window(AppId::new("game").unwrap());
    desk.set_exe(window, "steam.exe");
    desk.set_title(window, "Подтвердите вход");
    desk.set_foreground(window);
    let ui = FakeUiHands::new();
    ui.allow_keys();
    let mut field = UiElement::new([10].into(), "Код из письма", UiRole::Edit, true);
    field.rect = Some(UiRect {
        left: 10,
        top: 200,
        right: 900,
        bottom: 240,
    });
    let state = ElementState {
        enabled: true,
        value: Some("".into()),
        ..ElementState::default()
    };
    ui.add(field, UiScript::Done).set_state(&[10], state);
    ui.set_focused_runtime_id(&[10]);
    let mut pocket = Pocket::open(Box::new(Bare)).unwrap();
    let letter = Letter {
        from: From::Name("Steam"),
        subject: "",
        text: "Код для входа 482913",
        age: None,
    };
    pocket.take_letter(&letter, Instant::now()).unwrap();
    let engine = TurnEngine::new(
        desk,
        ManualClock::new(),
        MemoryIntentLog::new(),
        TurnConfig::default(),
    )
    .with_hands(Arc::new(ui))
    .with_pocket(Arc::new(Mutex::new(pocket)));
    let cfg = VadConfig {
        end_silence_ms: 100,
        ..VadConfig::default()
    };
    let ear = Ear::with_config(FakeRecognizer::new(&[], Some("Вставь код")), cfg);
    let glass = Arc::<Mutex<Vec<String>>>::default();
    let (click, glass_rx) = channel();
    let (press, presses) = channel();
    let lp = VoiceLoop::new(ear, engine, FakeTts::default(), None)
        .with_code_pane(Glass(Arc::clone(&glass), glass_rx))
        .with_presses(move || presses.try_recv().ok());
    Rig {
        lp,
        desk,
        glass,
        click,
        press,
    }
}

impl Rig {
    fn hear(&mut self, loud: usize) {
        let (_keep, mut rx) = channel::<AudioFrame>();
        let frame = |on: bool| {
            let wave = |i: usize| if i % 4 < 2 { 6000 } else { -6000 };
            let all = (0..FRAME).map(|i| if on { wave(i) } else { 0 });
            all.collect::<Vec<i16>>()
        };
        for on in [(false, 2), (true, loud), (false, 8)] {
            for _ in 0..on.1 {
                self.lp.push(&frame(on.0));
                self.lp.pump(&mut rx);
            }
        }
    }
}

#[test]
fn the_window_shows_the_code_with_the_question_and_a_press_answers_it() {
    for (click, typed) in [(CodeClick::Put(0), CODE), (CodeClick::Close, "")] {
        let mut rig = rig();
        rig.hear(6);
        assert_eq!(rig.glass.lock().unwrap().len(), 1);
        assert!(rig.glass.lock().unwrap()[0].ends_with("Steam 482913"));
        let said = rig.lp.speaker().tts().chunks().concat();
        // Без окна вопрос должен быть понятен на слух, а сам код вслух не звучит.
        assert!(said.contains("«Steam»") && !said.contains(CODE), "{said}");
        rig.click.send(click).unwrap();
        rig.hear(0);
        assert_eq!(rig.desk.typed().concat(), typed);
        assert_eq!(rig.lp.engine().code_card(), None);
        assert_eq!(rig.glass.lock().unwrap()[1..], ["убрано"]);
    }
}

#[test]
fn another_phrase_takes_the_window_away_and_a_late_press_does_nothing() {
    let mut rig = rig();
    rig.hear(6);
    // Та же просьба ещё раз: вопрос новый, и окно рисуется заново.
    rig.hear(6);
    assert_eq!(rig.glass.lock().unwrap().len(), 2);
    rig.press.send("открой блокнот".to_owned()).unwrap();
    rig.hear(0);
    assert_eq!(rig.glass.lock().unwrap()[2..], ["убрано"]);
    rig.click.send(CodeClick::Put(0)).unwrap();
    rig.hear(0);
    assert_eq!(rig.desk.typed().concat(), "");
}
