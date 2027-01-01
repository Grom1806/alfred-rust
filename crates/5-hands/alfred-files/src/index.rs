//! Индекс имён файлов (не содержимого) с инкрементальным обновлением по mtime папок.
//!
//! Приватность: имена файлов - данные хозяина. Индекс живёт только на диске хозяина
//! (`files.json`), `Debug` показывает лишь счётчики, а имена нельзя отправлять бесплатным
//! облачным моделям.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt;
use std::fs;
use std::io::{BufWriter, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use alfred_fuzzy::phonetic_key;
use serde::{Deserialize, Serialize};

use crate::error::FilesError;
use crate::kind::Kind;
use crate::pathutil::{clean, same_name, starts_with};

/// Версия формата кэша: при несовпадении кэш выбрасывается. 2: у записи имя вместо полного пути.
const CACHE_VERSION: u32 = 2;
/// Папка с таким именем внутри: перед нами исходники программы.
const PROJECT_MARK: &str = ".git";
/// Сколько уровней исходников идёт в индекс: сам проект и его папки. Корни хозяина («Документы»)
/// исходниками не считаются, даже если в них завели `.git`. Глубже хозяин голосом ничего
/// не ищет, а копии одного проекта 23.12 заняли три четверти индекса и вытеснили «Загрузки».
const PROJECT_DEPTH: usize = 1;
/// Столько записей берётся из одной папки. Тысячи кадров или значков хозяин по имени не просит, а
/// место документов они занимают: папки, документы, звук, видео, архивы и всё крупное остаются, из
/// прочего самое новое.
const MAX_IN_FOLDER: usize = 1_000;
/// С этого размера, байт, файл остаётся всегда: иначе «самый большой файл» назвал бы не тот.
const BIG: u64 = 10_000_000;
/// На столько просмотр одной папки может превысить предел: полный индекс не должен терять папку,
/// в которой хозяин ищет прямо сейчас.
const SPARE: usize = 5_000;
/// Папку, которую меняли недавно, при осторожном обновлении читают заново: часы файловой системы
/// грубые, и вторая правка в тот же миг время папки не сдвигает.
const FRESH_MS: u64 = 60_000;
/// Имена, которые не индексируются (без учёта регистра).
const SKIP_NAMES: [&str; 5] = [
    "node_modules",
    ".git",
    "appdata",
    "$recycle.bin",
    "system volume information",
];
/// Windows: атрибуты HIDDEN и SYSTEM.
#[cfg(windows)]
const HIDDEN_OR_SYSTEM: u32 = 0x2 | 0x4;

/// Настройки обхода.
#[derive(Debug, Clone, Copy)]
pub struct BuildOptions {
    /// Наибольшая глубина вложенных папок от корня.
    pub max_depth: usize,
    /// Предел числа записей (защита памяти). Режется самое глубокое в самом большом корне, а не
    /// целый корень.
    pub max_entries: usize,
}

impl Default for BuildOptions {
    fn default() -> Self {
        Self {
            max_depth: 8,
            max_entries: 150_000,
        }
    }
}

/// Каким папкам из прежнего снимка не верить; каждый следующий строже прежнего.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Reread {
    /// Тем, у кого сменилось время.
    Changed,
    /// Ещё и изменённым в последнюю минуту: после правок самого Альфреда, см. [`FRESH_MS`].
    Fresh,
    /// Никаким: правка файла «на месте» время папки не меняет.
    All,
}

/// Что сделало обновление.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RefreshStats {
    /// Папок прочитано с диска.
    pub dirs_read: usize,
    /// Папок взято из кэша (mtime не изменился).
    pub dirs_reused: usize,
    /// Всего записей.
    pub entries: usize,
    /// Упёрлись в предел записей.
    pub truncated: bool,
}

/// Запись индекса. Полный путь не хранится: папка у всех соседей одна.
#[derive(Serialize, Deserialize)]
pub(crate) struct Entry {
    pub(crate) name: Box<str>,
    pub(crate) size: u64,
    /// Миллисекунды с эпохи.
    pub(crate) mtime: u64,
    pub(crate) kind: Kind,
    /// Фонетические ключи слов имени через пробел (не хранится на диске).
    #[serde(skip)]
    pub(crate) key: Box<str>,
}

impl fmt::Debug for Entry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Entry")
            .field("kind", &self.kind)
            .field("len", &self.name.len())
            .finish_non_exhaustive()
    }
}

