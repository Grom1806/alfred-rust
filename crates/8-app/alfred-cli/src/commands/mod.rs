//! Команды программы: по файлу на флаг, плюс чтение фраз и мосты.

#[cfg(feature = "brain")]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) mod ahead;
pub(crate) mod bank;
pub(crate) mod draw;
pub(crate) mod excel_memory;
pub(crate) mod figma;
pub(crate) mod health;
pub(crate) mod maps;
#[cfg(feature = "brain")]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) mod named;
pub(crate) mod office;
#[cfg(windows)]
pub(crate) mod office_bench;
mod office_check;
#[cfg(all(windows, feature = "brain"))]
mod office_deck;
pub(crate) mod office_exam;
pub(crate) mod office_learn;
#[cfg(all(windows, feature = "brain"))]
pub(crate) mod office_parts;
#[cfg(feature = "brain")]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) mod office_save;
#[cfg(all(windows, feature = "brain"))]
pub(crate) mod office_seen;
pub(crate) mod passport;
pub(crate) mod plan_run;
#[cfg(windows)]
pub(crate) mod read_canvas;
pub(crate) mod repl;
#[cfg(windows)]
pub(crate) mod see;
pub(crate) mod status;
pub(crate) mod tasks;
pub(crate) mod telegram;
