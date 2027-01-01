//! Только что созданное: «перенеси туда» про него, а не про старого тёзку.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use alfred_exec::{Before, HandsError, Seen, Wrote};
use alfred_files::{Done, FilesError, Scope, Shell, Undo};

use super::FsHands;
use super::place::FRESH_MS;
use super::words::{map_err, plain, same_place};

/// Столько созданное считается тем, о чём хозяин говорит дальше.
const JUST_MADE: std::time::Duration = std::time::Duration::from_secs(600);
/// Столько после своего дела ради его же проверки диск заново не обходится.
const NOW: std::time::Duration = std::time::Duration::from_secs(10);

/// Больше созданного не помнится.
const MADE: usize = 8;

/// Больше положенного на место не помнится: столько действий в одном ответе мозга не бывает.
const PUT: usize = 32;

/// Созданная папка или файл: как хозяин назвал и что вышло («Отпуск (2)»).
pub(super) struct Made {
    name: String,
    path: PathBuf,
    at: std::time::Instant,
}

/// У каких готовых файлов текст заменяется.
const FIXED: [&str; 2] = ["txt", "md"];
/// Прежних строк больше этого, а новых меньше трети: мозг их скорее потерял, чем убрал.
const SHORT: usize = 5;

const NOT_READ: &str = "ты не видел его текста";
const IN_PART: &str = "ты видел не весь его текст";
const CHANGED: &str = "на диске не тот текст, что ты видел: его изменили или часть была скрыта";
const UNSAVED: &str = "он открыт, и в окне есть несохранённое";
const NO_LETTERS: &str = "в кодировке этого файла такой текст не записать";
const EMPTY: &str = "новый текст пустой, файл не менял";
const LOST: &str =
    "от прежних строк осталось меньше трети, файл не менял; проверь, не потерял ли строки";

/// Сколько строк было и стало, если такая замена похожа на правку.
fn fixed(was: &str, now: &str) -> Result<Wrote, FilesError> {
    let lines = |text: &str| text.lines().filter(|line| !line.trim().is_empty()).count();
    match (lines(was), lines(now)) {
        (_, 0) => Err(FilesError::Rule(EMPTY)),
        (was, now) if was > SHORT && now * 3 < was => Err(FilesError::Rule(LOST)),
        (was, now) => Ok(Wrote::Fixed { was, now }),
    }
}

/// Созданный этой просьбой текстовый файл: как его назвал мозг и как вернуть то, что в нём сейчас.
pub(super) struct Written {
    wanted: PathBuf,
    undo: LiveUndo,
}

/// Одна отмена на все записи файла; пусто: уже вернули.
type LiveUndo = Arc<Mutex<Option<Undo>>>;

