//! Мастерство в программе с листом: Альфред сам узнаёт, что делают её инструменты, и рисует ими.
//!
//! - [`learn`]: опыты на своём чистом листе. Инструмент берётся, проводится одно движение, лист
//!   снимается до и после, и [`effect`] решает, что инструмент делает;
//! - [`toolbox`]: что узнали, записью на диск: второй раз опыты не нужны;
//! - [`objects`]: рисунок объектами и слоями, как его называет мозг;
//! - [`perform`]: объекты по порядку, выученными инструментами: контур, заливка, кисть.
//!
//! Имён программ и инструментов в решениях нет: инструмент узнаётся по следу на листе. Слова нужны
//! только чтобы не трогать опасное и то, что меняет сам лист.

// Стороны листа не больше нескольких тысяч пикселей.
#![allow(clippy::cast_possible_wrap)]

mod choose;
mod desk;
pub mod effect;
pub mod learn;
pub mod objects;
pub mod perform;
mod shapes;
mod spread;
pub mod studio;
pub mod toolbox;

#[cfg(test)]
mod fake;
#[cfg(test)]
mod tests;

pub use desk::{Assignment, Outcome, ROUNDS, Review, Show, craft_in};
pub use effect::Effect;
pub use learn::{Lesson, study};
pub use objects::{Object, Picture};
pub use perform::{Craft, Done};
pub use studio::{Studio, Took};
pub use toolbox::{Learned, Toolbox};
