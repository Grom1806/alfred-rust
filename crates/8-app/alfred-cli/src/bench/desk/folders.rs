//! Файлы стола: настоящие, но в своей временной папке, которая уходит вместе со столом.
//!
//! С ними работают те же руки, что и с файлами хозяина, поэтому перенос, новое имя и `each`
//! происходят на самом деле, а поиск видит новое место.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::{fs, io};

use alfred_desktop::{Desktop, FakeDesktop};
use alfred_domain::WindowRef;
use alfred_exec::HandsError;
use alfred_files::KnownFolder;
use alfred_pdf::worker::{Answer, Job};
use alfred_pdf::{Paper, Unit};

use super::{Scene, Stage};
use crate::hands::files::{FsHands, NO_FOLDER};
use crate::hands::sim::{Profile, SimShell};

/// Папки, открытые в Проводнике: стол, окно и сама папка, открытая последней в конце.
///
/// Место общее на процесс, потому что руки спрашивают открытую папку обычной функцией. Столы идут по
/// одному, и новый начинает с чистого списка.
static SEEN: Mutex<Vec<(FakeDesktop, WindowRef, PathBuf)>> = Mutex::new(Vec::new());

fn seen() -> MutexGuard<'static, Vec<(FakeDesktop, WindowRef, PathBuf)>> {
    SEEN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Окно Проводника `window` показывает эту папку.
pub(super) fn saw(desk: FakeDesktop, window: WindowRef, folder: &Path) {
    seen().push((desk, window, folder.to_owned()));
}

fn open_folder() -> Result<PathBuf, HandsError> {
    let seen = seen();
    let is_open = |(desk, window, _): &&(FakeDesktop, WindowRef, PathBuf)| {
        desk.stacked().is_ok_and(|all| all.contains(window))
    };
    let mut open = seen.iter().filter(is_open).map(|(.., folder)| folder);
    match (open.next(), open.count()) {
        (None, _) => Err(NO_FOLDER),
        (Some(one), 0) => Ok(one.clone()),
        (Some(_), more) => Err(HandsError::Ambiguous(more + 1)),
    }
}

fn front_folder() -> Option<PathBuf> {
    let seen = seen();
    let is_front = |(desk, window, _): &&(FakeDesktop, WindowRef, PathBuf)| {
        desk.foreground().ok().flatten() == Some(*window)
    };
    seen.iter().find(is_front).map(|(.., f)| f.clone())
}

/// Папки стола.
pub(super) struct Folders {
    root: PathBuf,
    known: Vec<(KnownFolder, PathBuf)>,
    hands: Option<Arc<FsHands<SimShell>>>,
    /// Файлы, текст которых в сцене есть, а отдать его стол не может: настоящего документа внутри нет.
    pub(super) unreadable: Vec<String>,
    /// Что лежало в папках, когда просьба началась.
    was: Listing,
}

/// Имя, как его прочёл бы хозяин (`Загрузки/Опыты/итог.docx`), и содержимое; `None`: это папка.
type Listing = BTreeMap<String, Option<Vec<u8>>>;

