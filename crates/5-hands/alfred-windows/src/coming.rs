//! Окно, которое по просьбе хозяина открывает сама Windows: вывести его вперёд.
//!
//! Сайт, файл, папку, Корзину, настройки показывает не Альфред, а оболочка, и пришедшее окно
//! остаётся позади: передний план Windows отдаёт только программе, у которой был последний ввод, а
//! хозяин говорил голосом. Проба 24.12 на чистой Windows: из Блокнота так остались позади сайт,
//! папка, Корзина, настройки, текстовый файл и диспетчер задач, кнопка лишь мигала на панели.
//!
//! Здесь решается, какое из окон открылось. Ждёт его и выводит `sys/coming.rs`, отдельным потоком:
//! ответ хозяину из-за этого не задерживается.

use std::path::Path;

/// Что сейчас откроет оболочка.
#[derive(Debug, Clone, Copy)]
pub enum Opens<'a> {
    /// Сайт в браузере по умолчанию.
    Site,
    /// Файл в программе, которой он открывается.
    File(&'a Path),
    /// Окно этой программы: папка и Корзина в `explorer.exe`, настройки.
    Program(&'a str),
}

/// Ожидание такого окна. Заводится до запуска: тогда видно, какие окна уже стояли и что было
/// впереди.
#[derive(Debug)]
pub struct Coming(#[cfg(windows)] crate::sys::Coming);

impl Coming {
    /// Запомнить, что стоит на экране до запуска.
    #[must_use]
    pub fn before(opens: Opens<'_>) -> Self {
        #[cfg(windows)]
        return Self(crate::sys::Coming::before(opens));
        #[cfg(not(windows))]
        {
            let _ = opens;
            Self()
        }
    }

    /// Запуск принят: вывести окно вперёд, когда оно придёт. Возвращается сразу.
    ///
    /// Окно не выводится, если хозяин тем временем щёлкнул, печатает или ушёл в другое: передний
    /// план выбрал он. Взялся за следующее дело и сам Альфред: его клавиши ушли бы в чужое окно.
    /// Поверх игры и видео на весь экран оно тоже не встаёт.
    pub fn bring(self) {
        #[cfg(windows)]
        self.0.bring();
    }
}

/// Окно на экране.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) struct Shown {
    pub(crate) handle: u64,
    pub(crate) title: String,
    /// Имя файла программы; у программ Магазина той, что внутри общей рамки.
    pub(crate) exe: String,
    /// Переписка, почта, банк или браузер: такие окна всплывают и сами.
    pub(crate) personal: bool,
}

/// По чему узнаётся открытое окно.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) struct Mark {
    /// Программа, которая откроет. `None`: Windows её не назвала.
    pub(crate) exe: Option<String>,
    /// Имя открытого файла: программы пишут его в заголовок.
    pub(crate) file: Option<String>,
}

#[cfg_attr(not(windows), allow(dead_code))]
impl Mark {
    /// Открытое окно среди `now` (сверху вниз); `had` стояли до запуска. `late`: подождали, и
    /// годится то, в котором ничего не сменилось (та же страница, уже открытый файл).
    pub(crate) fn window(&self, had: &[Shown], now: &[Shown], late: bool) -> Option<u64> {
        let new = |w: &&Shown| had.iter().all(|h| h.handle != w.handle);
        let turned = |w: &&Shown| !had.contains(w);
        let ours = |w: &&Shown| match &self.exe {
            Some(exe) => stem(exe) == stem(&w.exe),
            None => self.file.is_none() && alfred_domain::is_browser(&w.exe),
        };
        let named = |w: &&Shown| {
            let file = self.file.as_deref();
            file.is_some_and(|f| alfred_desktop::names_file(&w.title, f, w.personal))
        };
        // Сменилось имя в окне программы документов, а файла оно не называет: это другой документ.
        let shows = |w: &&Shown| {
            named(w) || ours(w) && (self.file.is_none() || alfred_domain::is_browser(&w.exe))
        };
        let come = now
            .iter()
            .find(|w| new(w) && (ours(w) || named(w)))
            .or_else(|| now.iter().find(|w| turned(w) && shows(w)));
        let same = || {
            let mut own = now.iter().filter(ours);
            match &self.file {
                // Файлом занялась не та программа, которую назвала Windows.
                Some(_) => now.iter().find(named).or_else(|| {
                    let any = |w: &&Shown| new(w) && !w.personal;
                    now.iter().find(any)
                }),
                // Которое из нескольких, не узнать: остаётся как есть.
                None => own.next().filter(|_| own.next().is_none()),
            }
        };
        let found = come.or_else(|| late.then(same).flatten());
        found.map(|w| w.handle)
    }
}

/// Имя программы без пути и расширения: `soffice.exe` запускает, а окно рисует `soffice.bin`.
fn stem(exe: &str) -> String {
    let file = exe.rsplit(['\\', '/']).next().unwrap_or_default();
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    stem.to_lowercase()
}

#[cfg(test)]
mod tests;