#[derive(Default, Serialize, Deserialize)]
struct DirRec {
    mtime: u64,
    /// Корень исходников программы, см. [`PROJECT_DEPTH`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    project: bool,
    entries: Box<[Entry]>,
}

#[derive(Deserialize)]
struct Disk {
    version: u32,
    dirs: Vec<(PathBuf, DirRec)>,
}

/// То же, что [`Disk`], но без копии индекса: на записи память не удваивается.
#[derive(Serialize)]
struct DiskRef<'a> {
    version: u32,
    dirs: Vec<(&'a Path, &'a DirRec)>,
}

/// Очередь одного корня: папки по уровням, у каждой сколько уровней под ней ещё берём.
struct Lane {
    /// Сколько записей этот корень уже занял.
    entries: usize,
    queue: VecDeque<(PathBuf, usize)>,
}

impl Lane {
    fn of(root: PathBuf, depth: usize) -> Self {
        Self {
            entries: 0,
            queue: VecDeque::from([(root, depth)]),
        }
    }
}

/// Индекс имён. Неизменённые папки у старого и нового снимка общие.
#[derive(Default)]
pub struct FileIndex {
    dirs: HashMap<PathBuf, Arc<DirRec>>,
}

impl fmt::Debug for FileIndex {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FileIndex")
            .field("dirs", &self.dirs.len())
            .field("entries", &self.len())
            .finish()
    }
}

pub(crate) fn millis(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// Слова имени (без расширения) -> ключи через пробел.
pub(crate) fn name_key(stem: &str) -> Box<str> {
    let mut out = String::new();
    let mut tmp = String::new();
    for w in stem
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
    {
        tmp.clear();
        phonetic_key(w, &mut tmp);
        if tmp.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&tmp);
    }
    out.into_boxed_str()
}

/// На такое имя индекс не смотрит, что бы за ним ни лежало.
pub(crate) fn unseen(name: &str) -> bool {
    name.starts_with('.') || SKIP_NAMES.iter().any(|s| name.eq_ignore_ascii_case(s))
}

fn skipped(name: &str, meta: &fs::Metadata) -> bool {
    if unseen(name) {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & HIDDEN_OR_SYSTEM != 0 {
            return true;
        }
    }
    #[cfg(not(windows))]
    let _ = meta;
    false
}

/// Имя без расширения; у папки точка часть имени.
pub(crate) fn stem(name: &str, kind: Kind) -> &str {
    if kind == Kind::Folder {
        return name;
    }
    let stem = Path::new(name).file_stem().and_then(|s| s.to_str());
    stem.unwrap_or(name)
}

fn make_entry(name: String, meta: &fs::Metadata, is_dir: bool) -> Entry {
    let kind = if is_dir {
        Kind::Folder
    } else {
        Path::new(&name)
            .extension()
            .and_then(|e| e.to_str())
            .map_or(Kind::Other, Kind::from_ext)
    };
    Entry {
        key: name_key(stem(&name, kind)),
        size: if is_dir { 0 } else { meta.len() },
        mtime: meta.modified().map_or(0, millis),
        kind,
        name: name.into(),
    }
}

impl FileIndex {
    /// Пустой индекс.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Число записей.
    #[must_use]
    pub fn len(&self) -> usize {
        self.dirs.values().map(|d| d.entries.len()).sum()
    }

    /// Пуст ли индекс.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Папки с их записями.
    pub(crate) fn folders(&self) -> impl Iterator<Item = (&Path, &[Entry])> {
        self.dirs.iter().map(|(p, d)| (p.as_path(), &*d.entries))
    }

    /// Строит индекс с нуля.
    #[must_use]
    pub fn build(roots: &[PathBuf], opts: BuildOptions) -> (Self, RefreshStats) {
        Self::new().refreshed(roots, opts)
    }

    /// Новый индекс по тем же корням: папки с прежним mtime берутся из этого индекса без
    /// чтения диска, остальные перечитываются. Изменение файла «на месте» (размер, mtime
    /// самого файла) mtime папки не меняет и подхватится только при её перечитывании.
    #[must_use]
    pub fn refreshed(&self, roots: &[PathBuf], opts: BuildOptions) -> (Self, RefreshStats) {
        self.walked(roots, opts, None, Reread::Changed)
    }

