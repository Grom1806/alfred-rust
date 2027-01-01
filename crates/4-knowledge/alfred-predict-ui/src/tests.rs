//! Учебное окно с двумя одинаковыми подписями. Только синтетические данные.
#![allow(clippy::expect_used)]

use super::*;
use alfred_desktop::{ElementState, FakeUiHands, UiElement, UiOp, UiScript};
use alfred_predict::{Action, Model, Observer, State};

const WIN: WindowRef = WindowRef { handle: 1, pid: 1 };
const WAIT: Duration = Duration::from_millis(50);

fn edit(id: i32) -> UiElement {
    UiElement::new(Box::new([id]), "Size", UiRole::Edit, true)
}

fn set(h: &FakeUiHands, id: i32, value: &str) {
    h.act(WIN, &edit(id), &UiOp::SetValue(value.into()), WAIT)
        .expect("ввод на учебном окне");
}

fn snapshot(h: &FakeUiHands) -> Vec<Node> {
    nodes(h, WIN, WAIT).expect("чтение учебного окна")
}

fn facts(h: &FakeUiHands) -> State {
    Observer::default().facts(&snapshot(h))
}

fn fields() -> FakeUiHands {
    let h = FakeUiHands::new();
    h.add(edit(1), UiScript::Done)
        .add(edit(2), UiScript::Done)
        .set_focused_element("Size", UiRole::Edit)
        .set_focused_runtime_id(&[1]);
    set(&h, 1, "10");
    set(&h, 2, "99");
    h
}

#[test]
fn same_label_does_not_expose_the_other_value() {
    let h = fields();
    assert_eq!(facts(&h)["value@size"], "10");
    let list = snapshot(&h);
    assert_eq!(list.iter().filter(|n| n.focused).count(), 1);
    assert!(list.iter().all(|n| n.focused || n.value.is_none()));
    h.set_focused_runtime_id(&[2]);
    assert_eq!(facts(&h)["value@size#2"], "99");
}

#[test]
fn no_focus_evidence_means_no_field_value() {
    let h = fields();
    for rid in [&[][..], &[404][..]] {
        h.set_focused_runtime_id(rid);
        assert!(snapshot(&h).iter().all(|n| !n.focused && n.value.is_none()));
    }
    let h = FakeUiHands::new();
    h.add(edit(1), UiScript::Done)
        .set_focused_element("Size", UiRole::Edit);
    set(&h, 1, "10");
    assert!(!facts(&h).contains_key("value@size"));
}

#[test]
fn password_or_duplicate_id_disables_value_capture() {
    let h = fields();
    h.set_focused_password(true);
    assert!(snapshot(&h).iter().all(|n| !n.focused && n.value.is_none()));
    h.set_focused_password(false).add(edit(1), UiScript::Done);
    assert!(snapshot(&h).iter().all(|n| !n.focused && n.value.is_none()));
}

#[test]
fn focus_is_read_before_the_budget_is_spent() {
    let h = FakeUiHands::new();
    for i in 0..READ_CAP {
        let id = i32::try_from(i + 10).expect("малое число элементов");
        h.add(
            UiElement::new(
                Box::new([id]),
                &format!("option {i}"),
                UiRole::CheckBox,
                true,
            ),
            UiScript::Done,
        )
        .set_state(
            &[id],
            ElementState {
                enabled: true,
                toggle: Some(alfred_desktop::ToggleState::Off),
                ..ElementState::default()
            },
        );
    }
    h.add(edit(1), UiScript::Done)
        .set_focused_element("Size", UiRole::Edit)
        .set_focused_runtime_id(&[1]);
    set(&h, 1, "10");
    let list = snapshot(&h);
    assert_eq!(Observer::default().facts(&list)["value@size"], "10");
    assert_eq!(list.iter().filter(|n| n.on.is_some()).count(), READ_CAP - 1);
}

#[test]
fn model_predicts_a_new_input_despite_a_second_field_with_the_same_name() {
    let h = fields();
    let mut model = Model::default();
    for value in ["12", "17"] {
        let before = facts(&h);
        set(&h, 1, value);
        model.observe(&before, &Action::new("set", value), &facts(&h));
    }
    let before = facts(&h);
    let next = Action::new("set", "43");
    let guess = model
        .predict(&before, &next)
        .expect("правило после двух примеров");
    assert!(guess.sure);
    assert_eq!(guess.state["value@size"], "43");
    set(&h, 1, "43");
    assert_eq!(facts(&h), guess.state);
    assert_eq!(
        h.state_of(&[2]).expect("соседнее поле").value.as_deref(),
        Some("99")
    );
}

