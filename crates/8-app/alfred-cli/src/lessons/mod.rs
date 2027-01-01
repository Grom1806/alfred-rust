//! Уроки и изучение программ: свой пробный лист, практика, карта, школа команд.

pub(crate) mod explore;
#[cfg(any(windows, test))]
pub(crate) mod learn;
#[cfg(all(any(windows, test), feature = "brain"))]
pub(crate) mod learn_app;
#[cfg(all(any(windows, test), feature = "brain"))]
#[cfg_attr(not(windows), allow(dead_code))] // подключают только на Windows
pub(crate) mod leaves;
#[cfg(windows)]
pub(crate) mod own_sheet;
#[cfg(all(windows, feature = "brain"))]
pub(crate) mod practice;
pub(crate) mod school;
#[cfg(all(windows, feature = "brain"))]
pub(crate) mod solo;
#[cfg(all(windows, feature = "brain"))]
pub(crate) mod working;
