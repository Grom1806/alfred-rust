//! Живой показ: материя как лицо Альфреда. Он пишет строки, она показывает, что он делает.
//!
//! Живёт отдельной программой: если откажет видеокарта, замолчит только лицо.

mod alarm;
mod answer;
mod carry;
mod cast;
mod deed;
#[cfg(windows)]
mod face;
mod hall;
mod icons;
mod line;
mod notes;
mod play;
mod reel;
mod sign;

use serde::Serialize;

pub use alarm::{Answer, Gate, Key, Red, Said, Spark, Strip, Warning, corner};
pub use carry::{Carried, GRAB, Grasp, Hold, Promise, Word};
pub use cast::{
    BRISK, LEAVES, PROMPT, Role, Room, SITS_DOWN, hold, patience, role, seen_for, stays, swell,
    yields,
};
#[cfg(windows)]
pub use face::{LiveOptions, live};
pub use hall::{Hall, Place};
pub use line::{Alarm, Deed, Inbox, Wish};
pub use notes::{Look, Note};
pub use play::{Cue, Desk, Paper, Play};
pub use reel::Reel;
pub use sign::{Mark, Sign};

/// Строка вывода: чем лицо отвечает Альфреду.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum Reply {
    /// О красной строке или красном окне.
    Alarm(Answer),
    /// Об окне, которое руки собрались везти.
    Window(Word),
}
