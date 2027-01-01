//! Мозг в сборе: порядок моделей, память хозяина в подсказке, взгляд на снимок, самопроверка.

#[cfg(all(any(windows, test), feature = "brain"))]
mod ahead;
#[cfg(feature = "brain")]
pub(crate) mod asked;
#[cfg(feature = "brain")]
pub(crate) mod brain;
#[cfg(feature = "brain")]
pub(crate) mod config;
#[cfg(feature = "brain")]
pub(crate) mod lively;
#[cfg(all(windows, feature = "brain"))]
pub(crate) mod look;
#[cfg(feature = "brain")]
pub(crate) mod memory_ctx;
#[cfg(feature = "brain")]
pub(crate) mod own_claude;
#[cfg(feature = "brain")]
pub(crate) mod programs;
#[cfg(feature = "brain")]
pub(crate) mod quick_facts;
#[cfg(all(windows, feature = "brain"))]
pub(crate) mod self_check;
#[cfg(feature = "brain")]
mod talker_ctx;
#[cfg(feature = "brain")]
pub(crate) mod web_ahead;
#[cfg(feature = "brain")]
pub(crate) mod web_answer;
#[cfg(feature = "brain")]
mod web_find;
