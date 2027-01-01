//! Ошибки запуска мозга. Тексты хозяина, ответы и значения ключей в ошибки не попадают.

use alfred_claude::{BrainError, ErrorKind};
use thiserror::Error;

/// Ошибка запуска или чтения мозга любого провайдера.
#[derive(Debug, Error)]
pub enum ModelError {
    /// Внешнюю программу не удалось запустить.
    #[error("не удалось запустить {program}: {source}")]
    Spawn {
        /// Имя программы.
        program: &'static str,
        /// Причина.
        #[source]
        source: std::io::Error,
    },
    /// Ошибка ввода-вывода.
    #[error("ошибка ввода-вывода: {0}")]
    Io(#[from] std::io::Error),
    /// Ключ в переменной окружения не задан. Значение ключа нигде не хранится.
    #[error("переменная окружения {0} с ключом не задана")]
    MissingKey(Box<str>),
    /// Адрес сервера не разобрался.
    #[error("неверный адрес сервера")]
    BadUrl,
    /// Ни один провайдер не подошёл: все на отдыхе, пропущены по приватности или не запустились.
    #[error("нет доступного мозга")]
    NoProvider,
    /// Все на отдыхе после отказа: кто и почему отказал последним.
    #[error("мозг отдыхает после отказа ({0})")]
    Unavailable(Box<str>),
    /// В гонку допускаются только подписки: платный ключ и облако в ней не участвуют.
    #[error("в гонку допускаются только подписки")]
    NotRaceable,
    /// Ошибка из `alfred-claude` (Claude CLI).
    #[error(transparent)]
    Brain(#[from] BrainError),
}

impl ModelError {
    /// Вид ошибки для маршрутизатора: от него зависит, надолго ли провайдер отдыхает.
    #[must_use]
    pub fn kind(&self) -> ErrorKind {
        match self {
            Self::MissingKey(_) => ErrorKind::Auth,
            _ => ErrorKind::Other,
        }
    }
}

/// Грубая классификация текста сообщения об ошибке внешней программы (без регистра).
#[must_use]
pub(crate) fn classify_message(text: &str) -> ErrorKind {
    let t = text.to_ascii_lowercase();
    let any = |keys: &[&str]| keys.iter().any(|k| t.contains(k));
    if any(&[
        "rate limit",
        "429",
        "usage limit",
        "quota",
        "too many requests",
    ]) {
        ErrorKind::RateLimited
    } else if any(&["overloaded", "503", "529", "unavailable"]) {
        ErrorKind::Overloaded
    } else if any(&[
        "401",
        "unauthorized",
        "not logged in",
        "login",
        "api key",
        "authentication",
    ]) {
        ErrorKind::Auth
    } else {
        ErrorKind::Other
    }
}
