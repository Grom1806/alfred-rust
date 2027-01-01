//! Индекс запускаемых программ: «любая установленная программа, а не пять».
//!
//! Источники: ярлыки меню «Пуск» (общие и пользовательские, рекурсивно, только `.lnk`) и
//! программы из Магазина (`shell:AppsFolder`, только Windows). Индекс собирается в фоновом потоке
//! ([`AppIndex::spawn`]) и кладётся в `%LOCALAPPDATA%\alfred\apps-index.json` вместе с
//! отпечатком папок, подписью пакетов Магазина и временем изменения каждого ярлыка. Следующий
//! запуск отдаёт кэш сразу (до любых проверок); пересборка идёт в фоне, если папки или пакеты
//! изменились либо кэш старше суток, и разбирает через оболочку только изменившиеся ярлыки
//! (остальные берутся из кэша), в нескольких потоках. Свежий индекс присылается, только если
//! он отличается от кэшированного. Поиск ([`AppIndex::lookup`]) — нечёткий, через
//! [`alfred_fuzzy::Lexicon`]: «фотошоп» находит «Adobe Photoshop 2026».
//!
//! Чистые части (фильтры, алиасы, кэш, поиск) работают на любой ОС и проверяются тестами;
//! на других ОС индекс пуст, а запуск отдаёт [`DesktopError::Unavailable`].

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};

use alfred_desktop::DesktopError;
use alfred_fuzzy::Lexicon;

mod also;
mod cache;
mod names;
mod refresh;
mod scan;
mod side;
#[cfg_attr(not(windows), allow(dead_code))]
mod tools;

#[cfg(windows)]
#[path = "../sys/shell_link.rs"]
mod shell_link;
#[cfg(windows)]
pub use shell_link::LinkPlace;
#[cfg(windows)]
pub(crate) use shell_link::put_link;

#[cfg(test)]
mod tests;

pub(crate) use also::also_known;
pub use cache::{Cached, load_cache, save_cache};
pub(crate) use names::{aliases, join_words, strip_all};
pub use names::{is_noise, strip_vendor};
pub use scan::{folder_stamp, scan_roots};
pub(crate) use side::{is_side, side_name};

use cache::cache_path;
use names::{build_lexicon, sort_dedupe};
use refresh::{background, platform_scan};
use scan::default_roots;

/// Как запустить программу.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Launch {
    /// Ярлык `.lnk` из меню «Пуск».
    Shortcut(PathBuf),
    /// Программа без ярлыка: путь к exe (инструменты Windows, `App Paths`).
    Program(PathBuf),
    /// Программа из Магазина: AUMID (`shell:AppsFolder\<AUMID>`).
    Aumid(Box<str>),
}

/// Запись индекса.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppEntry {
    /// Отображаемое имя.
    pub name: Box<str>,
    /// Способ запуска.
    pub launch: Launch,
    /// Имя exe цели ярлыка строчными (`chrome.exe`), если определилось: по нему потом ищут окна.
    pub exe_hint: Option<Box<str>>,
    /// Как программа называет себя сама: имя ярлыка в Проводнике, описание и продукт из exe.
    /// Ярлык «Npp» ведёт на программу «Notepad++», и зовут её вторым именем.
    pub also: Vec<Box<str>>,
    /// Цель или аргументы ярлыка говорят, что это не сама программа: справка, сайт, безопасный
    /// режим.
    pub side: bool,
}

/// Что известно о цели ярлыка.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Target {
    /// Имя exe строчными, если цель это программа.
    pub exe: Option<Box<str>>,
    /// Другие имена программы ([`AppEntry::also`]).
    pub also: Vec<Box<str>>,
    /// Не сама программа ([`AppEntry::side`]).
    pub side: bool,
}

/// Полный путь цели ярлыка записи: по нему процесс программы отличается от тёзки.
#[cfg(windows)]
pub(crate) fn target_of(entry: &AppEntry) -> Option<String> {
    match &entry.launch {
        Launch::Shortcut(lnk) => shell_link::LinkReader::new()?.target_path(lnk.to_str()?),
        Launch::Program(exe) => exe.to_str().map(str::to_owned),
        Launch::Aumid(_) => None,
    }
}

/// Индекс программ с нечётким поиском.
#[derive(Debug, Default)]
pub struct AppIndex {
    entries: Vec<AppEntry>,
    lexicon: Option<Lexicon<usize>>,
}

impl AppEntry {
    /// Программа без ярлыка: её зовут точным именем, на слух она не угадывается.
    #[must_use]
    pub const fn is_tool(&self) -> bool {
        matches!(self.launch, Launch::Program(_))
    }
}

impl AppIndex {
    /// Пустой индекс.
    #[must_use]
    pub fn empty() -> Self {
        Self::default()
    }

    /// Индекс из записей: отсортирован по имени, дубли по имени убраны (ярлык предпочтительнее
    /// записи Магазина — у него известен exe).
    #[must_use]
    pub fn from_entries(entries: Vec<AppEntry>) -> Self {
        Self {
            entries: sort_dedupe(entries),
            lexicon: None,
        }
    }

    /// Все записи (отсортированы по имени без учёта регистра).
    #[must_use]
    pub fn entries(&self) -> &[AppEntry] {
        &self.entries
    }

    /// Число программ.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Пуст ли индекс.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Полная сборка из стандартных мест: меню «Пуск» и (на Windows) папка приложений и
    /// инструменты без ярлыка.
    #[must_use]
    pub fn scan() -> Self {
        platform_scan(&default_roots()).index
    }

    /// Запускает сборку в фоне. Первым приходит индекс из кэша (если он есть), затем — свежий,
    /// если кэш устарел или его нет. Если кэш свеж, приходит только он.
    #[must_use]
    pub fn spawn() -> Receiver<Self> {
        let (tx, rx) = mpsc::channel();
        // Не удалось создать поток — канал просто закрыт, индекс останется пустым.
        let _ = std::thread::Builder::new()
            .name("app-index".into())
            .spawn(move || background(&tx, cache_path().as_deref(), &default_roots()));
        rx
    }

    /// Находит программу по словам из речи («гугл хром», «фотошоп»).
    pub fn lookup(&mut self, words: &[&str]) -> Option<&AppEntry> {
        if self.lexicon.is_none() {
            self.lexicon = Some(build_lexicon(&self.entries));
        }
        let found = self.lexicon.as_mut()?.best(words)?;
        self.entries.get(found.value)
    }
}

/// Запустить программу; вернуть номер процесса или 0, если оболочка передала запуск чужому
/// процессу (так бывает для программ Магазина и уже запущенных программ).
pub fn launch(entry: &AppEntry) -> Result<u32, DesktopError> {
    #[cfg(windows)]
    {
        let target = match &entry.launch {
            Launch::Shortcut(p) | Launch::Program(p) => p
                .to_str()
                .ok_or(DesktopError::LaunchFailed("путь программы не в UTF-8"))?
                .to_owned(),
            Launch::Aumid(a) => format!("shell:AppsFolder\\{a}"),
        };
        shell_link::open(&target).map_err(|e| match e {
            shell_link::OpenFail::NotFound => DesktopError::LaunchFailed("программа не найдена"),
            shell_link::OpenFail::Other(why) => DesktopError::LaunchFailed(why),
        })
    }
    #[cfg(not(windows))]
    {
        let _ = entry;
        Err(DesktopError::Unavailable)
    }
}
