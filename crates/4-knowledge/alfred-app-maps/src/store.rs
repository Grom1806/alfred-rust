use std::fs;
use std::path::PathBuf;

use alfred_app_commands::PackBook;
use alfred_domain::AppId;

use crate::{AppMap, MapError};

mod wire;

/// Предел размера файла одной карты. Двоичный формат с общей таблицей строк держит пятьдесят
/// тысяч узлов в несколько сотен килобайт.
pub const MAX_MAP_BYTES: usize = 4 * 1024 * 1024;

/// Сколько файлов пакетов хозяина читаем и какого размера.
const MAX_PACK_FILES: usize = 32;
const MAX_PACK_BYTES: u64 = 256 * 1024;

fn io(e: &std::io::Error) -> MapError {
    MapError::Io(e.kind())
}

/// Хранилище карт: один двоичный файл `.alm` на программу в папке, путь которой задаёт вызывающий
/// (`%LOCALAPPDATA%\alfred\maps`). Старые `.json` ещё читаются.
#[derive(Debug, Clone)]
pub struct MapStore {
    dir: PathBuf,
}

impl MapStore {
    /// Хранилище в папке `dir` (создаётся при первой записи).
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// Папка хранилища.
    pub fn dir(&self) -> &std::path::Path {
        &self.dir
    }

    fn file(&self, app: &AppId) -> PathBuf {
        // `AppId` — только `a-z0-9-`, из имени нельзя выйти из папки.
        self.dir.join(format!("{app}.alm"))
    }

    fn legacy_file(&self, app: &AppId) -> PathBuf {
        self.dir.join(format!("{app}.json"))
    }

    /// Сохранить карту атомарно (временный файл и переименование). Если JSON больше
    /// [`MAX_MAP_BYTES`], хвост узлов отбрасывается: предки идут раньше, дерево остаётся целым.
    pub fn save(&self, map: &AppMap) -> Result<(), MapError> {
        let mut map = map.clone();
        let json = loop {
            let json = wire::encode(&map);
            if json.len() <= MAX_MAP_BYTES {
                break json;
            }
            if map.nodes.is_empty() {
                return Err(MapError::TooLarge);
            }
            // Отбрасываем десятую часть (не меньше одного узла) и считаем заново.
            let keep = map.nodes.len() - map.nodes.len().div_ceil(10);
            map.nodes.truncate(keep);
        };
        fs::create_dir_all(&self.dir).map_err(|e| io(&e))?;
        let target = self.file(&map.app);
        // Карту одной программы пишут и чтение окна, и фоновое изучение, каждое в своём потоке.
        alfred_app_commands::write_atomic(&target, &json).map_err(|e| io(&e))?;
        // Старый файл больше не нужен: иначе он устареет и однажды окажется «новее» по ошибке.
        let _ = fs::remove_file(self.legacy_file(&map.app));
        Ok(())
    }

    /// Пакеты команд программ: встроенные и дополнения хозяина из `<папка карт>/packs/*.json`
    /// (одна программа или несколько в файле не бывает: файл — один пакет). Читается один раз
    /// при старте. Пакет хозяина с тем же `app` переопределяет команды по `id`, новый `app`
    /// добавляется. Битый, слишком большой или лишний файл пропускается, а не роняет запуск.
    pub fn load_packs(&self) -> PackBook {
        let mut book = PackBook::builtin_owned();
        let Ok(entries) = fs::read_dir(self.dir.join("packs")) else {
            return book;
        };
        let mut files: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "json"))
            .collect();
        files.sort();
        for path in files.into_iter().take(MAX_PACK_FILES) {
            let small = fs::metadata(&path).is_ok_and(|m| m.len() <= MAX_PACK_BYTES);
            if let Some(json) = small.then(|| fs::read_to_string(&path).ok()).flatten() {
                let _ = book.overlay(&json);
            }
        }
        book
    }

    /// Имена программ с картами в папке (по файлам, без чтения содержимого), по алфавиту.
    pub fn apps(&self) -> Vec<AppId> {
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        let mut apps: Vec<AppId> = entries
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "alm" || x == "json"))
            .filter_map(|p| p.file_stem()?.to_str().and_then(AppId::new))
            .collect();
        apps.sort_by(|a, b| a.as_str().cmp(b.as_str()));
        apps.dedup();
        apps
    }

    /// Загрузить карту программы; `None` — карты нет.
    pub fn load(&self, app: &AppId) -> Result<Option<AppMap>, MapError> {
        let map = match Self::read(&self.file(app))? {
            Some(bytes) => wire::decode(&bytes).ok_or(MapError::Corrupt)?,
            None => match Self::read(&self.legacy_file(app))? {
                Some(bytes) => {
                    let mut map = serde_json::from_slice(&bytes).map_err(|_| MapError::Corrupt)?;
                    crate::learn::forget_documents(&mut map);
                    map
                }
                None => return Ok(None),
            },
        };
        // Файл чужой программы под этим именем не принимаем.
        (map.app == *app)
            .then_some(Some(map))
            .ok_or(MapError::Corrupt)
    }

    fn read(path: &std::path::Path) -> Result<Option<Vec<u8>>, MapError> {
        let meta = match fs::metadata(path) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(io(&e)),
        };
        if meta.len() > MAX_MAP_BYTES as u64 {
            return Err(MapError::TooLarge);
        }
        fs::read(path).map(Some).map_err(|e| io(&e))
    }
}
