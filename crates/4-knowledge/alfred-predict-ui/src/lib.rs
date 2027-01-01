//! Окно → `Vec<Node>` для наблюдателя модели.
//!
//! Готовый снимок дерева (`UiSnapshot`) состояния не несёт: ни включённости, ни фокуса, ни
//! модальности. Поэтому состояние берётся руками: список элементов окна, фокус, вопрос внутри
//! окна и чтение состояния только у тех, кому оно нужно (переключатели, раскрываемые, выбираемые,
//! фокусное поле). Чтений не больше `READ_CAP` за снимок, пароли не читаются (`read` отдаёт
//! `None`, фокус на пароле тоже).

use std::time::Duration;

use alfred_desktop::{
    Desktop, DesktopError, ExpandState, Patterns, UiElement, UiHands, UiQuery, UiRole,
};
use alfred_domain::WindowRef;
use alfred_predict::{Kind, Node};

/// Больше чтений состояния за один снимок не делаем: каждое это обращение к программе.
pub const READ_CAP: usize = 40;

/// Вид по роли и образцам. Ячейки таблиц и поля документов приходят как «прочее»: по образцам
/// значения и выбора видно, что это поле и элемент. «Все образцы» значит «не знаем» и не считается.
fn kind(role: UiRole, p: Patterns) -> Kind {
    match role {
        UiRole::Document | UiRole::Number | UiRole::Other
            if p != Patterns::ALL && p.intersects(Patterns::VALUE) =>
        {
            Kind::Edit
        }
        UiRole::Document | UiRole::Other
            if p != Patterns::ALL && p.intersects(Patterns::SELECT) =>
        {
            Kind::Item
        }
        _ => kind_of_role(role),
    }
}

const fn kind_of_role(role: UiRole) -> Kind {
    match role {
        UiRole::Button | UiRole::MenuItem | UiRole::Hyperlink => Kind::Button,
        UiRole::Edit | UiRole::ComboBox => Kind::Edit,
        UiRole::CheckBox | UiRole::RadioButton => Kind::Toggle,
        UiRole::ListItem | UiRole::TreeItem | UiRole::Tab => Kind::Item,
        UiRole::Text | UiRole::Document | UiRole::Number | UiRole::Other => Kind::Other,
    }
}

/// Подпись для фактов: имя, а без имени стабильный `AutomationId`, а у элемента в фокусе вид.
/// Безымянные и без фокуса пропускаются (их не различить).
fn name_of(e: &UiElement, focused: bool) -> Option<String> {
    if !e.name.is_empty() {
        Some(e.name.to_string())
    } else if !e.automation_id.is_empty() {
        Some(format!("id:{}", e.automation_id))
    } else {
        focused.then(|| format!("{:?}", e.role).to_lowercase())
    }
}

/// Прочитать окно в нейтральные элементы.
///
/// # Errors
/// Не удалось прочитать список элементов, фокус или вопрос. Сбой чтения одного элемента не
/// ошибка: его состояние остаётся пустым.
pub fn nodes<H: UiHands>(
    hands: &H,
    window: WindowRef,
    deadline: Duration,
) -> Result<Vec<Node>, DesktopError> {
    let elements = hands.find(window, &UiQuery::new("", None))?;
    // Подписи могут совпадать даже у разных полей в одном окне. RuntimeId нужен
    // только для этого снимка, в факты и долгосрочную память он не попадает.
    let focused = hands.focused_runtime_id()?.and_then(|id| {
        if id.is_empty() {
            return None;
        }
        let mut found = elements
            .iter()
            .enumerate()
            .filter(|(_, e)| e.runtime_id == id);
        let (index, _) = found.next()?;
        found.next().is_none().then_some(index)
    });
    let dialog = hands.dialog_in_focus()?;
    // Порядок ЧТЕНИЯ: фокусный первым (чтобы не остаться без чтения при исчерпанном READ_CAP).
    // Порядок в ответе остаётся деревом окна: номера одноимённых элементов (`#2`) считаются по
    // нему, и перевод фокуса не должен их переставлять.
    let order: Vec<usize> = focused
        .into_iter()
        .chain((0..elements.len()).filter(|i| Some(*i) != focused))
        .collect();
    let mut slots: Vec<Option<Node>> = vec![None; elements.len()];
    let mut reads = 0;
    for i in order {
        let e = &elements[i];
        let k = kind(e.role, e.patterns);
        let has_focus = Some(i) == focused;
        let Some(name) = name_of(e, has_focus) else {
            continue;
        };
        if k == Kind::Other {
            continue;
        }
        let mut n = Node::new(k, &name);
        n.enabled = e.enabled;
        n.focused = has_focus && (k != Kind::Edit || !hands.focused_is_password().unwrap_or(true));
        // Непрочитанное это «неизвестно», а не «пропало»: у переключателей, элементов и полей
        // (значение читается только у поля в фокусе, у остальных оно всегда неизвестно).
        let may_be_unknown = matches!(k, Kind::Toggle | Kind::Item | Kind::Edit);
        let wants_read = matches!(k, Kind::Toggle | Kind::Item) || n.focused;
        n.unread = may_be_unknown;
        if wants_read && reads < READ_CAP {
            reads += 1;
            if let Ok(s) = hands.read(window, e, deadline) {
                n.on = s.toggle.map(alfred_desktop::ToggleState::is_on);
                n.selected = s.selected;
                n.expanded = s.expanded.map(|x| x == ExpandState::Expanded);
                if n.focused && k == Kind::Edit {
                    n.value = s.value.map(String::from);
                }
                // Прочитано: неизвестным остаётся только поле, чьё значение не отдалось.
                n.unread = k == Kind::Edit && n.value.is_none();
            }
        }
        slots[i] = Some(n);
    }
    let mut out: Vec<Node> = slots.into_iter().flatten().collect();
    if let Some(parts) = dialog {
        let texts: Vec<&str> = parts
            .iter()
            .filter(|p| p.role == UiRole::Text && !p.name.is_empty())
            .map(|p| &*p.name)
            .collect();
        let buttons: Vec<(&str, bool)> = parts
            .iter()
            .filter(|p| p.role == UiRole::Button)
            .map(|p| (&*p.name, true))
            .collect();
        push_modal(&mut out, &texts, &buttons);
    }
    Ok(out)
}

