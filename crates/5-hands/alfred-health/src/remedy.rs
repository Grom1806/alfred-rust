//! Исполнение починок без админа. Единственное действие — открыть страницу «Параметров» из
//! закрытого списка `SettingsPage`; произвольные адреса и команды сюда не попадают.

use std::process::{Command, Stdio};

use crate::model::{Remedy, SettingsPage};

/// Что получилось.
#[derive(Debug, PartialEq, Eq)]
pub enum Applied {
    /// Страница открыта.
    Opened(SettingsPage),
    /// Это шаг для хозяина: показать текст.
    Guide(&'static str),
}

/// Выполняет починку. Открытие страницы идёт через `explorer.exe` по полному пути из `SystemRoot`.
pub fn apply(remedy: Remedy) -> std::io::Result<Applied> {
    match remedy {
        Remedy::Guide(text) => Ok(Applied::Guide(text)),
        Remedy::OpenSettings(page) => {
            let root = std::env::var_os("SystemRoot").ok_or_else(|| {
                std::io::Error::new(std::io::ErrorKind::Unsupported, "только Windows")
            })?;
            let mut exe = std::path::PathBuf::from(root);
            exe.push("explorer.exe");
            let mut cmd = Command::new(exe);
            cmd.arg(page.uri())
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            alfred_env::scrub_all_secrets(&mut cmd);
            cmd.spawn().map(|_| Applied::Opened(page))
        }
    }
}
