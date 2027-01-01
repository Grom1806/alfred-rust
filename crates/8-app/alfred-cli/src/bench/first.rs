//! Что код делает сам, не спросив мозг: стенд в облаке, без единого окна.
//!
//! Файл и стол те же, что у `--think`, мозга нет. По каждой просьбе видно, взял ли её код целиком, что
//! он сделал и ответил и что осталось мозгу. Верно ли, решает тот, кто читает: неверное здесь мозг уже
//! не исправит.

use alfred_desktop::Desktop as _;
use alfred_domain::{Channel, Origin};
use alfred_turn::{CancelToken, FinalMode, MemoryIntentLog, TurnConfig, TurnInput};

use super::desk::{Desk, Scene, listed, read};
use crate::setup::out::print_line;

/// Как просьбу отдаёт живой слух: строчными и без знаков.
fn heard(phrase: &str) -> String {
    let words = phrase.split_whitespace();
    let words = words.map(|w| {
        w.trim_matches(|c: char| !c.is_alphanumeric())
            .to_lowercase()
    });
    words
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Одна просьба на чистом столе.
fn show(scene: &Scene, phrase: &str) {
    let desk = Desk::lay(scene);
    let deeds = MemoryIntentLog::new();
    let cfg = TurnConfig {
        final_mode: FinalMode::AllClauses,
        ..TurnConfig::default()
    };
    let mut engine = desk.engine_as(cfg, deeds.clone());
    let input = TurnInput {
        text: phrase,
        origin: Origin::Owner {
            channel: Channel::Text,
        },
    };
    let reply = engine.handle(input, &CancelToken::new());
    let mut lines = vec![match reply.for_brain(phrase) {
        None => "  кто: код".to_owned(),
        Some(rest) if rest == phrase => "  кто: мозг".to_owned(),
        Some(rest) => format!("  кто: начало код, мозгу осталось: {rest}"),
    }];
    lines.push(format!("  сказал: {}", reply.text));
    let done = deeds.all().into_iter();
    lines.extend(done.map(|(deed, outcome)| format!("  дело: {:?} = {outcome:?}", deed.kind)));
    let screen = desk.stage.desk();
    let titles = screen.stacked().unwrap_or_default().into_iter();
    let titles = titles.filter_map(|w| screen.window_title(w).ok().flatten());
    lines.push(format!(
        "  окна: {}",
        titles.collect::<Vec<_>>().join(" | ")
    ));
    let lacks = desk.lacks(&[]);
    if !lacks.is_empty() {
        lines.push(format!("  стол этого не умеет: {}", lacks.join("; ")));
    }
    let _ = print_line(&lines.join("\n"));
}

/// Просьбы файла `ALFRED_FIRST_FILE`, как их услышал бы живой слух.
#[test]
#[ignore = "стенд: нужен файл просьб"]
fn what_the_code_takes_for_itself() {
    let Ok(file) = std::env::var("ALFRED_FIRST_FILE") else {
        return;
    };
    let text = std::fs::read_to_string(file).unwrap_or_default();
    crate::mind::programs::remember(&listed());
    for (scene, phrase) in read(&text) {
        let _ = print_line(&format!("? [{}] {phrase}", scene.app));
        show(&scene, &heard(&phrase));
    }
}
