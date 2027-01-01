//! Что изменилось в папках хозяина, пока Альфред на них не смотрел. Windows называет каждую папку,
//! где появилось, пропало или переписалось имя, и снимку диска хватает перечитать её одну. Раньше
//! поиск имени после паузы ждал обхода всех папок, а их у хозяина 80 тысяч: 0,6-1,7 с (25.12).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use crate::index::unseen;

/// Больше изменившихся папок не помнится: обойти диск заново быстрее, чем читать их по одной.
const MANY: usize = 2_000;

/// Папки, где что-то изменилось с прошлого вопроса.
#[derive(Default)]
pub(crate) struct Changes(Mutex<Noted>);

#[derive(Default)]
struct Noted {
    /// С какого мгновения не пропущено ничего. `None`: за папками никто не следит.
    since: Option<Instant>,
    dirs: HashSet<PathBuf>,
}

impl Changes {
    fn noted(&self) -> MutexGuard<'_, Noted> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// За папками начали следить.
    pub(crate) fn begin(&self) {
        self.noted().since = Some(Instant::now());
    }

    /// Больше не следят: диск отключён или папку унесли.
    pub(crate) fn stop(&self) {
        *self.noted() = Noted::default();
    }

    /// Часть изменений пропала: снимок, собранный раньше, уже не сегодняшний.
    pub(crate) fn miss(&self) {
        let mut noted = self.noted();
        noted.dirs.clear();
        noted.since = noted.since.map(|_| Instant::now());
    }

    /// В этой папке что-то изменилось.
    pub(crate) fn note(&self, dir: PathBuf) {
        let many = {
            let mut noted = self.noted();
            if noted.since.is_some() {
                noted.dirs.insert(dir);
            }
            noted.dirs.len() > MANY
        };
        if many {
            self.miss();
        }
    }

    /// Изменившиеся папки, внешние раньше внутренних, и с какого мгновения не пропущено ничего.
    /// `None`: никто не следит.
    pub(crate) fn take(&self) -> Option<(Vec<PathBuf>, Instant)> {
        let mut noted = self.noted();
        let since = noted.since?;
        let mut dirs: Vec<PathBuf> = noted.dirs.drain().collect();
        dirs.sort();
        Some((dirs, since))
    }
}

/// Папки, о которых говорит ответ Windows о папке `root`. В нём запись за записью: смещение
/// следующей, вид изменения, длина имени в байтах и имя от `root`, каждая с границы в четыре байта.
fn told_dirs(root: &Path, told: &[u32]) -> Vec<PathBuf> {
    let size = |bytes: u32| usize::try_from(bytes).unwrap_or(usize::MAX);
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut rest = told;
    while let [next, _, len, name @ ..] = rest {
        let halves = name.iter().flat_map(|word| {
            let [a, b, c, d] = word.to_le_bytes();
            [u16::from_le_bytes([a, b]), u16::from_le_bytes([c, d])]
        });
        let name: String = char::decode_utf16(halves.take(size(*len) / 2))
            .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect();
        let dir = holder(root, &name).filter(|dir| dirs.last() != Some(dir));
        dirs.extend(dir);
        rest = match size(*next) / 4 {
            0 => &[],
            step => rest.get(step..).unwrap_or_default(),
        };
    }
    dirs
}

/// В какой папке лежит названное. `None`: внутри того, на что снимок и так не смотрит.
fn holder(root: &Path, name: &str) -> Option<PathBuf> {
    let parts: Vec<&str> = name.split('\\').collect();
    let (_, dirs) = parts.split_last()?;
    let seen = !parts.iter().any(|part| unseen(part));
    seen.then(|| dirs.iter().fold(root.to_path_buf(), |at, dir| at.join(dir)))
}

/// Присмотр за папками. Кончается вместе с этим значением, и папки снова ничьи.
#[cfg(windows)]
pub(crate) struct Watch {
    stop: Arc<crate::sys::Bell>,
    thread: Option<std::thread::JoinHandle<()>>,
}

/// Вне Windows следить некому.
#[cfg(not(windows))]
pub(crate) struct Watch;

