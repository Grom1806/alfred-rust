//! Дорога назад из новой вкладки. Своего прошлого у неё нет, и «назад» браузера в ней не работает,
//! а хозяин хочет туда, откуда ушли: в прежнюю вкладку того же окна.
//!
//! Правила:
//! - вкладку узнаём по заголовку окна в миг ухода: он только сравнивается и наружу не идёт;
//! - вкладку выбираем, ничего не закрывая и не нажимая на странице;
//! - прежней вкладки уже нет или похожих две: остаёмся на месте;
//! - давний уход забывается: «назад» под вечер не про утреннюю вкладку.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use alfred_desktop::Desktop;
use alfred_domain::{ActionKind, WindowRef};

use crate::tab_close::{Tab, is_browser};
use crate::{Clock, Executor, IntentLog};

/// Больше уходов не помним.
const MAX: usize = 16;
/// Столько помнится уход: длинную статью читают и дольше получаса.
const FRESH: Duration = Duration::from_hours(1);

/// Свой шаг увёл из вкладки.
struct Left {
    window: WindowRef,
    title: Box<str>,
    at: Duration,
}

/// Откуда уходили свои шаги, последний в конце.
#[derive(Default)]
pub(crate) struct WayBack(Mutex<Vec<Left>>);

impl WayBack {
    /// Уходы, которые к `now` ещё помнятся.
    fn fresh(&self, now: Duration) -> MutexGuard<'_, Vec<Left>> {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        all.retain(|left| now.saturating_sub(left.at) < FRESH);
        all
    }

    fn left(&self, from: Left) {
        let mut all = self.fresh(from.at);
        if let Some(last) = all.last_mut()
            && last.window == from.window
            && last.title == from.title
        {
            last.at = from.at;
            return;
        }
        if all.len() == MAX {
            all.remove(0);
        }
        all.push(from);
    }

    /// Заголовок, с которым ушли из этого окна последним; второй раз он не вернётся.
    pub(crate) fn take(&self, window: WindowRef, now: Duration) -> Option<Box<str>> {
        let mut all = self.fresh(now);
        let last = all.iter().rposition(|left| left.window == window)?;
        Some(all.remove(last).title)
    }
}

impl<D: Desktop, C: Clock, L: IntentLog> Executor<D, C, L> {
    /// Перед своим шагом: он может увести из вкладки, на которую смотрит хозяин.
    pub(crate) fn note_way_back(&self, kind: &ActionKind) {
        let stays = matches!(
            kind,
            ActionKind::WebBack | ActionKind::WebScroll { .. } | ActionKind::FindOnPage { .. }
        );
        if stays || !crate::aim::may_leave(kind) {
            return;
        }
        if let Ok(Some(window)) = self.desktop.foreground()
            && is_browser(&self.desktop, window)
            && let Ok(Some(title)) = self.desktop.window_title(window)
        {
            let at = self.clock.now();
            self.way_back.left(Left { window, title, at });
        }
    }
}

/// Единственная вкладка с таким заголовком окна: самое длинное совпадение.
pub(crate) fn the_one<'t, T: std::borrow::Borrow<Tab>>(
    tabs: &'t [T],
    title: &str,
) -> Option<&'t Tab> {
    let tabs = || tabs.iter().map(std::borrow::Borrow::borrow);
    let best = tabs().map(|t| alike(title, t.page())).max()?;
    let mut fits = tabs().filter(|t| alike(title, t.page()) == best);
    let first = fits.next().filter(|_| best > 0)?;
    fits.next().is_none().then_some(first)
}

/// Сколько букв общего у заголовка окна и имени вкладки; 0: это другая вкладка. В заголовке за
/// именем вкладки стоит название браузера, а к имени вкладки браузер дописывает своё
/// («воспроизводится звук»).
fn alike(title: &str, tab: &str) -> usize {
    let starts = |long: &str, short: &str| {
        let rest = long.strip_prefix(short);
        !short.is_empty() && rest.is_some_and(|r| r.is_empty() || r.starts_with(' '))
    };
    let page = [" - ", " – ", " — "]
        .iter()
        .filter_map(|dash| title.rfind(dash))
        .max()
        .map_or(title, |at| &title[..at]);
    if starts(title, tab) {
        tab.len()
    } else if starts(tab, page) {
        page.len()
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tab_is_known_by_the_title_of_its_window() {
        let title = "Photosynthese – Wikipedia - Google Chrome";
        let whole = alike(title, "Photosynthese – Wikipedia");
        assert!(whole > alike(title, "Photosynthese"));
        assert_eq!(
            alike(title, "Photosynthese – Wikipedia - Воспроизводится звук"),
            whole
        );
        assert!(alike("Почта и ещё 2 страницы — Личный: Microsoft Edge", "Почта") > 0);
        for other in ["Chlorophylle – Wikipedia", "Photo", ""] {
            assert_eq!(alike(title, other), 0, "{other}");
        }
    }
}