/// Чужое окно впереди или окно сменилось: «не прочитано», вопрос отдельного окна виден.
#[test]
fn foreground_is_checked_and_separate_dialog_is_seen() {
    use alfred_desktop::FakeDesktop;
    use alfred_domain::AppId;
    let d = FakeDesktop::new();
    let app = AppId::new("sheet").expect("имя");
    let w = d.add_window(app.clone());
    let other = d.add_window(AppId::new("other").expect("имя"));
    let h = fields();
    d.set_foreground(other);
    assert!(nodes_checked(&d, &h, w, WAIT).expect("чтение").is_none());
    d.set_foreground(w);
    let list = nodes_checked(&d, &h, w, WAIT)
        .expect("чтение")
        .expect("окно впереди");
    assert!(list.iter().all(|n| !n.modal));
    d.add_dialog(w);
    let list = nodes_checked(&d, &h, w, WAIT)
        .expect("чтение")
        .expect("окно впереди");
    assert!(list.iter().any(|n| n.modal && n.kind == Kind::Dialog));
}

/// Поле документа без имени и ячейка с образцом значения не теряются.
#[test]
fn document_like_and_unnamed_elements_are_kept() {
    use alfred_desktop::Patterns;
    let h = FakeUiHands::new();
    let mut doc = UiElement::new(Box::new([5]), "", UiRole::Document, true);
    doc.patterns = Patterns::VALUE;
    let mut cell = UiElement::new(Box::new([6]), "A1", UiRole::Other, true);
    cell.patterns = Patterns::SELECT;
    h.add(doc, UiScript::Done)
        .add(cell, UiScript::Done)
        .set_focused_runtime_id(&[5]);
    let list = snapshot(&h);
    assert!(list.iter().any(|n| n.kind == Kind::Edit && n.focused));
    assert!(list.iter().any(|n| n.kind == Kind::Item));
}

/// Элемент сверх лимита чтений отдаётся как «неизвестно», а не пропавший.
#[test]
fn elements_past_the_read_cap_are_unknown_not_gone() {
    let h = FakeUiHands::new();
    for i in 0..=READ_CAP {
        let id = i32::try_from(i + 10).expect("малое число");
        h.add(
            UiElement::new(
                Box::new([id]),
                &format!("option {i}"),
                UiRole::CheckBox,
                true,
            ),
            UiScript::Done,
        );
    }
    let list = snapshot(&h);
    assert_eq!(list.iter().filter(|n| n.unread).count(), 1);
    let f = Observer::default().facts(&list);
    assert!(f.keys().any(|k| k.starts_with("?@")));
}

/// Значение читается по имени и после ухода фокуса; два поля с одним именем не угадываются.
#[test]
fn value_of_reads_by_name_and_refuses_ambiguity() {
    let h = FakeUiHands::new();
    let cell = UiElement::new(Box::new([7]), "B2", UiRole::Edit, true);
    h.add(cell.clone(), UiScript::Done);
    h.act(WIN, &cell, &UiOp::SetValue("5".into()), WAIT)
        .expect("ввод");
    assert_eq!(
        value_of(&h, WIN, "B2", WAIT).expect("чтение").as_deref(),
        Some("5")
    );
    assert_eq!(value_of(&h, WIN, "Z9", WAIT).expect("чтение"), None);
    let h2 = fields();
    assert_eq!(value_of(&h2, WIN, "Size", WAIT).expect("чтение"), None);
}

/// Перевод фокуса с одного «Size» на другой не переставляет номера одноимённых полей:
/// это смена фокуса, а не смена значения.
#[test]
fn focus_change_does_not_renumber_same_named_fields() {
    let h = fields();
    let first = facts(&h);
    h.set_focused_runtime_id(&[2]);
    let second = facts(&h);
    assert_eq!(first["value@size"], "10");
    assert_eq!(second["value@size#2"], "99");
    assert!(!second.contains_key("value@size"));
}
