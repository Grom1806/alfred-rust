//! «Материя»: всё, что показывает Альфред, собирается из точек поверх экрана.
//!
//! Отдельная программа рядом с Альфредом: ни от чего в нём она не зависит, а он говорит ей строками,
//! что показывать.
//!
//! Что за что отвечает:
//! - [`scene`]: описание сцены, короткий JSON, который пишет мозг;
//! - [`shape`]: простые тела, из которых сложены фигуры;
//! - [`sketch`]: картина, которую мозг пишет строками, и запас готовых вещей для неё;
//! - [`cloud`]: точки на поверхности фигур, волны и листа;
//! - [`rig`] и [`mood`]: движения частей и то, чем собеседник занят в беседе;
//! - [`form`] и [`flow`]: что где стоит и как одно перетекает в другое;
//! - [`stage`]: состояние сцены и ответ на вопрос, нужен ли следующий кадр;
//! - [`live`]: лицо Альфреда, показывает его дела по строкам из ввода;
//! - `show` (только Windows): проба, играет сцену по шагам;
//! - `layer` и `sys` (только Windows): кадр целиком, прозрачное окно, видеокарта, буквы.
#![cfg_attr(test, allow(clippy::unwrap_used))]
// Числа здесь описывают экран и точки на нём: до миллиона, без денег и адресов. Потеря младших
// разрядов меньше сотой точки экрана, а проверка каждого перевода спрятала бы сами формулы.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::many_single_char_names
)]

pub mod cloud;
mod dice;
pub mod flow;
pub mod form;
#[cfg(windows)]
mod layer;
pub mod live;
pub mod math;
pub mod mood;
#[cfg(windows)]
mod report;
pub mod rig;
pub mod scene;
pub mod script;
pub mod shape;
#[cfg(windows)]
mod show;
pub mod sketch;
pub mod sound;
pub mod stage;
#[cfg(windows)]
mod sys;
#[cfg(any(windows, test))]
mod worker;

#[cfg(windows)]
pub use layer::ShowError;
#[cfg(windows)]
pub use report::Report;
#[cfg(windows)]
pub use show::{Options, play};