    /// Обход корней поровну: следующей берётся папка того корня, где записей пока меньше всего.
    /// Маленькие корни так входят целиком, а предел режет самое глубокое в самом большом. `within`:
    /// обойти только эту папку, остальное остаётся как было; `reread`: каким папкам прежнего снимка
    /// не верить.
    pub(crate) fn walked(
        &self,
        roots: &[PathBuf],
        opts: BuildOptions,
        within: Option<&Path>,
        reread: Reread,
    ) -> (Self, RefreshStats) {
        let mut next: HashMap<PathBuf, Arc<DirRec>> = HashMap::with_capacity(self.dirs.len());
        let mut stats = RefreshStats::default();
        let mut visited: HashSet<PathBuf> = HashSet::new();
        let roots: Vec<PathBuf> = roots.iter().map(|r| clean(r)).collect();
        let mut limit = opts.max_entries;
        let mut lanes: Vec<Lane> = match within.map(clean) {
            None => roots
                .iter()
                .map(|r| Lane::of(r.clone(), opts.max_depth))
                .collect(),
            Some(within) => {
                let outside = self.dirs.iter().filter(|(d, _)| !starts_with(d, &within));
                next.extend(outside.map(|(d, rec)| (d.clone(), Arc::clone(rec))));
                stats.entries = next.values().map(|d| d.entries.len()).sum();
                limit += SPARE;
                let left = |r: &PathBuf| self.levels_left(r, &within, opts.max_depth);
                let left = roots.iter().filter_map(left).max();
                left.map(|l| Lane::of(within, l)).into_iter().collect()
            }
        };
        let fresh_since = millis(SystemTime::now()).saturating_sub(FRESH_MS);
        while stats.entries < limit
            && let Some(lane) = lanes
                .iter_mut()
                .filter(|l| !l.queue.is_empty())
                .min_by_key(|l| l.entries)
        {
            let Some((dir, deeper)) = lane.queue.pop_front() else {
                break;
            };
            if !visited.insert(dir.clone()) {
                continue;
            }
            let Ok(meta) = fs::metadata(crate::pathutil::fs_path(&dir)) else {
                continue;
            };
            let mtime = meta.modified().map_or(0, millis);
            let settled = match reread {
                Reread::Changed => mtime != 0,
                Reread::Fresh => mtime != 0 && mtime < fresh_since,
                Reread::All => false,
            };
            let rec = match self.dirs.get(&dir) {
                Some(old) if old.mtime == mtime && settled => {
                    stats.dirs_reused += 1;
                    Arc::clone(old)
                }
                _ => {
                    stats.dirs_read += 1;
                    Arc::new(read_dir(&dir, mtime))
                }
            };
            // Одна огромная папка не закрывает дорогу соседним.
            if stats.entries + rec.entries.len() > limit {
                stats.truncated = true;
                continue;
            }
            stats.entries += rec.entries.len();
            lane.entries += rec.entries.len();
            let deeper = if rec.project && !roots.contains(&dir) {
                deeper.min(PROJECT_DEPTH)
            } else {
                deeper
            };
            if deeper > 0 {
                for e in rec.entries.iter().filter(|e| e.kind == Kind::Folder) {
                    lane.queue.push_back((dir.join(&*e.name), deeper - 1));
                }
            }
            next.insert(dir, rec);
        }
        stats.truncated |= lanes.iter().any(|l| !l.queue.is_empty());
        (Self { dirs: next }, stats)
    }

    /// Тот же снимок, где папки `dirs` прочитаны с диска заново: после правки самого Альфреда
    /// обходить весь диск незачем. Новая папка берётся со всем, что в ней лежит.
    pub(crate) fn reread(&self, roots: &[PathBuf], opts: BuildOptions, dirs: &[PathBuf]) -> Self {
        let mut next = Self {
            dirs: self.dirs.clone(),
        };
        let mut read = HashSet::new();
        for dir in dirs {
            if let Some(dir) = next.as_kept(&clean(dir))
                && read.insert(dir.clone())
            {
                next.read_again(roots, opts, &dir);
            }
        }
        next
    }

    /// Эта папка так, как она записана в снимке: Windows большие и малые буквы не различает, а
    /// записанная дважды давала бы двойников. Которой там нет, только что созданной или глубже,
    /// чем он смотрит, тогда ближайшая над ней.
    fn as_kept(&self, dir: &Path) -> Option<PathBuf> {
        let Some(above) = dir.ancestors().find(|d| self.dirs.contains_key(*d)) else {
            // Другими буквами назван сам корень.
            let over = self.dirs.keys().filter(|kept| starts_with(dir, kept));
            return over.max_by_key(|kept| kept.as_os_str().len()).cloned();
        };
        let mut kept = above.to_path_buf();
        for part in dir.components().skip(above.components().count()) {
            let part = part.as_os_str().to_string_lossy();
            let named = |e: &&Entry| e.kind == Kind::Folder && same_name(&e.name, &part);
            let entry = self
                .dirs
                .get(&kept)
                .and_then(|rec| rec.entries.iter().find(named));
            match entry.map(|e| kept.join(&*e.name)) {
                Some(inner) if self.dirs.contains_key(&inner) => kept = inner,
                _ => break,
            }
        }
        Some(kept)
    }