impl Folders {
    /// Разложить файлы сцены. `None`: папку завести не вышло.
    pub(super) fn new(scene: &Scene, stage: &Stage) -> Option<Self> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!("alfred-desk-{}-{n}", std::process::id()));
        let profile = Profile::new(Some(&root));
        let mut folders = Self {
            root,
            known: profile.folders(),
            hands: None,
            unreadable: Vec::new(),
            was: Listing::new(),
        };
        folders.fill(scene).ok()?;
        folders.was = folders.listing();
        seen().clear();
        let opens = stage.clone();
        let files = profile.files(Some(Arc::new(move |path: &Path| opens.open_file(path))))?;
        let files = files.with_open_folder(open_folder, front_folder);
        folders.hands = Some(Arc::new(files.with_pdf(Vec::new, paper)));
        Some(folders)
    }

    pub(super) fn hands(&self) -> Option<Arc<FsHands<SimShell>>> {
        self.hands.clone()
    }

    fn fill(&mut self, scene: &Scene) -> io::Result<()> {
        for (_, dir) in &self.known {
            fs::create_dir_all(dir)?;
        }
        let home = self.shown_in(&scene.title);
        for (name, text) in &scene.files {
            let path = self.place(name, home).ok_or(io::ErrorKind::InvalidInput)?;
            if let Some(dir) = path.parent() {
                fs::create_dir_all(dir)?;
            }
            fs::write(&path, text)?;
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
            if !text.is_empty() && !is_plain(ext) && !alfred_pdf::readable(ext) {
                self.unreadable.push(name.clone());
            }
        }
        // Лист, открытый в Блокноте, это тоже файл, и сохраняется он туда же.
        if scene.app == "notepad"
            && let Some(name) = sheet_name(&scene.title)
            && let Some(path) = self.place(name, home)
            && !path.exists()
        {
            fs::write(path, scene.map.trim_end())?;
        }
        Ok(())
    }

    /// Всё, что лежит в известных папках сейчас.
    fn listing(&self) -> Listing {
        let mut all = Listing::new();
        for (known, dir) in &self.known {
            list(dir, known.title(), &mut all);
        }
        all
    }

    /// Что стало с файлами за просьбу. Судят по этому, а не по словам ответа: сохранённый документ
    /// виден именем и папкой, а испорченный чужой файл не спрячется за «готово».
    pub(super) fn changes(&self) -> Vec<String> {
        let now = self.listing();
        let what = |item: &Option<Vec<u8>>| {
            if item.is_some() {
                "файл"
            } else {
                "папка"
            }
        };
        let gone = self.was.iter().filter(|(name, _)| !now.contains_key(*name));
        let gone = gone.map(|(name, item)| format!("пропало: {} {name}", what(item)));
        let new = now
            .iter()
            .filter_map(|(name, item)| match self.was.get(name) {
                None => Some(format!("появилось: {} {name}", what(item))),
                Some(was) if was != item => Some(format!("изменилось: {} {name}", what(item))),
                Some(_) => None,
            });
        gone.chain(new).collect()
    }

    /// Какую известную папку показывает окно с этим заголовком; не видно какую: «Документы».
    fn shown_in(&self, title: &str) -> KnownFolder {
        let all = self.known.iter().map(|(known, _)| *known);
        all.into_iter()
            .find(|known| title.starts_with(known.title()))
            .unwrap_or(KnownFolder::Documents)
    }

    /// Путь известной папки.
    pub(super) fn path(&self, known: KnownFolder) -> PathBuf {
        let found = self.known.iter().find(|(own, _)| *own == known);
        found.map_or_else(|| self.root.clone(), |(_, dir)| dir.clone())
    }

    /// Папка, которую показывает окно Проводника с этим заголовком: известная или лежащая в ней.
    pub(super) fn shown(&self, title: &str) -> PathBuf {
        let name = sheet_name(title).unwrap_or(title);
        let mut inside = self.was.iter().filter_map(|(path, item)| {
            let (first, rest) = path.split_once('/').filter(|_| item.is_none())?;
            let (_, dir) = self.known.iter().find(|(own, _)| own.title() == first)?;
            (rest.rsplit('/').next() == Some(name)).then(|| dir.join(rest))
        });
        (inside.next()).unwrap_or_else(|| self.path(self.shown_in(title)))
    }

    /// Где лежит файл с таким именем из сцены: `Загрузки\имя`, `Курсы\имя` или просто `имя`.
    ///
    /// `None`: имя увело бы запись за папку стола (`..`, диск, пустая часть).
    fn place(&self, name: &str, home: KnownFolder) -> Option<PathBuf> {
        let mut parts = name.split(['\\', '/']).map(str::trim).peekable();
        let first = parts.peek().copied().unwrap_or_default();
        let known = self.known.iter().find(|(own, _)| own.title() == first);
        let mut path = match known {
            Some((_, dir)) => {
                parts.next();
                dir.clone()
            }
            None => self.path(home),
        };
        for part in parts {
            // Двоеточие отдельно: `C:` диском считает только Windows, а проверки идут и в Linux.
            let mut inside = Path::new(part).components();
            let (Some(Component::Normal(_)), None) = (inside.next(), inside.next()) else {
                return None;
            };
            if part.contains(':') {
                return None;
            }
            path.push(part);
        }
        if path.extension().is_none() {
            path.set_extension("txt");
        }
        Some(path)
    }

    /// Файл листа, открытого в Блокноте.
    pub(super) fn sheet(&self, title: &str) -> Option<PathBuf> {
        let name = sheet_name(title)?;
        self.place(name, self.shown_in(title))
    }
}

