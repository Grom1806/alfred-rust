//! Что сейчас с элементами экрана: включено ли, выбрано ли, что вписано в поле. Без этого мозг
//! выключал «Жирный», который хозяин просил включить, и не мог сказать, какой режим выбран.
//!
//! Спрашиваются только элементы, которые мозг увидит. Вписанное показывается коротко. Пароль руки
//! не читают вовсе, а о номере, почте, ключе, файле хозяина и поле на странице браузера говорится
//! лишь, что поле заполнено.

use std::time::Duration;

use alfred_desktop::{Desktop, ElementState, ToggleState, UiElement, UiRole, normalize};
use alfred_domain::WindowRef;

use super::clean;
use super::elements::Cand;
use super::error::veiled;
use super::props::secret_like;
use crate::{Clock, Executor, IntentLog};

/// Срок на все вопросы вместе: кого не успели спросить, идёт без пометки.
const WAIT: Duration = Duration::from_millis(150);
/// Знаков из поля: узнать, что в нём, хватает начала.
const VALUE_CHARS: usize = 40;

/// Бывает ли у такого элемента состояние.
const fn has_state(role: UiRole) -> bool {
    !matches!(role, UiRole::Text | UiRole::Hyperlink | UiRole::Document)
}

/// Пометка после имени элемента; `on_page`: он стоит на странице браузера.
fn mark(state: &ElementState, name: &str, on_page: bool) -> String {
    let mut out = match state.toggle {
        Some(ToggleState::On) => ", вкл".to_owned(),
        Some(ToggleState::Off) => ", выкл".to_owned(),
        Some(ToggleState::Indeterminate) | None => String::new(),
    };
    if state.selected == Some(true) {
        out.push_str(", выбрано");
    }
    let Some(value) = state.value.as_deref().filter(|v| !v.trim().is_empty()) else {
        return out;
    };
    let line = format!("{name}: {value}");
    if on_page || secret_like(value) || veiled(&line) != line {
        out.push_str(", заполнено");
    } else if normalize(value) != normalize(name) {
        out.push_str(" = «");
        out.push_str(&clean(value, VALUE_CHARS));
        out.push('»');
    }
    out
}

impl<D: Desktop, C: Clock, L: IntentLog> Executor<D, C, L> {
    /// Пометки к элементам `kept` окна, по порядку. Пустой список: спросить не у кого.
    pub(super) fn marks(
        &self,
        window: Option<WindowRef>,
        all: &[UiElement],
        kept: &[&Cand],
        on_page: bool,
    ) -> Vec<String> {
        let (Some(hands), Some(window)) = (self.hands.as_deref(), window) else {
            return Vec::new();
        };
        let (places, asked): (Vec<usize>, Vec<UiElement>) = kept
            .iter()
            .enumerate()
            .filter(|(_, c)| has_state(c.role))
            .filter_map(|(i, c)| Some((i, all.iter().find(|e| e.runtime_id == c.id)?.clone())))
            .unzip();
        let mut marks = vec![String::new(); kept.len()];
        for (i, state) in places.into_iter().zip(hands.states(window, &asked, WAIT)) {
            if let Some(state) = state {
                marks[i] = mark(&state, &kept[i].name, on_page);
            }
        }
        marks
    }
}
