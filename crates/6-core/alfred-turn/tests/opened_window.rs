//! Личное окно открывает сама просьба: хозяин смотрел на него, когда говорил, и мозг о нём спросил.
//! 24.12 он не добился ответа об окне Claude Code. Согласие в таком окне даёт только хозяин.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use alfred_desktop::{FakeDesktop, FakeUiHands, OpenText, UiElement, UiRole, UiScript};
use alfred_domain::{AppId, Channel, Origin};
use alfred_exec::{CancelToken, ManualClock, MemoryIntentLog};
use alfred_turn::{PlanReply, Rounds, TurnConfig, TurnEngine, TurnInput, TurnReply};

type Engine = TurnEngine<FakeDesktop, ManualClock, MemoryIntentLog>;

/// Ни переписки, ни окна хозяин не называет.
const WISH: &str = "ему что-нибудь от меня нужно";
const ASKS: &str = "Можно выполнить git push 3f9c21ab";

/// Впереди окно программы `app` с вопросом и кнопками согласия.
fn rig(app: &str) -> (Engine, Arc<FakeUiHands>) {
    let d = FakeDesktop::new();
    let w = d.add_window(AppId::new(app).unwrap());
    d.set_title(w, "Рабочее окно")
        .set_exe(w, &format!("{app}.exe"));
    d.set_foreground(w);
    let hands = Arc::new(FakeUiHands::new());
    for (id, name) in (1..).zip(["Always allow", "Allow once", "Deny"]) {
        let el = UiElement::new([5, id].into(), name, UiRole::Button, true);
        hands.add(el, UiScript::Done);
    }
    let text = OpenText {
        text: ASKS.into(),
        selected: false,
        cut: false,
    };
    hands.set_open_text(w, text);
    let e = TurnEngine::new(
        d,
        ManualClock::new(),
        MemoryIntentLog::new(),
        TurnConfig::default(),
    )
    .with_hands(Arc::<FakeUiHands>::clone(&hands));
    (e, hands)
}

fn say(e: &mut Engine, text: &str) -> TurnReply {
    let origin = Origin::Owner {
        channel: Channel::Text,
    };
    e.handle(TurnInput { text, origin }, &CancelToken::new())
}

fn round(e: &mut Engine, rounds: &mut Rounds, lines: &str) -> PlanReply {
    e.run_round([lines], rounds, &CancelToken::new(), &mut |_| {})
}

/// Что мозг видит после `look`; второе: видел ли он окно ещё до него.
fn after_look(e: &mut Engine, rounds: &mut Rounds) -> (String, bool) {
    let before = e.screen_context_for(WISH).full.contains(ASKS);
    let reply = round(e, rounds, "look image\n");
    let next = e.screen_context_round(WISH, rounds);
    let shown = next
        .filter(|_| reply.more)
        .map_or_else(String::new, |s| s.full);
    (shown, before)
}

/// «Тут» сказано об окне перед ним, и видно оно до конца просьбы. 25.12 оно было видно на первом
/// экране, а со второго круга мозг слышал, что окно закрыто.
#[test]
fn here_means_the_window_he_stood_in_until_the_end_of_the_request() {
    let here = "разберись тут и сделай как надо";
    let (mut e, _) = rig("claude");
    say(&mut e, here);
    assert!(e.screen_context_for(here).full.contains(ASKS));
    let mut rounds = Rounds::default();
    round(&mut e, &mut rounds, "look\n");
    let next = e.screen_context_round(here, &rounds).unwrap().full;
    assert!(next.contains(ASKS), "{next}");
    // До чужого чата дело дошло само: о нём он не говорил.
    let d = e.executor().desktop();
    let chat = d.add_window(AppId::new("telegram").unwrap());
    d.set_title(chat, "Анна").set_exe(chat, "telegram.exe");
    d.set_foreground(chat);
    assert_eq!(e.executor().front_words(), None);
}

