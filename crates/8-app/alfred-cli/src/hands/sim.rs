//! Папка симуляции: без `--real` файлы, их индекс, корзина и память отдельные от хозяйских.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use alfred_exec::FileHands;
use alfred_files::{BuildOptions, FilesError, Guard, IndexService, KnownFolder, Recycled, Shell};

use super::files::FsHands;

/// Кому показать файл или папку, которые просят открыть.
pub(crate) type Opens = Arc<dyn Fn(&Path) + Send + Sync>;

/// Корень симуляции: внутри папки данных, без неё во временной папке.
pub(crate) struct Profile(PathBuf);

impl Profile {
    pub(crate) fn new(data: Option<&Path>) -> Self {
        Self(data.map_or_else(
            || std::env::temp_dir().join("alfred-sim"),
            |d| d.join("sim"),
        ))
    }

    pub(crate) fn memory(&self) -> PathBuf {
        self.0.join("memory")
    }

    fn trash(&self) -> PathBuf {
        self.0.join("trash")
    }

    fn index_cache(&self) -> PathBuf {
        self.0.join("files.json")
    }

    /// «Известные папки» симуляции; хозяйских среди них нет.
    pub(crate) fn folders(&self) -> Vec<(KnownFolder, PathBuf)> {
        KnownFolder::ALL
            .into_iter()
            .map(|f| (f, self.0.join("files").join(format!("{f:?}"))))
            .collect()
    }

    /// Файловая служба целиком внутри симуляции. Папку создать не вышло - файлов нет.
    pub(crate) fn open_files(&self) -> Option<Arc<dyn FileHands>> {
        Some(Arc::new(self.files(None)?))
    }

    /// То же, но открытое показывается через `opens`.
    pub(crate) fn files(&self, opens: Option<Opens>) -> Option<FsHands<SimShell>> {
        let folders = self.folders();
        for (_, p) in &folders {
            if let Err(e) = std::fs::create_dir_all(p) {
                eprintln!("папка симуляции не создана: {}", e.kind());
                return None;
            }
        }
        let roots: Vec<PathBuf> = folders.iter().map(|(_, p)| p.clone()).collect();
        let guard = Guard::from_env(&roots);
        let index =
            match IndexService::spawn(roots, Some(self.index_cache()), BuildOptions::default()) {
                Ok(i) => i,
                Err(e) => {
                    eprintln!("индекс файлов не запустился: {e}");
                    return None;
                }
            };
        let mut shell = SimShell::new(self.trash());
        shell.opens = opens;
        let log = self.0.join("each");
        Some(FsHands::new(guard, shell, index, folders).with_each_log(log))
    }
}

/// Оболочка симуляции: сама ничего не открывает, а корзина - своя папка, не Корзина Windows.
pub(crate) struct SimShell {
    trash: PathBuf,
    opens: Option<Opens>,
    /// Что убрано в эту корзину за запуск (для «верни из корзины»).
    items: std::sync::Mutex<Vec<Recycled>>,
}

impl SimShell {
    fn new(trash: PathBuf) -> Self {
        Self {
            trash,
            opens: None,
            items: std::sync::Mutex::default(),
        }
    }
}

fn io(op: &'static str) -> impl FnOnce(std::io::Error) -> FilesError {
    move |e| FilesError::Io { op, kind: e.kind() }
}

impl Shell for SimShell {
    fn open(&self, path: &Path) -> Result<(), FilesError> {
        if let Some(opens) = &self.opens {
            opens(path);
        }
        Ok(())
    }

    fn reveal(&self, path: &Path) -> Result<(), FilesError> {
        path.parent().map_or(Ok(()), |folder| self.open(folder))
    }

    fn recycle(&self, path: &Path) -> Result<Recycled, FilesError> {
        std::fs::create_dir_all(&self.trash).map_err(io("trash_dir"))?;
        let name = path.file_name().ok_or(FilesError::InvalidName)?;
        // Номер впереди имени: занятое не перезаписывается.
        let mut n = 1_u32;
        let slot = loop {
            let mut file = std::ffi::OsString::from(format!("{n}-"));
            file.push(name);
            let slot = self.trash.join(file);
            if !slot.exists() {
                break slot;
            }
            n += 1;
        };
        std::fs::rename(path, &slot).map_err(io("recycle"))?;
        let rec = Recycled {
            original: path.to_path_buf(),
            stored: Some(slot),
            deleted_at: None,
        };
        self.items
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(rec.clone());
        Ok(rec)
    }

    fn trash_items(&self) -> Result<Vec<Recycled>, FilesError> {
        let mut items = self
            .items
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        items.retain(|r| r.stored.as_deref().is_some_and(Path::exists));
        Ok(items)
    }

    fn restore(&self, rec: &Recycled) -> Result<PathBuf, FilesError> {
        let stored = rec
            .stored
            .as_ref()
            .ok_or(FilesError::UndoImpossible("место в корзине неизвестно"))?;
        if rec.original.exists() {
            return Err(FilesError::UndoImpossible(
                "на прежнем месте уже что-то лежит",
            ));
        }
        std::fs::rename(stored, &rec.original).map_err(io("restore"))?;
        Ok(rec.original.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simulation_keeps_files_index_trash_and_memory_inside_its_profile() {
        let data = std::env::temp_dir().join(format!("alfred-sim-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let p = Profile::new(Some(&data));
        let root = data.join("sim");
        for (folder, path) in p.folders() {
            assert!(path.starts_with(&root), "{folder:?}");
            assert_ne!(Some(path), folder.resolve(), "{folder:?}");
        }
        for path in [p.memory(), p.trash(), p.index_cache()] {
            assert!(path.starts_with(&root), "{}", path.display());
        }
        assert!(Profile::new(None).0.starts_with(std::env::temp_dir()));

        let kit = crate::hands::Kit::open(false, Some(&data));
        assert!(kit.files.is_some() && kit.memory.is_some());
        assert!(p.memory().is_dir(), "память открыта в симуляции");
        assert!(!data.join("memory").exists(), "настоящую память не трогаем");

        // Удаление идёт в свою корзину и возвращается оттуда.
        let file = p.folders()[0].1.join("a.txt");
        std::fs::write(&file, "x").unwrap();
        let shell = SimShell::new(p.trash());
        let gone = shell.recycle(&file).unwrap();
        assert!(!file.exists() && gone.stored.as_ref().unwrap().starts_with(&root));
        shell.restore(&gone).unwrap();
        assert!(file.is_file());
        drop(kit);
        let _ = std::fs::remove_dir_all(&data);
    }
}