#[cfg(windows)]
impl Drop for Watch {
    fn drop(&mut self) {
        self.stop.ring();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Попросить Windows следить за папками. `None`: не вышло хотя бы с одной, и снимок догоняет диск
/// обходом, как без присмотра.
#[cfg(windows)]
pub(crate) fn follow(roots: &[PathBuf], changes: &Arc<Changes>) -> Option<Watch> {
    use crate::sys::{Bell, Eye, next};
    /// Поток почти всегда спит и хранит только имена.
    const STACK: usize = 128 * 1024;

    let stop = Arc::new(Bell::new()?);
    let (tell, ready) = std::sync::mpsc::channel();
    let (roots, changes, bell) = (roots.to_vec(), Arc::clone(changes), Arc::clone(&stop));
    let watch = move || {
        let eyes: Option<Vec<Eye>> = roots.iter().map(|root| Eye::open(root)).collect();
        let Some(mut eyes) = eyes else {
            return;
        };
        changes.begin();
        let _ = tell.send(());
        while let Some((at, told)) = next(&mut eyes, &bell) {
            if told.is_empty() {
                changes.miss();
            }
            let dirs = roots.get(at).map(|root| told_dirs(root, &told));
            for dir in dirs.into_iter().flatten() {
                changes.note(dir);
            }
        }
        changes.stop();
    };
    let thread = std::thread::Builder::new()
        .name("alfred-files-watch".into())
        .stack_size(STACK)
        .spawn(watch)
        .ok()?;
    // Первый обход начнётся, когда смотрят уже за всеми.
    ready.recv().ok()?;
    Some(Watch {
        stop,
        thread: Some(thread),
    })
}

/// Вне Windows следить некому.
#[cfg(not(windows))]
pub(crate) fn follow(_: &[PathBuf], _: &Arc<Changes>) -> Option<Watch> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ответ Windows, как он лежит в памяти.
    fn told(names: &[&str]) -> Vec<u32> {
        let mut words: Vec<u32> = Vec::new();
        for (i, name) in names.iter().enumerate() {
            let mut halves: Vec<u16> = name.encode_utf16().collect();
            let len = u32::try_from(halves.len() * 2).unwrap_or(0);
            halves.resize(halves.len().next_multiple_of(2), 0);
            let step = u32::try_from(12 + halves.len() * 2).unwrap_or(0);
            words.extend([if i + 1 == names.len() { 0 } else { step }, 1, len]);
            words.extend(
                halves
                    .chunks(2)
                    .map(|h| u32::from(h[0]) | u32::from(h[1]) << 16),
            );
        }
        words
    }

    #[test]
    fn a_change_names_its_folder_and_too_many_ask_for_a_walk() {
        let root = Path::new("Документы");
        let names = [
            "отчёт.docx",
            r"Дача\план.txt",
            r"Дача\смета.txt",
            r"код\.git\index",
            r"код\node_modules\x\y.js",
        ];
        assert_eq!(
            told_dirs(root, &told(&names)),
            [root.to_path_buf(), root.join("Дача")]
        );
        assert_eq!(told_dirs(root, &[]), Vec::<PathBuf>::new());

        let changes = Changes::default();
        changes.note(root.join("Дача"));
        assert_eq!(changes.take(), None, "никто не следит");
        changes.begin();
        changes.note(root.join("Дача"));
        changes.note(root.to_path_buf());
        let first = changes.take();
        let dirs = first.as_ref().map(|(dirs, _)| dirs.as_slice());
        let wanted = [root.to_path_buf(), root.join("Дача")];
        assert_eq!(dirs, Some(&wanted[..]), "внешняя раньше внутренней");
        for n in 0..=MANY {
            changes.note(root.join(n.to_string()));
        }
        let later = changes.take();
        assert_eq!(later.as_ref().map(|(dirs, _)| dirs.len()), Some(0));
        assert!(later.map(|(_, since)| since) > first.map(|(_, since)| since));
        changes.stop();
        changes.miss();
        assert_eq!(changes.take(), None);
    }
}
