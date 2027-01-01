//! Из чего собрано любое окно.
//!
//! Окно не хранит кнопок и надписей: каждый кадр оно описывает себя заново в [`Scene`], а [`Ui`]
//! помнит между кадрами только то, что движется, и где палец. Пока ничего не движется, кадров нет.

mod alphabet;
mod caret;
mod digits;
pub(crate) mod dress;
mod edit;
mod icons;
mod keys;
mod scene;
mod signs;
mod space;
mod steps;
mod ui;
mod widgets;

pub use digits::{Digits, grains};
pub use edit::{EditAsk, Edited};
pub use icons::Icon;
#[cfg(windows)]
pub(crate) use keys::join_halves;
pub use keys::{Key, Walk};
pub use scene::{Dot, Ink, Letter, Letters, Mark, Scene, Side, Style};
pub use space::{Rect, ease, mix, rest, smooth, spread};
pub use ui::{Cursor, Grip, Hands, Id, Press, Touch, Ui};
pub use widgets::SliderAsk;