/// Вопрос как узлы: личность вопроса это ВСЕ его тексты и кнопки (первый текст бывает общим у
/// разных вопросов). Те же узлы второй раз не добавляются: фокусный вопрос виден и внутри окна,
/// и в списке окон процесса.
fn push_modal(out: &mut Vec<Node>, texts: &[&str], buttons: &[(&str, bool)]) {
    let title: String = texts.join(" / ").chars().take(200).collect();
    let seen = |out: &[Node], kind: Kind, name: &str| {
        out.iter()
            .any(|n| n.modal && n.kind == kind && n.name == name)
    };
    if !seen(out, Kind::Dialog, &title) {
        let mut d = Node::new(Kind::Dialog, &title);
        d.modal = true;
        out.push(d);
    }
    for (name, enabled) in buttons.iter().filter(|(n, _)| !n.is_empty()) {
        if !seen(out, Kind::Button, name) {
            let mut b = Node::new(Kind::Button, name);
            b.enabled = *enabled;
            b.modal = true;
            out.push(b);
        }
    }
}

/// Значение именованного поля напрямую, а не через фокус: цель «в B2 стоит 5» проверяется так,
/// когда фокус уже ушёл. `None`: поля нет, их несколько (не угадываем), значение не отдаётся
/// (пароль, нет образца) или чтение не удалось.
///
/// # Errors
/// Не удалось найти элементы окна.
pub fn value_of<H: UiHands>(
    hands: &H,
    window: WindowRef,
    name: &str,
    deadline: Duration,
) -> Result<Option<String>, DesktopError> {
    let mut found = hands
        .find(window, &UiQuery::new(name, None))?
        .into_iter()
        .filter(|e| e.name.as_ref() == name);
    let (Some(e), None) = (found.next(), found.next()) else {
        return Ok(None);
    };
    Ok(hands
        .read(window, &e, deadline)
        .ok()
        .and_then(|s| s.value)
        .map(String::from))
}

#[cfg(test)]
mod tests;

/// То же, но только если это окно впереди до и после чтения, и с отдельными окнами вопросов
/// этой программы (`Сохранить?` живёт в своём окне, а не внутри). Чужое окно впереди или смена
/// окна в середине чтения: `Ok(None)`, «не прочитано», факты из такого снимка не учатся.
///
/// # Errors
/// Не удалось прочитать окно или список окон.
pub fn nodes_checked<D: Desktop, H: UiHands>(
    desktop: &D,
    hands: &H,
    window: WindowRef,
    deadline: Duration,
) -> Result<Option<Vec<Node>>, DesktopError> {
    if desktop.foreground()? != Some(window) {
        return Ok(None);
    }
    let mut out = nodes(hands, window, deadline)?;
    for dw in desktop.dialogs_of(window.pid)? {
        let parts = hands.find(dw, &UiQuery::new("", None))?;
        let texts: Vec<&str> = parts
            .iter()
            .filter(|p| p.role == UiRole::Text && !p.name.is_empty())
            .map(|p| &*p.name)
            .collect();
        let buttons: Vec<(&str, bool)> = parts
            .iter()
            .filter(|p| p.role == UiRole::Button)
            .map(|p| (&*p.name, p.enabled))
            .collect();
        push_modal(&mut out, &texts, &buttons);
    }
    if desktop.foreground()? != Some(window) {
        return Ok(None);
    }
    Ok(Some(out))
}