    fn read_again(&mut self, roots: &[PathBuf], opts: BuildOptions, dir: &Path) {
        let Ok(meta) = fs::metadata(crate::pathutil::fs_path(dir)) else {
            self.dirs.retain(|d, _| !starts_with(d, dir));
            return;
        };
        let rec = read_dir(dir, meta.modified().map_or(0, millis));
        let folders = |rec: &DirRec| -> HashMap<PathBuf, u64> {
            let inner = rec.entries.iter().filter(|e| e.kind == Kind::Folder);
            inner.map(|e| (dir.join(&*e.name), e.mtime)).collect()
        };
        let now = folders(&rec);
        let was = self.dirs.insert(dir.to_path_buf(), Arc::new(rec));
        let was = was.map_or_else(HashMap::new, |rec| folders(&rec));
        for gone in was.keys().filter(|d| !now.contains_key(*d)) {
            self.dirs.retain(|d, _| !starts_with(d, gone));
        }
        // Прежняя, которой в снимке нет, глубже, чем он смотрит. Под прежним именем с другим временем
        // бывает другая папка: старую переименовали, на её место встала новая.
        let other = |(d, at): &(PathBuf, u64)| was.get(d) != Some(at);
        let new: Vec<PathBuf> = now.into_iter().filter(other).map(|(d, _)| d).collect();
        self.take_in(roots, opts, new);
    }

    /// Взять папки `new` со всем, что в них лежит, прямо в этот снимок: копия снимка на каждую стоила
    /// бы секунд, когда их сотни.
    fn take_in(&mut self, roots: &[PathBuf], opts: BuildOptions, new: Vec<PathBuf>) {
        if new.is_empty() {
            return;
        }
        let roots: Vec<PathBuf> = roots.iter().map(|r| clean(r)).collect();
        let left = |dir: PathBuf| {
            let left = roots
                .iter()
                .filter_map(|r| self.levels_left(r, &dir, opts.max_depth));
            left.max().map(|left| (dir, left))
        };
        let mut queue: Vec<(PathBuf, usize)> = new.into_iter().filter_map(left).collect();
        let mut entries: usize = self.dirs.values().map(|d| d.entries.len()).sum();
        while let Some((dir, deeper)) = queue.pop() {
            let Ok(meta) = fs::metadata(crate::pathutil::fs_path(&dir)) else {
                continue;
            };
            let mtime = meta.modified().map_or(0, millis);
            let old = self.dirs.get(&dir);
            let rec = match old.filter(|old| mtime != 0 && old.mtime == mtime) {
                Some(old) => Arc::clone(old),
                None => Arc::new(read_dir(&dir, mtime)),
            };
            let before = old.map_or(0, |old| old.entries.len());
            let after = entries.saturating_sub(before) + rec.entries.len();
            if after > opts.max_entries + SPARE {
                continue;
            }
            entries = after;
            let deeper = if rec.project && !roots.contains(&dir) {
                deeper.min(PROJECT_DEPTH)
            } else {
                deeper
            };
            let inner: HashSet<PathBuf> = (rec.entries.iter())
                .filter(|e| e.kind == Kind::Folder)
                .map(|e| dir.join(&*e.name))
                .collect();
            let gone: Vec<PathBuf> = (old.iter().flat_map(|old| old.entries.iter()))
                .filter(|e| e.kind == Kind::Folder)
                .map(|e| dir.join(&*e.name))
                .filter(|d| !inner.contains(d))
                .collect();
            for gone in &gone {
                self.dirs.retain(|d, _| !starts_with(d, gone));
            }
            if deeper > 0 {
                queue.extend(inner.into_iter().map(|d| (d, deeper - 1)));
            }
            self.dirs.insert(dir, rec);
        }
    }

    /// Сколько уровней под папкой `within` ещё берётся, если идти к ней от корня `root`. `None`: она
    /// не внутри корня или глубже, чем смотрит индекс.
    fn levels_left(&self, root: &Path, within: &Path, max_depth: usize) -> Option<usize> {
        if !starts_with(within, root) {
            return None;
        }
        let mut dir = root.to_path_buf();
        let mut left = max_depth;
        for part in within.components().skip(root.components().count()) {
            if dir != *root && self.dirs.get(&dir).is_some_and(|rec| rec.project) {
                left = left.min(PROJECT_DEPTH);
            }
            left = left.checked_sub(1)?;
            dir.push(part);
        }
        Some(left)
    }

