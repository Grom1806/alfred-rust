//! Сбылось ли: чистые правила для каждого вида ожидания. Систему здесь не спрашивают, поэтому
//! всё проверяется на любой ОС.
//!
//! О файлах известны только имя, размер и время: содержимое не читается и ничего не запускается.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use alfred_domain::AppId;

/// Через сколько смотреть второй раз: размер готового файла уже не меняется.
const FILE_SETTLES: Duration = Duration::from_secs(2);
/// Окно могло закрыться, чтобы сразу открылось другое (заставка, вход).
const WINDOW_SETTLES: Duration = Duration::from_secs(2);
/// Установщик пишет о программе раньше, чем заканчивает.
const INSTALL_SETTLES: Duration = Duration::from_secs(8);
/// Самое длинное чужое имя вслух, символов.
const MAX_NAME: usize = 80;

/// Файл в «Загрузках».
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FileSeen {
    /// Имя.
    pub name: String,
    /// Размер, байт.
    pub size: u64,
    /// Позднее из времён создания и записи, секунды Unix.
    pub touched: i64,
}

/// Установленная программа.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ProgramSeen {
    /// Название от установщика.
    pub name: String,
    /// Когда запись менялась, секунды Unix.
    pub written: i64,
}

/// Чего ждёт дело: строка события в `alfred-tasks` и обратно. Строка переживает перезапуск.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Event {
    /// Докачался файл, начиная с момента `since`.
    Download { all: bool, since: i64 },
    /// Установилась программа; пустое имя - любая.
    Install { since: i64, name: String },
    /// Закрылась. `later`: в момент просьбы и так была закрыта, сначала должна открыться.
    Closed { app: AppId, later: bool },
    /// Открылась.
    Opened { app: AppId },
}

impl Event {
    /// Строка события.
    pub(crate) fn key(&self) -> String {
        match self {
            Self::Download { all, since } => {
                format!("download:{}:{since}", if *all { "all" } else { "one" })
            }
            Self::Install { since, name } => {
                let name: String = name
                    .chars()
                    .map(|c| if c.is_control() { ' ' } else { c })
                    .collect();
                format!("installed:{since}:{name}")
            }
            Self::Closed { app, later: false } => format!("app_closed:{}", app.as_str()),
            Self::Closed { app, later: true } => format!("app_closed_later:{}", app.as_str()),
            Self::Opened { app } => format!("app_opened:{}", app.as_str()),
        }
    }

    /// Событие из строки; чужие строки (`idle`) не наши.
    pub(crate) fn parse(key: &str) -> Option<Self> {
        let (kind, rest) = key.split_once(':')?;
        Some(match kind {
            "download" => {
                let (all, since) = rest.split_once(':')?;
                Self::Download {
                    all: all == "all",
                    since: since.parse().ok()?,
                }
            }
            "installed" => {
                let (since, name) = rest.split_once(':')?;
                Self::Install {
                    since: since.parse().ok()?,
                    name: name.to_owned(),
                }
            }
            "app_closed" | "app_closed_later" => Self::Closed {
                app: AppId::new(rest)?,
                later: kind == "app_closed_later",
            },
            "app_opened" => Self::Opened {
                app: AppId::new(rest)?,
            },
            _ => return None,
        })
    }
}

/// Что увидели.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Look {
    /// Ещё нет.
    No,
    /// Похоже, что да: посмотреть ещё раз через это время.
    Soon(Duration),
    /// Да. Имена того, что скачалось или установилось.
    Yes(Vec<String>),
}

/// Недокачанный или служебный файл.
fn is_partial(name: &str) -> bool {
    alfred_files::unfinished(name) || name.starts_with("~$") || name.starts_with('.')
}

/// Качается ли что-нибудь сейчас, судя по именам.
pub(crate) fn downloading(files: &[FileSeen]) -> bool {
    files
        .iter()
        .any(|f| is_partial(&f.name) && !f.name.starts_with(['~', '.']))
}

/// Чужое имя для речи: без управляющих знаков и не длиннее разумного.
fn spoken(name: &str) -> String {
    name.chars()
        .filter(|c| !c.is_control())
        .take(MAX_NAME)
        .collect()
}

/// Ожидание загрузки.
#[derive(Debug)]
pub(crate) struct Downloads {
    all: bool,
    since: i64,
    /// Что лежало в папке, когда начали смотреть. `None`: смотрим после перезапуска, и новое
    /// узнаётся по времени.
    before: Option<HashMap<String, u64>>,
    /// Размеры недокачанного вначале: брошенное давно не растёт, его не ждём.
    stale: HashMap<String, u64>,
    last: Vec<FileSeen>,
}

impl Downloads {
    pub(crate) fn new(all: bool, since: i64, files: &[FileSeen], restarted: bool) -> Self {
        let sizes = |partial: bool| -> HashMap<String, u64> {
            files
                .iter()
                .filter(|f| is_partial(&f.name) == partial)
                .map(|f| (f.name.clone(), f.size))
                .collect()
        };
        Self {
            all,
            since,
            before: (!restarted).then(|| sizes(false)),
            stale: sizes(true),
            last: Vec::new(),
        }
    }

