//! Тесты поддельного стола и рук.

use super::*;
use crate::{Desktop, ExpandState, Patterns, ToggleState, UiHands, UiQuery, UiRole};
use alfred_domain::WindowCmd;

fn app(name: &str) -> AppId {
    AppId::new(name).unwrap_or_else(|| unreachable!("имя в тесте каноническое"))
}

#[test]
fn window_appears_after_scripted_polls() -> Result<(), DesktopError> {
    let d = FakeDesktop::new();
    let notepad = app("notepad");
    d.install(notepad.clone(), LaunchScript::OpensWindowAfter { polls: 1 });
    d.open_app(&notepad)?;
    assert_eq!(d.find_app(&notepad)?, []);
    assert_eq!(d.find_app(&notepad)?.len(), 1);
    assert_eq!(d.launches(&notepad), 1);
    Ok(())
}

#[test]
fn close_scripts_decide_what_happens() -> Result<(), DesktopError> {
    let d = FakeDesktop::new();
    let (a, b, c) = (app("a"), app("b"), app("c"));
    let wa = d.add_window(a.clone());
    let wb = d.add_window(b.clone());
    let wc = d.add_window(c.clone());
    d.set_close_script(b.clone(), CloseScript::AsksToSave);
    d.set_close_script(c.clone(), CloseScript::Ignores);
    for w in [wa, wb, wc] {
        d.close(w)?;
    }
    assert_eq!(d.window_count(&a), 0);
    assert_eq!(d.window_count(&b), 1);
    assert_eq!(d.window_count(&c), 1);
    assert_eq!(d.dialogs_of(wb.pid)?.len(), 1);
    assert_eq!(d.dialogs_of(wc.pid)?, []);
    assert_eq!(d.close(wa), Err(DesktopError::WindowGone));
    assert_eq!(d.total_closes(), 3);
    Ok(())
}

#[test]
fn set_state_and_foreground() -> Result<(), DesktopError> {
    let d = FakeDesktop::new();
    let a = app("a");
    let w = d.add_window(a);
    assert_eq!(d.foreground()?, None);
    d.set_state(w, WindowCmd::Minimize)?;
    assert!(d.observe(w)?.minimized);
    d.set_state(w, WindowCmd::Focus)?;
    assert!(!d.observe(w)?.minimized);
    assert_eq!(d.foreground()?, Some(w));
    d.set_state(w, WindowCmd::Maximize)?;
    assert!(d.observe(w)?.maximized);
    d.set_state(w, WindowCmd::Minimize)?;
    assert_eq!(d.foreground()?, None);
    Ok(())
}

#[test]
fn refused_focus_leaves_foreground_alone() -> Result<(), DesktopError> {
    let d = FakeDesktop::new();
    let w = d.add_window(app("a"));
    d.refuse_focus();
    d.set_state(w, WindowCmd::Focus)?;
    assert_eq!(d.foreground()?, None);
    Ok(())
}

#[test]
fn typing_is_recorded_and_can_be_refused() -> Result<(), DesktopError> {
    let d = FakeDesktop::new();
    d.type_text("привет")?;
    d.type_text("мир")?;
    assert_eq!(d.typed(), vec!["привет".into(), "мир".into()]);
    d.fail_typing();
    assert!(d.type_text("ещё").is_err());
    assert_eq!(d.typed().len(), 2);
    Ok(())
}

#[test]
fn focused_value_is_scripted() -> Result<(), DesktopError> {
    let hands = FakeUiHands::new();
    assert_eq!(hands.focused_value()?, None);
    hands.set_focused_value("текст в поле");
    assert_eq!(hands.focused_value()?.as_deref(), Some("текст в поле"));
    Ok(())
}

#[test]
fn unknown_app_is_not_installed() {
    let d = FakeDesktop::new();
    let x = app("nothing");
    assert_eq!(d.open_app(&x), Err(DesktopError::NotInstalled(x)));
}

fn el(id: i32, name: &str, role: UiRole) -> UiElement {
    UiElement::new(vec![42, id].into_boxed_slice(), name, role, true)
}

const WIN: WindowRef = WindowRef { handle: 1, pid: 1 };

