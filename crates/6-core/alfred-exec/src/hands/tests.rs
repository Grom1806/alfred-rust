//! Тесты рук: поздняя кнопка не берётся из чужого документа.

#![allow(clippy::expect_used)]

use alfred_desktop::FakeDesktop;

use super::*;
use crate::{ExecConfig, ManualClock, MemoryIntentLog};

/// Поздней кнопки ждём в своём окне и в новом, но не в другом открытом документе.
#[test]
fn a_late_button_is_not_taken_from_another_open_document() {
    let word = || AppId::new("word").expect("каноническое имя");
    let d = FakeDesktop::new();
    let began = d.add_window(word());
    let other = d.add_sibling(began, word());
    d.set_foreground(began);
    let ex = Executor::new(
        &d,
        ManualClock::new(),
        MemoryIntentLog::new(),
        ExecConfig::default(),
    );
    let waiting = Waiting::new(&ex, began);
    assert_eq!(waiting.window(&ex, None).ok(), Some(began));
    d.set_foreground(other);
    assert_eq!(waiting.window(&ex, None).ok(), None);
    let opened = d.add_sibling(began, word());
    d.set_foreground(opened);
    assert_eq!(waiting.window(&ex, None).ok(), Some(opened));
}
