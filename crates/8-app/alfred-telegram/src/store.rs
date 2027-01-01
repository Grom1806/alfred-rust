//! Где лежит привязанный чат: один файл с числом. Запись через временный файл.

use std::io;
use std::path::{Path, PathBuf};

/// Файл привязки.
pub struct ChatStore(PathBuf);

impl ChatStore {
    /// Файл `telegram-chat` в папке данных.
    #[must_use]
    pub fn in_dir(dir: &Path) -> Self {
        Self(dir.join("telegram-chat"))
    }

    /// Привязанный чат; плохой или пустой файл считается «не привязан».
    #[must_use]
    pub fn load(&self) -> Option<i64> {
        std::fs::read_to_string(&self.0)
            .ok()?
            .trim()
            .parse()
            .ok()
            .filter(|&c| c != 0)
    }

    /// Сохраняет чат.
    ///
    /// # Errors
    /// Ошибка записи.
    pub fn save(&self, chat: i64) -> io::Result<()> {
        if let Some(dir) = self.0.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = self.0.with_extension("tmp");
        std::fs::write(&tmp, chat.to_string())?;
        std::fs::rename(&tmp, &self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_garbage() {
        let dir = std::env::temp_dir().join(format!("alfred-tg-store-{}", std::process::id()));
        let s = ChatStore::in_dir(&dir);
        assert_eq!(s.load(), None);
        s.save(-5).unwrap();
        assert_eq!(s.load(), Some(-5));
        std::fs::write(dir.join("telegram-chat"), "мусор").unwrap();
        assert_eq!(s.load(), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