#[test]
fn blocking_invoke_times_out_within_deadline() -> Result<(), DesktopError> {
    let hands = FakeUiHands::new();
    let save = el(1, "Сохранить", UiRole::Button);
    hands.add(save.clone(), UiScript::Blocks);
    let t = std::time::Instant::now();
    let out = hands.invoke(WIN, &save, Duration::from_millis(50))?;
    assert_eq!(out, InvokeOutcome::TimedOut);
    assert!(t.elapsed() < Duration::from_millis(200));
    Ok(())
}

#[test]
fn not_found_is_empty_and_ambiguous_is_several() -> Result<(), DesktopError> {
    let hands = FakeUiHands::new();
    hands.add(el(1, "&Файл", UiRole::MenuItem), UiScript::Done);
    hands.add(el(2, "Файлы", UiRole::ListItem), UiScript::Done);
    assert_eq!(hands.find(WIN, &UiQuery::new("правка", None))?, []);
    assert_eq!(hands.find(WIN, &UiQuery::new("файл", None))?.len(), 2);
    let menu = UiQuery::new("файл", Some(UiRole::MenuItem));
    assert_eq!(hands.find(WIN, &menu)?.len(), 1);
    Ok(())
}

#[test]
fn dialog_gone_element_and_text() -> Result<(), DesktopError> {
    let hands = FakeUiHands::new();
    let ok = el(1, "OK", UiRole::Button);
    let edit = el(2, "Имя", UiRole::Edit);
    hands.add(ok.clone(), UiScript::OpensDialog { title_len: 9 });
    hands.add(edit.clone(), UiScript::Done);
    let d = Duration::from_millis(50);
    assert_eq!(
        hands.invoke(WIN, &ok, d)?,
        InvokeOutcome::DialogOpened { title_len: 9 }
    );
    assert_eq!(
        hands.set_text(WIN, &edit, "привет", d)?,
        InvokeOutcome::Done
    );
    assert_eq!(hands.text_of(&edit.runtime_id).as_deref(), Some("привет"));
    let ghost = el(9, "OK", UiRole::Button);
    assert_eq!(hands.invoke(WIN, &ghost, d), Err(DesktopError::ElementGone));
    Ok(())
}

#[test]
fn ops_change_state_and_return_it_as_proof() -> Result<(), DesktopError> {
    let hands = FakeUiHands::new();
    let e = el(1, "Тёмная тема", UiRole::CheckBox);
    hands.add(e.clone(), UiScript::Done);
    let d = Duration::from_millis(50);
    let r = hands.act(WIN, &e, &UiOp::Toggle(None), d)?;
    assert_eq!(r.state.toggle, Some(ToggleState::On));
    let r = hands.act(WIN, &e, &UiOp::Toggle(Some(false)), d)?;
    assert_eq!(r.state.toggle, Some(ToggleState::Off));
    let r = hands.act(WIN, &e, &UiOp::SetValue("привет".into()), d)?;
    assert_eq!(r.state.value.as_deref(), Some("привет"));
    let r = hands.act(WIN, &e, &UiOp::Expand(true), d)?;
    assert_eq!(r.state.expanded, Some(ExpandState::Expanded));
    assert_eq!(hands.read(WIN, &e, d)?.selected, None);
    assert_eq!(hands.ops().len(), 4);
    Ok(())
}

#[test]
fn op_without_needed_pattern_is_unsupported() {
    let hands = FakeUiHands::new();
    let mut e = el(2, "Кнопка", UiRole::Button);
    e.patterns = Patterns::INVOKE;
    hands.add(e.clone(), UiScript::Done);
    let r = hands.act(WIN, &e, &UiOp::Toggle(None), Duration::from_millis(50));
    assert_eq!(r, Err(DesktopError::UiUnsupported));
}

#[test]
fn find_by_id_skips_the_tree_walk() -> Result<(), DesktopError> {
    let hands = FakeUiHands::new();
    let mut e = el(3, "Сохранить", UiRole::Button);
    e.automation_id = "SaveBtn".into();
    hands.add(e.clone(), UiScript::Done);
    assert_eq!(hands.find_by_id(WIN, "SaveBtn")?, Some(e));
    assert_eq!(hands.find_by_id(WIN, "Nope")?, None);
    assert_eq!((hands.find_calls(), hands.id_calls()), (0, 2));
    Ok(())
}