    fn is_new(&self, f: &FileSeen) -> bool {
        match &self.before {
            // Firefox заранее кладёт пустой файл с готовым именем.
            Some(before) => before.get(&f.name).is_none_or(|size| *size == 0),
            None => f.touched >= self.since,
        }
    }

    pub(crate) fn look(&mut self, files: Vec<FileSeen>) -> Look {
        let partial: HashSet<String> = files
            .iter()
            .filter(|f| is_partial(&f.name))
            .map(|f| f.name.to_lowercase())
            .collect();
        let new: Vec<&FileSeen> = files
            .iter()
            .filter(|f| !is_partial(&f.name) && f.size > 0 && self.is_new(f))
            // Рядом «имя.part»: этот файл ещё пишут.
            .filter(|f| {
                let name = f.name.to_lowercase();
                !alfred_files::unfinished_names(&name).any(|p| partial.contains(&p))
            })
            .collect();
        let ready: Vec<String> = new
            .iter()
            .filter(|f| self.last.contains(f))
            .map(|f| spoken(&f.name))
            .collect();
        let settling = new.len() > ready.len();
        let running = files
            .iter()
            .any(|f| is_partial(&f.name) && self.stale.get(&f.name) != Some(&f.size));
        let look = if !ready.is_empty() && !(self.all && (running || settling)) {
            Look::Yes(ready)
        } else if settling {
            Look::Soon(FILE_SETTLES)
        } else {
            Look::No
        };
        self.last = files;
        look
    }
}

/// Ожидание установки.
#[derive(Debug)]
pub(crate) struct Installs {
    since: i64,
    name: String,
    before: Option<HashSet<String>>,
    last: Vec<ProgramSeen>,
}

impl Installs {
    pub(crate) fn new(since: i64, name: &str, now: &[ProgramSeen], restarted: bool) -> Self {
        Self {
            since,
            name: name.to_owned(),
            before: (!restarted).then(|| now.iter().map(|p| p.name.clone()).collect()),
            last: Vec::new(),
        }
    }

    pub(crate) fn look(&mut self, programs: Vec<ProgramSeen>) -> Look {
        let fresh: Vec<ProgramSeen> = programs
            .into_iter()
            .filter(|p| {
                if self.name.is_empty() {
                    // Чужие программы обновляют свои записи сами: без имени ждём только новую.
                    match &self.before {
                        Some(before) => !before.contains(&p.name),
                        None => p.written >= self.since,
                    }
                } else {
                    p.written >= self.since && same_program(&self.name, &p.name)
                }
            })
            .collect();
        let look = if fresh.is_empty() {
            Look::No
        } else if fresh == self.last {
            Look::Yes(fresh.iter().map(|p| spoken(&p.name)).collect())
        } else {
            Look::Soon(INSTALL_SETTLES)
        };
        self.last = fresh;
        look
    }
}

/// Та ли это программа: слова хозяина («телеграма») против названия («Telegram Desktop»).
fn same_program(said: &str, name: &str) -> bool {
    let mut words = alfred_fuzzy::Lexicon::new();
    for w in name.split_whitespace() {
        words.add(&w.to_lowercase(), ());
    }
    words.add(&name.to_lowercase(), ());
    let said = said.to_lowercase();
    let mut parts = said.split_whitespace().peekable();
    parts.peek().is_some() && parts.all(|w| words.best(&[w]).is_some_and(|m| m.score >= 0.8))
}

/// Ожидание закрытия программы.
#[derive(Debug)]
pub(crate) struct Closing {
    /// Была ли открыта: закрытое с самого начала не «закрылось».
    was_open: bool,
    /// Окна, какими их видели в последний раз.
    windows: Vec<u64>,
    missing: bool,
}

impl Closing {
    pub(crate) const fn new(later: bool) -> Self {
        Self {
            was_open: !later,
            windows: Vec::new(),
            missing: false,
        }
    }

