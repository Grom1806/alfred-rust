//! Учёба без хозяина, общая для всех процессов Альфреда: запрет, замок и след последнего урока.
//! Всё это файлы в папке карт: голос и переписка друг друга иначе не видят.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io;
use std::time::{Duration, SystemTime};

use alfred_domain::AppId;

use crate::MapStore;

/// Есть файл: учиться без хозяина нельзя.
const OFF: &str = "study.off";
/// Заперт, пока кто-то учится.
const LOCK: &str = "study.lock";
/// Записан, когда урок начался и когда кончился.
const LAST: &str = "study.last";
/// О чём хозяин просил: программа и чем кончилось, через табуляцию. Пусто: ещё не училась.
const ASKED: &str = "study.asked";
/// Столько последних просьб помним.
const MAX_ASKED: usize = 20;
/// Столько после урока «хватит» всё ещё о нём: урок уступает раньше, чем фраза договорена.
const NEAR: Duration = Duration::from_mins(2);

impl MapStore {
    /// Запретил ли хозяин учиться без него. Не узнать: запретил.
    #[must_use]
    pub fn study_off(&self) -> bool {
        self.dir().join(OFF).try_exists().unwrap_or(true)
    }

    /// Запомнить слово хозяина об учёбе без него: оно действует и после перезапуска.
    ///
    /// # Errors
    /// Папка не пишется.
    pub fn allow_study(&self, on: bool) -> io::Result<()> {
        let mark = self.dir().join(OFF);
        if !on {
            fs::create_dir_all(self.dir())?;
            return File::create(mark).map(drop);
        }
        match fs::remove_file(mark) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    /// Замок учёбы: учится кто-то один. Держать весь урок. `None`: уже учатся или замок не взять.
    #[must_use]
    pub fn lock_study(&self) -> Option<File> {
        fs::create_dir_all(self.dir()).ok()?;
        let lock = File::create(self.dir().join(LOCK)).ok()?;
        lock.try_lock().is_ok().then_some(lock)
    }

    fn asked(&self) -> Vec<(AppId, String)> {
        let text = fs::read_to_string(self.dir().join(ASKED)).unwrap_or_default();
        let one = |line: &str| {
            let (app, end) = line.split_once('\t')?;
            Some((AppId::new(app)?, end.to_owned()))
        };
        text.lines().filter_map(one).collect()
    }

    fn note_asked(&self, app: &AppId, end: &str) -> io::Result<()> {
        let mut all = self.asked();
        all.retain(|(a, _)| a != app);
        all.push((app.clone(), end.replace(['\t', '\n', '\r'], " ")));
        let old = all.len().saturating_sub(MAX_ASKED);
        let line = |(a, end): &(AppId, String)| format!("{a}\t{end}\n");
        fs::create_dir_all(self.dir())?;
        let text: String = all[old..].iter().map(line).collect();
        fs::write(self.dir().join(ASKED), text)
    }

    /// Хозяин просил научиться этой программе.
    ///
    /// # Errors
    /// Папка не пишется.
    pub fn ask_study(&self, app: &AppId) -> io::Result<()> {
        self.note_asked(app, "")
    }

    /// Каким программам просили научиться, и ещё не начато или не кончено.
    #[must_use]
    pub fn study_asked(&self) -> Vec<AppId> {
        let open = |(app, end): (AppId, String)| end.is_empty().then_some(app);
        self.asked().into_iter().filter_map(open).collect()
    }

    /// Учёба по просьбе кончилась: `end` это итог для хозяина.
    ///
    /// # Errors
    /// Папка не пишется.
    pub fn end_study(&self, app: &AppId, end: &str) -> io::Result<()> {
        self.note_asked(app, end)
    }

    /// Чем кончилась учёба по просьбе; пустая строка: ещё идёт. `None`: не просили.
    #[must_use]
    pub fn study_end(&self, app: &AppId) -> Option<String> {
        self.asked()
            .into_iter()
            .find(|(a, _)| a == app)
            .map(|a| a.1)
    }

    /// Урок начался или кончился.
    pub fn mark_lesson(&self) {
        let _ = fs::write(self.dir().join(LAST), "1");
    }

    /// Идёт ли урок в любом процессе или кончился только что.
    fn lesson_near(&self) -> bool {
        let last = fs::metadata(self.dir().join(LAST)).and_then(|m| m.modified());
        // Время записи впереди часов: часы перевели, урок мог быть только что.
        let fresh = |at| {
            SystemTime::now()
                .duration_since(at)
                .map_or(true, |d| d < NEAR)
        };
        let lock = OpenOptions::new().write(true).open(self.dir().join(LOCK));
        last.is_ok_and(fresh)
            || lock.is_ok_and(|f| matches!(f.try_lock(), Err(TryLockError::WouldBlock)))
    }

    /// Голое «хватит» или «стоп»: во время урока и сразу после него это запрет учиться. `None`:
    /// урока рядом нет, слово о другом.
    #[must_use]
    pub fn halt_study(&self) -> Option<io::Result<()>> {
        self.lesson_near().then(|| self.allow_study(false))
    }
}
