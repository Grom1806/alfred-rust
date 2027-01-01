//! Защита: три уровня, решение по каждому действию, согласие на конкретное действие.
//!
//! Решение — чистая функция без ввода-вывода: [`Policy::decide`]. Согласие хозяина
//! привязано к точному отпечатку действия, разовое и с сроком ([`ConsentBook`]).

mod consent;
mod engine;

pub use consent::{ConsentBook, ConsentError};
pub use engine::{Around, Policy};