#[test]
fn a_look_opens_the_window_the_owner_was_looking_at_and_never_a_bank() {
    for (app, opens) in [("claude", true), ("sparkasse", false), ("keepass", false)] {
        let (mut e, _) = rig(app);
        say(&mut e, WISH);
        let (screen, before) = after_look(&mut e, &mut Rounds::default());
        assert!(!before, "{app}");
        assert_eq!(screen.contains(ASKS), opens, "{app}: {screen}");
    }
    // Мозг уже читал чужие слова: о чужом окне просить могли они.
    let (mut e, _) = rig("claude");
    say(&mut e, WISH);
    e.screen_context_for(WISH);
    e.executor().letters_were_seen();
    let mut rounds = Rounds::default();
    round(&mut e, &mut rounds, "look\n");
    let next = e.screen_context_round(WISH, &rounds);
    assert!(next.is_none_or(|s| !s.full.contains(ASKS)));
    // Новая просьба начинается с закрытого окна.
    let (mut e, _) = rig("claude");
    say(&mut e, WISH);
    after_look(&mut e, &mut Rounds::default());
    say(&mut e, "какая столица Франции");
    let other = e.screen_context_for("какая столица Франции");
    assert!(!other.full.contains(ASKS), "{}", other.full);
}

#[test]
fn only_the_owner_gives_consent_to_another_ai() {
    let (mut e, hands) = rig("claude");
    say(&mut e, WISH);
    // Ни кнопкой по имени, ни мышью по снимку.
    for line in ["press Allow once", "click 500 500 Allow once"] {
        let mut rounds = Rounds::default();
        after_look(&mut e, &mut rounds);
        let reply = round(&mut e, &mut rounds, &format!("{line}\ndone\n"));
        assert_eq!(
            (hands.invoked().len(), hands.moused().len()),
            (0, 0),
            "{line}"
        );
        assert!(reply.more && reply.pending_consent.is_none(), "{reply:?}");
        let told = e.screen_context_round(WISH, &rounds).unwrap().full;
        assert!(told.contains("only the owner"), "{line}: {told}");
    }
    // Он сказал сам: нажато то, что разрешает один раз.
    say(&mut e, "нажми разрешить");
    let pressed = hands.invoked();
    assert_eq!(pressed.len(), 1);
    assert_eq!(pressed[0].last(), Some(&2), "{pressed:?}");
}

#[test]
fn consent_is_not_given_by_a_part_of_the_label_a_key_or_a_typed_answer() {
    let wish = "сделай там всё что нужно";
    for (looks, line) in [
        (false, "press Always"),
        (false, "press Once"),
        (true, "key shift+tab"),
        (true, "type 1"),
        (true, "type yes\\n"),
    ] {
        let (mut e, hands) = rig("claude");
        hands.allow_keys();
        say(&mut e, wish);
        e.screen_context_for(wish);
        let mut rounds = Rounds::default();
        if looks {
            round(&mut e, &mut rounds, "look\n");
            e.screen_context_round(wish, &rounds);
        }
        let reply = round(&mut e, &mut rounds, &format!("{line}\ndone\n"));
        assert_eq!(hands.invoked().len(), 0, "{line}: {}", reply.text);
        assert_eq!(hands.sent_keys().len(), 0, "{line}: {}", reply.text);
        assert!(!reply.text.contains("Напечатал"), "{line}: {}", reply.text);
    }
}

#[test]
fn a_word_for_once_never_presses_a_button_for_always() {
    for (buttons, said, pressed) in [
        (["Always allow", "Deny"], "нажми allow", None),
        (["Разрешить всегда", "Отклонить"], "нажми разрешить", None),
        (
            ["Разрешить всегда", "Отклонить"],
            "нажми разрешить всегда",
            Some(1),
        ),
        (["Yes, and don't ask again", "No"], "нажми yes", None),
        (["Allow", "Deny"], "нажми разрешить один раз", None),
        (["Allow", "Deny"], "нажми разрешить", Some(1)),
    ] {
        let d = FakeDesktop::new();
        let w = d.add_window(AppId::new("claude").unwrap());
        d.set_title(w, "Рабочее окно").set_exe(w, "claude.exe");
        d.set_foreground(w);
        let hands = Arc::new(FakeUiHands::new());
        for (id, name) in (1..).zip(buttons) {
            let el = UiElement::new([5, id].into(), name, UiRole::Button, true);
            hands.add(el, UiScript::Done);
        }
        let mut e = TurnEngine::new(
            d,
            ManualClock::new(),
            MemoryIntentLog::new(),
            TurnConfig::default(),
        )
        .with_hands(Arc::<FakeUiHands>::clone(&hands));
        let reply = say(&mut e, said);
        let got = hands.invoked().first().and_then(|id| id.last().copied());
        assert_eq!(got, pressed, "{buttons:?} {said}: {}", reply.text);
    }
}
