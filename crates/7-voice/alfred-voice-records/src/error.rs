//! Ошибки банка: типизированные, без текстов хозяина.

/// Что может пойти не так на диске.
#[derive(Debug, thiserror::Error)]
pub enum BankError {
    /// Ввод-вывод; вид ошибки без пути и содержимого.
    #[error("диск банка голоса: {0:?}")]
    Io(std::io::ErrorKind),
    /// Подпись не собралась в строку.
    #[error("подпись не записалась")]
    Encode,
}

impl From<std::io::Error> for BankError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e.kind())
    }
}
