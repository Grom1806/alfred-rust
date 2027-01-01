//! Токен бота: не печатается, затирается при удалении, источник известен.

use crate::error::TgError;

/// Откуда взят токен. Печатается только это, значение — никогда.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenSource {
    /// Переменная окружения `ALFRED_TG_TOKEN`.
    Env,
    /// Диспетчер учётных данных старого Альфреда.
    OldAlfredKeyring,
}

impl TokenSource {
    /// Короткое имя источника для строки запуска.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Env => "переменная ALFRED_TG_TOKEN",
            Self::OldAlfredKeyring => "Диспетчер учётных данных (старый Альфред)",
        }
    }
}

/// Токен бота. `Debug` скрывает значение.
pub struct Token(Box<[u8]>);

impl Token {
    /// Проверяет форму `<цифры>:<буквы, цифры, _ и ->` и берёт значение.
    /// Строгая форма заодно не даёт подсунуть в адрес запроса лишние символы.
    ///
    /// # Errors
    /// [`TgError::BadToken`], если форма другая.
    pub fn new(value: &str) -> Result<Self, TgError> {
        let value = value.trim();
        let ok = value.len() <= 128
            && value.split_once(':').is_some_and(|(id, secret)| {
                !id.is_empty()
                    && id.bytes().all(|b| b.is_ascii_digit())
                    && secret.len() >= 20
                    && secret
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            });
        if ok {
            Ok(Self(value.as_bytes().into()))
        } else {
            Err(TgError::BadToken)
        }
    }

    /// Значение для адреса запроса. Только внутри крейта.
    pub(crate) fn as_str(&self) -> &str {
        // Проверено в `new`: только ASCII.
        std::str::from_utf8(&self.0).unwrap_or("")
    }
}

impl std::fmt::Debug for Token {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Token(***)")
    }
}

impl Drop for Token {
    fn drop(&mut self) {
        self.0.fill(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_bot_token_shape_and_hides_it() {
        let good = "123456789:AAH_abcdefghijklmnopqrstuvwxyz-12";
        let t = Token::new(&format!("  {good}\n")).unwrap();
        assert_eq!(t.as_str(), good);
        assert_eq!(format!("{t:?}"), "Token(***)");
        for bad in [
            "",
            "abc",
            "12:short",
            "1:AAAAAAAAAAAAAAAAAAAAAAAA/../x",
            ":AAAAAAAAAAAAAAAAAAAAAAAAA",
        ] {
            assert!(Token::new(bad).is_err(), "{bad}");
        }
    }
}
