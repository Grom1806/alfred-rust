//! Нажатие в программе с картой: горячая клавиша из карты, иначе UI Automation.

#![allow(clippy::assert_is_empty)]

use std::path::PathBuf;
use std::sync::Arc;

use alfred_app_maps::{AppMap, MapNode, MapStore};
use alfred_desktop::{FakeDesktop, FakeUiHands, UiElement, UiRole, UiScript};
use alfred_domain::{
    ActionId, ActionKind, ActionOutcome, ActionRequest, AppId, Channel, Origin, Proof, Target,
    TurnId, WindowRef,
};
use alfred_exec::{CancelToken, ExecConfig, Executor, ManualClock, MemoryIntentLog};

type Exec = Executor<&'static FakeDesktop, ManualClock, MemoryIntentLog>;

fn app(n: &str) -> AppId {
    AppId::new(n).unwrap_or_else(|| unreachable!("имя в тесте верное"))
}

fn node(name: &str, role: UiRole, shortcut: Option<&str>, at: u16) -> MapNode {
    MapNode {
        name: name.into(),
        role,
        path: vec![at].into_boxed_slice(),
        shortcut: shortcut.map(Into::into),
        parent: None,
        auto_id: None,
        help: None,
        via: alfred_desktop::Via::Direct,
    }
}

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("alfred-exec-maps-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

fn save(dir: &PathBuf, nodes: Vec<MapNode>) -> MapStore {
    let store = MapStore::new(dir);
    let map = AppMap {
        app: app("notepad"),
        version_hint: "1".into(),
        nodes,
        built_at: 0,
        sections: Vec::new(),
    };
    assert!(store.save(&map).is_ok());
    store
}

fn press(name: &str, app: Option<AppId>) -> ActionRequest {
    ActionRequest {
        id: ActionId::new(1),
        turn: TurnId::new(1),
        kind: ActionKind::Press {
            app,
            target: Target::new(name),
        },
        origin: Origin::Owner {
            channel: Channel::Text,
        },
    }
}

fn setup(store: MapStore, keys: bool) -> (Exec, Arc<FakeUiHands>, WindowRef, &'static FakeDesktop) {
    // Утечка в тесте безопасна и дёшева.
    let d: &'static FakeDesktop = Box::leak(Box::new(FakeDesktop::new()));
    let w = d.add_window(app("notepad"));
    d.set_foreground(w);
    let hands = Arc::new(FakeUiHands::new());
    if keys {
        hands.allow_keys();
    }
    hands.add(
        UiElement::new(
            vec![1].into_boxed_slice(),
            "Сохранить",
            UiRole::Button,
            true,
        ),
        UiScript::Done,
    );
    let ex = Executor::new(
        d,
        ManualClock::new(),
        MemoryIntentLog::new(),
        ExecConfig::default(),
    )
    .with_hands(Arc::<FakeUiHands>::clone(&hands))
    .with_maps(store);
    (ex, hands, w, d)
}

fn proof(o: &ActionOutcome) -> Option<Proof> {
    match o {
        ActionOutcome::Done { evidence } => Some(evidence.proof),
        _ => None,
    }
}

#[test]
fn shortcut_from_the_map_is_sent_instead_of_walking_the_tree() {
    let d = dir("shortcut");
    let store = save(
        &d,
        vec![
            node("Сохранить как…", UiRole::MenuItem, Some("Ctrl+Shift+S"), 0),
            node("Сохранить", UiRole::MenuItem, Some("Ctrl+S"), 1),
        ],
    );
    let (ex, hands, _w, _d) = setup(store, true);
    let out = ex.execute(&press("сохранить", None), &CancelToken::new());
    assert_eq!(proof(&out), Some(Proof::KeysSent), "{out:?}");
    assert_eq!(hands.sent_keys(), vec!["Ctrl+S".into()]);
    assert!(hands.invoked().is_empty(), "UI Automation не трогали");
    // Для имени из карты программа берётся из окна впереди; названная явно работает так же.
    let out = ex.execute(
        &press("сохранить", Some(app("notepad"))),
        &CancelToken::new(),
    );
    assert_eq!(proof(&out), Some(Proof::KeysSent), "{out:?}");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn falls_back_to_ui_automation_without_a_shortcut() {
    let d = dir("fallback");
    // Узел есть, а горячей клавиши нет.
    let store = save(&d, vec![node("Сохранить", UiRole::Button, None, 0)]);
    let (ex, hands, _w, _d) = setup(store, true);
    let out = ex.execute(&press("сохранить", None), &CancelToken::new());
    assert_eq!(proof(&out), Some(Proof::Invoked), "{out:?}");
    assert!(hands.sent_keys().is_empty());
    assert_eq!(hands.invoked().len(), 1);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn falls_back_when_the_map_is_missing_or_hands_cannot_send_keys() {
    // Карты программы нет вовсе.
    let d = dir("missing");
    let (ex, hands, _w, _d) = setup(MapStore::new(&d), true);
    let out = ex.execute(&press("сохранить", None), &CancelToken::new());
    assert_eq!(proof(&out), Some(Proof::Invoked), "{out:?}");
    assert!(hands.sent_keys().is_empty());
    // Карта есть, но руки не умеют посылать клавиши.
    let d2 = dir("nokeys");
    let store = save(
        &d2,
        vec![node("Сохранить", UiRole::MenuItem, Some("Ctrl+S"), 0)],
    );
    let (ex, hands, _w, _d) = setup(store, false);
    let out = ex.execute(&press("сохранить", None), &CancelToken::new());
    assert_eq!(proof(&out), Some(Proof::Invoked), "{out:?}");
    assert!(hands.sent_keys().is_empty());
    let _ = std::fs::remove_dir_all(&d);
    let _ = std::fs::remove_dir_all(&d2);
}

#[test]
fn inexact_or_conflicting_names_never_use_a_shortcut() {
    let d = dir("inexact");
    // В карте только «Сохранить как…»: «сохранить» ей не равно, чужая клавиша не годится.
    let store = save(
        &d,
        vec![node(
            "Сохранить как…",
            UiRole::MenuItem,
            Some("Ctrl+Shift+S"),
            0,
        )],
    );
    let (ex, hands, _w, _d) = setup(store, true);
    let out = ex.execute(&press("сохранить", None), &CancelToken::new());
    assert_eq!(proof(&out), Some(Proof::Invoked), "{out:?}");
    assert!(hands.sent_keys().is_empty());
    // Два узла с одним именем и разными клавишами: неоднозначно, идём по-обычному.
    let d2 = dir("conflict");
    let store = save(
        &d2,
        vec![
            node("Сохранить", UiRole::MenuItem, Some("Ctrl+S"), 0),
            node("Сохранить", UiRole::Button, Some("Alt+S"), 1),
        ],
    );
    let (ex, hands, _w, _d) = setup(store, true);
    let out = ex.execute(&press("сохранить", None), &CancelToken::new());
    assert_eq!(proof(&out), Some(Proof::Invoked), "{out:?}");
    assert!(hands.sent_keys().is_empty());
    let _ = std::fs::remove_dir_all(&d);
    let _ = std::fs::remove_dir_all(&d2);
}

#[test]
fn background_window_is_never_sent_keys() {
    let d = dir("background");
    let store = save(
        &d,
        vec![node("Сохранить", UiRole::MenuItem, Some("Ctrl+S"), 0)],
    );
    let (ex, hands, _w, desk) = setup(store, true);
    // Программа названа, но впереди другое окно: клавиши ушли бы не туда.
    let other = desk.add_window(app("calculator"));
    desk.set_foreground(other);
    let out = ex.execute(
        &press("сохранить", Some(app("notepad"))),
        &CancelToken::new(),
    );
    assert!(hands.sent_keys().is_empty(), "{out:?}");
    assert_eq!(proof(&out), Some(Proof::Invoked), "{out:?}");
    let _ = std::fs::remove_dir_all(&d);
}

/// Меню «Файл» → «Экспорт» → «PDF»: пунктов нет в окне, пока меню не раскрыто.
fn menu_map(dir: &PathBuf, keyed: bool) -> MapStore {
    use alfred_desktop::Via;
    let mut file = node("Файл", UiRole::MenuItem, None, 0);
    file.path = vec![1, 0].into_boxed_slice();
    let mut export = node("Экспорт", UiRole::MenuItem, None, 0);
    (export.parent, export.via) = (Some(0), Via::Expand);
    let mut pdf = node(
        "Экспорт в PDF",
        UiRole::MenuItem,
        keyed.then_some("Ctrl+Shift+E"),
        1,
    );
    (pdf.parent, pdf.via) = (Some(1), Via::Expand);
    save(dir, vec![file, export, pdf])
}

fn menu_hands(hands: &FakeUiHands) {
    let menu = |id: i32, name: &str, patterns| {
        let mut e = UiElement::new(vec![id].into_boxed_slice(), name, UiRole::MenuItem, true);
        e.patterns = patterns;
        e
    };
    let expand = alfred_desktop::Patterns::EXPAND.with(alfred_desktop::Patterns::INVOKE);
    hands.add(menu(10, "Файл", expand), UiScript::Done);
    hands.reveal_on_expand(&[10], menu(11, "Экспорт", expand), UiScript::Done);
    hands.reveal_on_expand(
        &[11],
        menu(12, "Экспорт в PDF", alfred_desktop::Patterns::INVOKE),
        UiScript::Done,
    );
}

#[test]
fn hidden_menu_item_is_reached_by_expanding_the_chain_never_by_invoking_parents() {
    let d = dir("path");
    let (ex, hands, _w, _d) = setup(menu_map(&d, false), true);
    menu_hands(&hands);
    let out = ex.execute(&press("экспорт в pdf", None), &CancelToken::new());
    assert_eq!(proof(&out), Some(Proof::Invoked), "{out:?}");
    // Родители только раскрыты, нажат один последний пункт.
    assert_eq!(hands.invoked(), vec![vec![12].into_boxed_slice()]);
    let ops: Vec<_> = hands.ops().into_iter().map(|(id, _)| id[0]).collect();
    assert_eq!(ops, [10, 11]);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_known_shortcut_beats_the_path_and_a_missing_item_collapses_what_was_opened() {
    let d = dir("path-key");
    let (ex, hands, _w, _d) = setup(menu_map(&d, true), true);
    menu_hands(&hands);
    let out = ex.execute(&press("экспорт в pdf", None), &CancelToken::new());
    assert_eq!(proof(&out), Some(Proof::KeysSent), "{out:?}");
    assert!(hands.ops().is_empty(), "меню не раскрывалось");
    let _ = std::fs::remove_dir_all(&d);

    // Программа убрала пункт: ничего не нажато, раскрытое свёрнуто обратно.
    let d = dir("path-gone");
    let (ex, hands, _w, _d) = setup(menu_map(&d, false), false);
    hands.add(
        {
            let mut e = UiElement::new(vec![10].into_boxed_slice(), "Файл", UiRole::MenuItem, true);
            e.patterns = alfred_desktop::Patterns::EXPAND;
            e
        },
        UiScript::Done,
    );
    let out = ex.execute(&press("экспорт в pdf", None), &CancelToken::new());
    assert!(!out.is_success(), "{out:?}");
    assert!(hands.invoked().is_empty());
    let last = hands.ops().pop().map(|(_, op)| op);
    assert_eq!(last, Some(alfred_desktop::UiOp::Expand(false)));
    let _ = std::fs::remove_dir_all(&d);
}
