//! Что окна помнят между запусками: небольшие записи JSON в папке данных Альфреда.

use std::io;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde::de::DeserializeOwned;

/// Папка с записями окон.
#[derive(Clone, Debug)]
pub struct Store {
    home: PathBuf,
}

impl Store {
    /// Записи лежат в подпапке `panes` этой папки.
    pub fn new(data: &Path) -> Self {
        Self {
            home: data.join("panes"),
        }
    }

    /// Сюда складывается то, что можно посчитать заново.
    pub fn waves(&self) -> PathBuf {
        self.home.join("waves")
    }

    /// Прочитать запись. Нет её или она испорчена: окно начинает с обычного.
    pub fn read<T: DeserializeOwned + Default>(&self, name: &str) -> T {
        std::fs::read(self.path(name))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    /// Записать. Прежняя запись остаётся целой, пока новая не легла на диск полностью.
    ///
    /// # Errors
    /// Папку нельзя создать или в неё нельзя писать.
    pub fn write<T: Serialize>(&self, name: &str, value: &T) -> io::Result<()> {
        let path = self.path(name);
        let next = path.with_extension("next");
        std::fs::create_dir_all(&self.home)?;
        std::fs::write(&next, serde_json::to_vec(value)?)?;
        std::fs::rename(next, path)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.home.join(format!("{name}.json"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spoiled_note_does_not_stop_the_window() {
        let home = std::env::temp_dir().join(format!("alfred-store-{}", std::process::id()));
        let store = Store::new(&home);
        store.write("places", &vec![1, 2, 3]).unwrap();
        assert_eq!(store.read::<Vec<u8>>("places"), [1, 2, 3]);
        std::fs::write(home.join("panes/places.json"), b"[1, 2").unwrap();
        assert_eq!(store.read::<Vec<u8>>("places").len(), 0);
        std::fs::remove_dir_all(home).unwrap();
    }
}