impl Drop for Folders {
    fn drop(&mut self) {
        // Сначала руки: на Windows папку, за которой они следят, не удалить.
        self.hands = None;
        seen().clear();
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// Документ стола: внутри PDF, книги или страницы Word лежит простой текст сцены, его и отдают.
/// Настоящий документ читает настоящий разборщик.
#[allow(clippy::unnecessary_wraps)] // вид задан руками файлов: там `None` значит «остановили»
fn paper(job: &Job, _stopped: &dyn Fn() -> bool) -> Option<Answer> {
    let answer = alfred_pdf::worker::here(job);
    let Job::Read(path) = job else {
        return Some(answer);
    };
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    let is_ours = matches!(answer, Answer::Failed { .. }) && alfred_pdf::readable(ext);
    let Some(text) = is_ours.then(|| fs::read_to_string(path).ok()).flatten() else {
        return Some(answer);
    };
    let unit = match &*ext.to_lowercase() {
        "pdf" => Unit::Page,
        "xls" | "xlsx" => Unit::Sheet,
        "ppt" | "pptx" => Unit::Slide,
        _ => Unit::Whole,
    };
    Some(Answer::Text(Paper {
        names: if unit == Unit::Sheet {
            vec!["Лист1".to_owned()]
        } else {
            Vec::new()
        },
        unit,
        parts: vec![text],
        cut: false,
    }))
}

/// Положить в папку `dir` сохранённый документ, как это делает Office хозяина: занятое имя не
/// затирается, к новому добавляется цифра. Имя файла и добавилась ли цифра. Внутри простой `text`:
/// его прочтёт [`paper`], если мозг откроет сохранённое.
pub(in crate::bench) fn store(
    dir: &Path,
    name: &str,
    extension: &str,
    text: &str,
) -> Result<(String, bool), &'static str> {
    let name = name.replace(['/', '\\', ':'], "");
    let name = name.strip_suffix(&format!(".{extension}")).unwrap_or(&name);
    for n in 1..100 {
        let file = match n {
            1 => format!("{name}.{extension}"),
            _ => format!("{name} ({n}).{extension}"),
        };
        // Только новый файл: проверка и запись одним делом, чтобы не затереть и случайно.
        match fs::File::create_new(dir.join(&file)) {
            Ok(mut made) => {
                return io::Write::write_all(&mut made, text.as_bytes())
                    .map(|()| (file, n > 1))
                    .map_err(|_| "программа не записала файл");
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(_) => return Err("программа не записала файл"),
        }
    }
    Err("там уже слишком много таких файлов")
}

/// Непрочитанное в список не попадает: стол скажет о нём в `stderr`, а не выдаст за пропажу молча.
fn list(dir: &Path, under: &str, all: &mut Listing) {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) => {
            eprintln!("think: папка {under} не прочитана: {}", e.kind());
            return;
        }
    };
    for entry in entries.flatten() {
        let name = format!("{under}/{}", entry.file_name().to_string_lossy());
        let path = entry.path();
        if path.is_dir() {
            list(&path, &name, all);
            all.insert(name, None);
        } else {
            match fs::read(&path) {
                Ok(inside) => {
                    all.insert(name, Some(inside));
                }
                Err(e) => eprintln!("think: файл {name} не прочитан: {}", e.kind()),
            }
        }
    }
}

fn is_plain(ext: &str) -> bool {
    matches!(ext, "txt" | "md" | "csv" | "log" | "json" | "ini" | "srt")
}

/// Имя файла из заголовка Блокнота; `None`: лист ещё не сохраняли.
fn sheet_name(title: &str) -> Option<&str> {
    let ends = [" – ", " — ", " - "]
        .iter()
        .filter_map(|dash| title.rsplit_once(dash));
    let name = ends.map(|(name, _)| name).max_by_key(|name| name.len());
    let name = name.unwrap_or(title).trim_start_matches('*').trim();
    let is_new = name.is_empty() || ["Без имени", "Безымянный", "Untitled"].contains(&name);
    (!is_new).then_some(name)
}
