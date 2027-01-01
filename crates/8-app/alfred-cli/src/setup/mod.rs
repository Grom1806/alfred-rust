//! Каркас запуска: стол, движок хода, папки данных, журнал, вывод строк.

#[cfg(windows)]
pub(crate) mod apps;
pub(crate) mod data;
pub(crate) mod desktop;
pub(crate) mod engine;
pub(crate) mod log;
#[cfg(any(windows, test))]
pub(crate) mod os_settings;
pub(crate) mod out;
pub(crate) mod timing;
pub(crate) mod tokens;
