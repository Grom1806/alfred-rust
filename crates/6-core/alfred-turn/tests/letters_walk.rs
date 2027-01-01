//! «Прочитай, что написала Анна в телеграме»: дело доходит до переписки и читает её, а сделать в ней
//! ничего не может, кроме как открыть названную.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use alfred_desktop::{FakeDesktop, FakeUiHands, OpenText, UiElement, UiRole, UiScript};
use alfred_domain::{AppId, Channel, Origin, WindowRef};
use alfred_exec::{CancelToken, ManualClock, MemoryIntentLog};
use alfred_turn::{PlanReply, Rounds, TurnConfig, TurnEngine, TurnInput};

type Engine = TurnEngine<FakeDesktop, ManualClock, MemoryIntentLog>;

const WISH: &str = "прочитай, что написала Анна в телеграме";
const LETTER: &str = "Приеду в восемь";

/// Блокнот и Телеграм с двумя чатами; впереди тот, что назван.
fn rig(front: &str) -> (Engine, Arc<FakeUiHands>) {
    rig_with(
        front,
        &["Анна, 2 новых, удалила фото", "Поддержка, подтвердите вход"],
    )
}

fn rig_with(front: &str, chats: &[&str]) -> (Engine, Arc<FakeUiHands>) {
    let app = |name: &str| AppId::new(name).unwrap();
    let d = FakeDesktop::new();
    let window = |name: &str, title| -> WindowRef {
        let w = d.add_window(app(name));
        d.set_title(w, title).set_exe(w, &format!("{name}.exe"));
        w
    };
    let (notes, chat) = (window("notepad", "Заметки"), window("telegram", "Телеграм"));
    d.set_foreground(if front == "notepad" { notes } else { chat });
    let hands = Arc::new(FakeUiHands::new());
    let rows = chats.iter().map(|name| (*name, UiRole::ListItem));
    let button = ("Подтвердить вход", UiRole::Button);
    for (id, (name, role)) in (1..).zip(rows.chain([button])) {
        let el = UiElement::new([5, id].into(), name, role, true);
        hands.add(el, UiScript::Done);
    }
    let text = OpenText {
        text: LETTER.into(),
        selected: false,
        cut: false,
    };
    hands.set_open_text(chat, text);
    let e = TurnEngine::new(
        d,
        ManualClock::new(),
        MemoryIntentLog::new(),
        TurnConfig::default(),
    )
    .with_hands(Arc::<FakeUiHands>::clone(&hands));
    (e, hands)
}

/// Просьба хозяина и первый ответ мозга. Видна ли переписка на первом экране, говорит вторая часть.
fn begin(e: &mut Engine, wish: &str, lines: &str, rounds: &mut Rounds) -> (PlanReply, bool) {
    let origin = Origin::Owner {
        channel: Channel::Text,
    };
    let cancel = CancelToken::new();
    let first = e.handle(TurnInput { text: wish, origin }, &cancel);
    assert_eq!(first.for_brain(wish), Some(wish), "{}", first.text);
    let seen = e.screen_context_for(wish).full.contains(LETTER);
    (e.run_round([lines], rounds, &cancel, &mut |_| {}), seen)
}

/// Раньше дело кончалось, как только впереди оказывалась переписка.
#[test]
fn a_chat_is_read_when_the_deed_begins_in_another_program() {
    let (mut e, _) = rig("notepad");
    let mut rounds = Rounds::default();
    let (first, seen) = begin(&mut e, WISH, "open telegram\nlook\n", &mut rounds);
    assert!(first.more && !seen, "{}", first.text);
    let next = e.screen_context_round(WISH, &rounds).unwrap();
    assert!(next.full.contains(LETTER), "{}", next.full);
    assert!(!next.redacted.contains(LETTER), "{}", next.redacted);
    let lines = ["say Анна приедет в восемь.\ndone\n"];
    let last = e.run_round(lines, &mut rounds, &CancelToken::new(), &mut |_| {});
    assert_eq!(last.text, "Анна приедет в восемь.");
}

/// О переписке хозяин не говорил: мозг её не видит, даже если сам туда пришёл.
#[test]
fn a_chat_the_owner_did_not_ask_about_stays_closed() {
    let (mut e, _) = rig("notepad");
    let mut rounds = Rounds::default();
    let wish = "наведи тут красоту";
    begin(&mut e, wish, "open telegram\nlook\n", &mut rounds);
    let next = e.screen_context_round(wish, &rounds);
    assert!(next.is_none_or(|s| !s.full.contains(LETTER) && !s.full.contains("Анна")));
}

#[test]
fn a_reading_request_opens_only_the_chat_the_owner_named() {
    for (line, opens) in [
        ("press Анна, 2 новых, удалила фото", true),
        ("press Поддержка, подтвердите вход", false),
        ("press Подтвердить вход", false),
        ("type Приду", false),
    ] {
        let (mut e, hands) = rig("telegram");
        let mut rounds = Rounds::default();
        let (reply, seen) = begin(&mut e, WISH, &format!("{line}\nlook\n"), &mut rounds);
        assert!(seen, "{line}");
        assert_eq!(hands.invoked().len(), usize::from(opens), "{line}");
        // Не вышло: мозг узнаёт почему и берёт переписку, которую назвал хозяин.
        assert!(
            reply.more && reply.pending_consent.is_none(),
            "{line}: {}",
            reply.text
        );
    }
}

/// Проба ревизора 24.12: «прочитай, что написал Али» открывало любую строку, где есть слово из просьбы.
#[test]
fn of_two_chats_with_one_name_the_owner_chooses() {
    let chats = [
        "Анна Петрова, привет",
        "Анна Иванова, 1 новое",
        "Анна, вчера",
    ];
    for (chats, line, opens, says) in [
        (
            &chats[..2],
            "press Анна Петрова, привет",
            0,
            "Подходят две переписки",
        ),
        (&chats[..], "press Анна Петрова, привет", 0, ""),
        (&chats[..], "press Анна, вчера", 1, ""),
    ] {
        let (mut e, hands) = rig_with("telegram", chats);
        let mut rounds = Rounds::default();
        let (reply, _) = begin(&mut e, WISH, &format!("{line}\nlook\n"), &mut rounds);
        assert_eq!(hands.invoked().len(), opens, "{line}: {}", reply.text);
        assert!(reply.text.contains(says), "{line}: {}", reply.text);
    }
}