impl<S: Shell + Send + Sync + 'static> FsHands<S> {
    /// Записать в готовый файл `wanted`: свой, созданный или исправленный этой просьбой, или тот, что она
    /// прочитала целиком. Вместо записи бывает только причина, почему нужен новый.
    pub(super) fn write_ready(
        &self,
        wanted: &Path,
        text: &str,
        before: &Before<'_>,
        scope: Scope,
    ) -> Result<(Wrote, Option<Done>), FilesError> {
        let again = |own: bool| {
            let again = self.write_again((wanted, own), text, before.busy)?;
            Ok::<_, FilesError>(again.map(|(how, done)| (how, Some(done))))
        };
        if let Some(done) = again(true)? {
            return Ok(done);
        }
        match self.fix_read(wanted, text, before, scope)? {
            (how, None) => Ok(again(false)?.unwrap_or((how, None))),
            done => Ok(done),
        }
    }

    /// Заменить текст готового файла, который эта просьба прочитала целиком.
    fn fix_read(
        &self,
        wanted: &Path,
        text: &str,
        before: &Before<'_>,
        scope: Scope,
    ) -> Result<(Wrote, Option<Done>), FilesError> {
        let name = wanted.file_name().unwrap_or_default().to_string_lossy();
        let ext = wanted.extension().and_then(|e| e.to_str());
        if !ext.is_some_and(|e| FIXED.iter().any(|f| e.eq_ignore_ascii_case(f))) {
            return Ok((Wrote::New, None));
        }
        let beside = |why| Ok((Wrote::Beside(why), None));
        let read = self.read.lock().unwrap_or_else(PoisonError::into_inner);
        if !read.iter().any(|path| same_place(path, wanted)) {
            return beside(NOT_READ);
        }
        drop(read);
        let was = match (before.read)(&name) {
            Seen::No => return beside(NOT_READ),
            Seen::Part => return beside(IN_PART),
            Seen::Whole(was) => was,
        };
        if (before.busy)(&name) {
            return beside(UNSAVED);
        }
        let mut how = Wrote::Beside(CHANGED);
        let edit = |bytes: &[u8]| {
            // Сверяется сам текст: и чужая правка, и спрятанный от мозга пароль видны сразу.
            if alfred_pdf::plain_text(bytes).as_deref() != Some(&*was) {
                return Err(FilesError::Rule(CHANGED));
            }
            how = fixed(&was, text)?;
            alfred_pdf::replaced(bytes, text).ok_or(FilesError::Rule(NO_LETTERS))
        };
        match self.ops.replace_text(wanted, edit, scope) {
            Ok(done) => {
                self.wrote(wanted.to_path_buf(), &done);
                Ok((how, Some(done)))
            }
            Err(FilesError::Rule(CHANGED)) => beside(CHANGED),
            Err(e) => Err(e),
        }
    }

    /// Мозг пишет файл ещё раз за просьбу: исправляет сделанное ей же. `own`: этот самый файл, иначе тот,
    /// что под этим именем получил «(2)». `None`: такого нет, файл меняли
    /// или в окне несохранённое.
    fn write_again(
        &self,
        (wanted, own): (&Path, bool),
        text: &str,
        busy: &dyn Fn(&str) -> bool,
    ) -> Result<Option<(Wrote, Done)>, FilesError> {
        let written = self.written.lock().unwrap_or_else(PoisonError::into_inner);
        for file in written.iter().rev() {
            let mut undo = file.undo.lock().unwrap_or_else(PoisonError::into_inner);
            let Some(made @ (Undo::Copied { created: path, .. } | Undo::Edited { path, .. })) =
                undo.as_ref()
            else {
                continue;
            };
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            if !same_place(if own { path } else { &file.wanted }, wanted) || busy(&name) {
                continue;
            }
            let (how, done) = if let Undo::Edited { was, .. } = made {
                let old = alfred_pdf::plain_text(was).unwrap_or_default();
                let how = fixed(&old, text)?;
                let now = alfred_pdf::replaced(was, text).ok_or(FilesError::Rule(NO_LETTERS))?;
                (how, self.ops.replace_again(made, &now))
            } else {
                (Wrote::Again, self.ops.rewrite_text(made, text))
            };
            if let Ok(done) = done {
                *undo = Some(done.undo.clone());
                return Ok(Some((how, done)));
            }
        }
        Ok(None)
    }

    /// Файл, который эта просьба прочитала, а мозг назвал без папки или вместе с местом. `None`: такого
    /// нет, их несколько или место названо отдельно.
    pub(super) fn read_place(&self, name: &str, folder: &str) -> Option<PathBuf> {
        let mut parts: Vec<String> = name.split(['\\', '/']).map(plain).collect();
        let last = plain(&alfred_files::text_name(&parts.pop()?).ok()?);
        if !folder.trim().is_empty() {
            return None;
        }
        let read = self.read.lock().unwrap_or_else(PoisonError::into_inner);
        let is = |path: &&PathBuf| {
            let dirs = path.parent().into_iter().flat_map(Path::components);
            let dirs: Vec<String> = dirs
                .map(|c| plain(&c.as_os_str().to_string_lossy()))
                .collect();
            let named = path.file_name().map(|n| plain(&n.to_string_lossy()));
            // «Рабочий стол» на диске зовётся иначе: достаточно самой папки файла.
            named.as_ref() == Some(&last) && parts.last().is_none_or(|dir| dirs.last() == Some(dir))
        };
        let mut found = read.iter().filter(is);
        found.next().filter(|_| found.next().is_none()).cloned()
    }

    /// Запомнить файл, который прочитала эта просьба.
    pub(super) fn was_read(&self, path: &Path) {
        let mut read = self.read.lock().unwrap_or_else(PoisonError::into_inner);
        if !read.iter().any(|kept| kept == path) {
            read.push(path.to_path_buf());
        }
    }

    /// Запомнить файл, созданный этой просьбой.
    pub(super) fn wrote(&self, wanted: PathBuf, done: &Done) {
        let undo = Arc::new(Mutex::new(Some(done.undo.clone())));
        let mut written = self.written.lock().unwrap_or_else(PoisonError::into_inner);
        written.push(Written { wanted, undo });
    }

    /// Началась другая просьба.
    pub(super) fn forget_request(&self) {
        let mut read = self.read.lock().unwrap_or_else(PoisonError::into_inner);
        read.clear();
        let mut written = self.written.lock().unwrap_or_else(PoisonError::into_inner);
        written.clear();
    }

    /// Общая отмена файла, который создала эта просьба.
    pub(super) fn written_undo(&self, undo: &Undo) -> Option<LiveUndo> {
        let written = self.written.lock().unwrap_or_else(PoisonError::into_inner);
        let is = |file: &&Written| {
            let now = file.undo.lock().unwrap_or_else(PoisonError::into_inner);
            now.as_ref() == Some(undo)
        };
        Some(Arc::clone(&written.iter().find(is)?.undo))
    }

    /// Только что созданное или созданное раньше, если его зовут ровно так и оно ещё есть.
    pub(super) fn made(&self, text: &str) -> Option<(PathBuf, bool)> {
        let made = self.made.lock().unwrap_or_else(PoisonError::into_inner);
        let wanted = plain(text);
        let is =
            |n: Option<&std::ffi::OsStr>| n.is_some_and(|n| plain(&n.to_string_lossy()) == wanted);
        let named = |m: &&Made| {
            plain(&m.name) == wanted || is(m.path.file_name()) || is(m.path.file_stem())
        };
        let made = made.iter().rev().filter(named).find(|m| m.path.exists())?;
        Some((made.path.clone(), made.at.elapsed() < JUST_MADE))
    }

    /// Последний файл, который Альфред только что создал.
    pub(super) fn last_made(&self) -> Option<PathBuf> {
        let made = self.made.lock().unwrap_or_else(PoisonError::into_inner);
        let last = made.iter().rev().find(|m| m.path.is_file())?;
        (last.at.elapsed() < JUST_MADE).then(|| last.path.clone())
    }

    /// Запомнить созданное.
    pub(super) fn remember(&self, name: &str, path: &Path) {
        let mut made = self.made.lock().unwrap_or_else(PoisonError::into_inner);
        if made.len() >= MADE {
            made.remove(0);
        }
        made.push(Made {
            name: name.to_owned(),
            path: path.to_path_buf(),
            at: std::time::Instant::now(),
        });
    }

    /// Запомнить, что это только что положил сюда сам Альфред.
    pub(super) fn put(&self, path: &Path) {
        let mut put = self.put.lock().unwrap_or_else(PoisonError::into_inner);
        if put.len() >= PUT {
            put.remove(0);
        }
        put.push((path.to_path_buf(), std::time::Instant::now()));
    }

    /// Зовут ли так то, что Альфред сделал в последние секунды: о своём снимок диска узнаёт сразу.
    pub(super) fn made_now(&self, text: &str) -> bool {
        let wanted = plain(text.rsplit(['/', '\\']).next().unwrap_or(text));
        let is =
            |n: Option<&std::ffi::OsStr>| n.is_some_and(|n| plain(&n.to_string_lossy()) == wanted);
        let put = self.put.lock().unwrap_or_else(PoisonError::into_inner);
        put.iter().any(|(path, at)| {
            at.elapsed() < NOW && (is(path.file_name()) || is(path.file_stem())) && path.exists()
        })
    }

    /// Лежит ли это здесь потому, что Альфред только что это перенёс, скопировал или назвал заново.
    pub(super) fn just_put(&self, path: &Path) -> bool {
        let put = self.put.lock().unwrap_or_else(PoisonError::into_inner);
        let fresh = std::time::Duration::from_millis(FRESH_MS);
        put.iter().any(|(p, at)| p == path && at.elapsed() < fresh)
    }

    /// Нашлось одно, а созданное с тем же именем лежит там, куда поиск не смотрит: их два.
    pub(super) fn only(&self, query: &str, found: PathBuf) -> Result<PathBuf, HandsError> {
        match self.made(query) {
            Some((made, _)) if !same_place(&made, &found) => Err(HandsError::Ambiguous(2)),
            _ => Ok(found),
        }
    }

    /// Права на папку назначения: своя созданная папка бывает и вне известных, переносимое нет.
    pub(super) fn reach(&self, src: Option<&Path>, dest: &Path) -> Result<Scope, HandsError> {
        let made = self.made.lock().unwrap_or_else(PoisonError::into_inner);
        if made.iter().all(|m| m.path != dest) {
            return Ok(Scope::InRoots);
        }
        if let Some(src) = src {
            let from = src.parent().ok_or(HandsError::NotFound)?;
            self.ops
                .dest_dir(from, Scope::InRoots)
                .map_err(|e| map_err(&e))?;
        }
        Ok(Scope::Explicit)
    }
}