    /// Те же ли папки в этом снимке: тогда и писать на диск нечего.
    pub(crate) fn same_as(&self, other: &Self) -> bool {
        let same = |(dir, rec): (&PathBuf, &Arc<DirRec>)| {
            let was = other.dirs.get(dir);
            was.is_some_and(|w| Arc::ptr_eq(w, rec))
        };
        self.dirs.len() == other.dirs.len() && self.dirs.iter().all(same)
    }

    /// Загружает кэш. Ошибка (нет файла, битый, другая версия) означает «строить заново».
    pub fn load(path: &Path) -> Result<Self, FilesError> {
        let bytes = fs::read(path).map_err(|_| FilesError::Cache)?;
        let disk: Disk = serde_json::from_slice(&bytes).map_err(|_| FilesError::Cache)?;
        if disk.version != CACHE_VERSION {
            return Err(FilesError::Cache);
        }
        let with_keys = |(dir, mut rec): (PathBuf, DirRec)| {
            for e in &mut rec.entries {
                e.key = name_key(stem(&e.name, e.kind));
            }
            (dir, Arc::new(rec))
        };
        Ok(Self {
            dirs: disk.dirs.into_iter().map(with_keys).collect(),
        })
    }

    /// Сохраняет кэш атомарно (временный файл, затем переименование). Пишет сразу в файл: весь
    /// текст кэша в памяти занимал бы столько же, сколько сам индекс.
    pub fn save(&self, path: &Path) -> Result<(), FilesError> {
        let disk = DiskRef {
            version: CACHE_VERSION,
            dirs: self.dirs.iter().map(|(k, v)| (k.as_path(), &**v)).collect(),
        };
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(FilesError::io("cache_dir"))?;
        }
        let tmp = path.with_extension("json.tmp");
        let file = fs::File::create(&tmp).map_err(FilesError::io("cache_write"))?;
        let mut out = BufWriter::new(file);
        serde_json::to_writer(&mut out, &disk).map_err(|_| FilesError::Cache)?;
        out.flush().map_err(FilesError::io("cache_write"))?;
        drop(out);
        fs::rename(&tmp, path).map_err(FilesError::io("cache_rename"))
    }
}

/// Оставить в папке не больше [`MAX_IN_FOLDER`] записей, не считая папок, документов и прочего, что просят по имени.
fn thin(entries: &mut Vec<Entry>) {
    if entries.len() <= MAX_IN_FOLDER {
        return;
    }
    let asked_for = |e: &Entry| {
        e.size >= BIG || !matches!(e.kind, Kind::Image | Kind::Code | Kind::Exe | Kind::Other)
    };
    let needed = entries.iter().filter(|e| asked_for(e)).count();
    entries.sort_by_key(|e| (!asked_for(e), std::cmp::Reverse(e.mtime)));
    entries.truncate(needed.max(MAX_IN_FOLDER));
}

fn read_dir(dir: &Path, mtime: u64) -> DirRec {
    let Ok(rd) = fs::read_dir(crate::pathutil::fs_path(dir)) else {
        return DirRec {
            mtime,
            ..DirRec::default()
        };
    };
    let mut out = Vec::new();
    let mut project = false;
    for de in rd.flatten() {
        let Ok(name) = de.file_name().into_string() else {
            continue; // не UTF-8: в JSON-кэш не попадёт, пропускаем
        };
        // У рабочей копии `.git` это файл, у обычной папка.
        project |= name == PROJECT_MARK;
        let Ok(ft) = de.file_type() else { continue };
        if ft.is_symlink() {
            continue;
        }
        let Ok(meta) = de.metadata() else { continue };
        if skipped(&name, &meta) {
            continue;
        }
        if ft.is_dir() || ft.is_file() {
            out.push(make_entry(name, &meta, ft.is_dir()));
        }
    }
    thin(&mut out);
    DirRec {
        mtime,
        project,
        entries: out.into(),
    }
}

/// Путь кэша по умолчанию: `%LOCALAPPDATA%\alfred\files.json`, иначе `$XDG_CACHE_HOME`/`~/.cache`.
#[must_use]
pub fn default_cache_path() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("XDG_CACHE_HOME"))
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))?;
    Some(base.join("alfred").join("files.json"))
}
