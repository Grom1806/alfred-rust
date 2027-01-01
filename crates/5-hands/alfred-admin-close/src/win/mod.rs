//! Помощник на Windows: канал, сама программа, установка и сторона Альфреда.

pub mod client;
pub mod server;
pub mod setup;
mod sys;

use std::path::PathBuf;

/// Папка в Program Files. Помощник старого Альфреда лежит отдельно (`AlfredAdminHelper`).
const DIR: &str = "AlfredCloseHelper";
/// Файл помощника.
const EXE: &str = "alfred-admin-helper.exe";
/// Имя задачи планировщика.
const TASK: &str = "Alfred Close Helper";

/// Папка установленного помощника: писать в неё можно только с правами администратора.
fn home() -> Option<PathBuf> {
    Some(sys::program_files()?.join(DIR))
}

/// Канал этого пользователя.
fn pipe_name() -> Option<String> {
    Some(format!(r"\\.\pipe\AlfredCloseHelper-{}", sys::my_sid()?))
}