    /// `windows`: окна программы сейчас. `shown`: видно ли ещё окно, которое из списка пропало:
    /// на другом рабочем столе Windows оно не показано, но и не закрыто.
    pub(crate) fn look(&mut self, windows: &[u64], shown: &dyn Fn(u64) -> bool) -> Look {
        if !windows.is_empty() {
            self.was_open = true;
            self.missing = false;
            windows.clone_into(&mut self.windows);
            return Look::No;
        }
        if !self.was_open || self.windows.iter().any(|w| shown(*w)) {
            self.missing = false;
            return Look::No;
        }
        if std::mem::replace(&mut self.missing, true) {
            Look::Yes(Vec::new())
        } else {
            Look::Soon(WINDOW_SETTLES)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str, size: u64, touched: i64) -> FileSeen {
        FileSeen {
            name: name.into(),
            size,
            touched,
        }
    }

    fn yes(names: &[&str]) -> Look {
        Look::Yes(names.iter().map(|s| (*s).to_owned()).collect())
    }

    #[test]
    fn a_download_is_done_when_its_real_name_stops_growing() {
        let start = [
            file("старый.pdf", 10, 1),
            file("брошено.crdownload", 5, 1),
            file("Unconfirmed 1.crdownload", 7, 90),
        ];
        let mut one = Downloads::new(false, 100, &start, false);
        assert_eq!(one.look(start.to_vec()), Look::No);
        // Рядом с готовым именем ещё лежит недокачанное: Firefox.
        let growing = vec![file("новый.zip", 3, 101), file("новый.zip.part", 3, 101)];
        assert_eq!(one.look(growing), Look::No);
        let done = vec![file("старый.pdf", 10, 1), file("новый.zip", 9, 102)];
        assert_eq!(one.look(done.clone()), Look::Soon(FILE_SETTLES));
        assert_eq!(one.look(done), yes(&["новый.zip"]));
    }

    #[test]
    fn all_downloads_wait_for_the_running_but_not_for_the_abandoned() {
        let start = [file("брошено.crdownload", 5, 1), file("б.crdownload", 1, 1)];
        let mut all = Downloads::new(true, 100, &start, false);
        let half = vec![
            file("брошено.crdownload", 5, 1),
            file("б.crdownload", 8, 110),
            file("а.zip", 9, 105),
        ];
        assert_eq!(all.look(half.clone()), Look::Soon(FILE_SETTLES));
        assert_eq!(all.look(half), Look::No);
        let done = vec![
            file("брошено.crdownload", 5, 1),
            file("а.zip", 9, 105),
            file("б.zip", 9, 120),
        ];
        assert_eq!(all.look(done.clone()), Look::Soon(FILE_SETTLES));
        assert_eq!(all.look(done), yes(&["а.zip", "б.zip"]));
    }

    #[test]
    fn what_happened_while_alfred_was_away_is_not_lost() {
        let now = vec![file("старый.pdf", 10, 1), file("ночью.zip", 9, 150)];
        let mut d = Downloads::new(false, 100, &now, true);
        assert_eq!(d.look(now.clone()), Look::Soon(FILE_SETTLES));
        assert_eq!(d.look(now), yes(&["ночью.zip"]));
        // Программа была открыта, когда просили, а после перезапуска её окон нет.
        let mut c = Closing::new(false);
        assert_eq!(c.look(&[], &|_| false), Look::Soon(WINDOW_SETTLES));
        assert_eq!(c.look(&[], &|_| false), yes(&[]));
    }

    #[test]
    fn a_program_closes_only_after_it_was_open_and_its_window_is_really_gone() {
        let mut c = Closing::new(true);
        assert_eq!(c.look(&[], &|_| false), Look::No);
        assert_eq!(c.look(&[7], &|_| true), Look::No);
        // Другой рабочий стол: окна нет в списке, но оно живо.
        assert_eq!(c.look(&[], &|_| true), Look::No);
        assert_eq!(c.look(&[], &|_| false), Look::Soon(WINDOW_SETTLES));
        // Заставка сменилась окном.
        assert_eq!(c.look(&[8], &|_| true), Look::No);
        assert_eq!(c.look(&[], &|_| false), Look::Soon(WINDOW_SETTLES));
        assert_eq!(c.look(&[], &|_| false), yes(&[]));
    }

    #[test]
    fn an_install_is_the_new_or_the_named_program() {
        let p = |name: &str, written| ProgramSeen {
            name: name.into(),
            written,
        };
        let start = [p("Microsoft Edge", 1)];
        let after = vec![p("Microsoft Edge", 150), p("Telegram Desktop", 160)];
        let mut any = Installs::new(100, "", &start, false);
        assert_eq!(any.look(start.to_vec()), Look::No);
        assert_eq!(any.look(after.clone()), Look::Soon(INSTALL_SETTLES));
        assert_eq!(any.look(after.clone()), yes(&["Telegram Desktop"]));
        let mut named = Installs::new(100, "телеграма", &start, false);
        assert_eq!(named.look(after.clone()), Look::Soon(INSTALL_SETTLES));
        assert_eq!(named.look(after.clone()), yes(&["Telegram Desktop"]));
        let mut other = Installs::new(100, "фотошоп", &start, false);
        assert_eq!(other.look(after), Look::No);
    }

    #[test]
    fn events_survive_the_trip_to_disk() {
        let app = AppId::new("notepad").unwrap();
        for e in [
            Event::Download {
                all: true,
                since: 5,
            },
            Event::Install {
                since: 5,
                name: "a:b".into(),
            },
            Event::Closed {
                app: app.clone(),
                later: true,
            },
            Event::Opened { app },
        ] {
            assert_eq!(Event::parse(&e.key()), Some(e));
        }
        assert_eq!(Event::parse("idle"), None);
    }
}
