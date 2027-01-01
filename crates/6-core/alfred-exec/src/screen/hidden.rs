//! Данные хозяина на экране для мозга: вместо значений метки, а от метки обратно к настоящей подписи.

use std::borrow::Cow;
use std::sync::{Mutex, MutexGuard, PoisonError};

use alfred_desktop::{Desktop, normalize};
use alfred_pocket::{Pocket, Site, Wanted};

use super::ScreenBuilt;
use crate::{Clock, Executor, IntentLog};

impl<D: Desktop, C: Clock, L: IntentLog> Executor<D, C, L> {
    /// Спрятать данные хозяина в готовом экране: форма после вставки показывает их сама. Снимок
    /// окна, где они стоят, мозгу не идёт.
    pub fn hide_mine(&self, built: &mut ScreenBuilt) {
        let Some(pocket) = self.pocket.as_deref() else {
            return;
        };
        let site = self.filled_here(pocket);
        let pocket = lock(pocket);
        for text in [&mut built.full, &mut built.redacted] {
            if let Cow::Owned(hidden) = pocket.mask(text, site.as_ref()) {
                *text = hidden;
                built.image = None;
            }
        }
    }

    /// Строка для мозга или для записей, которые он потом прочтёт, без данных хозяина.
    pub fn without_mine(&self, text: String) -> String {
        let Some(pocket) = self.pocket.as_deref() else {
            return text;
        };
        let site = self.filled_here(pocket);
        match lock(pocket).mask(&text, site.as_ref()) {
            Cow::Owned(hidden) => hidden,
            Cow::Borrowed(_) => text,
        }
    }

    /// Настоящая подпись элемента, в которой мозг видел метку: «Аккаунт Google: [моя почта]».
    pub(crate) fn behind_label(&self, shown: &str) -> Option<String> {
        if !matches!(Wanted::of(shown), Wanted::Pieces(_)) {
            return None;
        }
        let pocket = self.pocket.as_deref()?;
        let site = self.filled_here(pocket);
        let pocket = lock(pocket);
        let shown = normalize(shown);
        let t = self.screen.lock();
        let mut names = t.entries.iter().map(|e| &*e.name);
        names
            .find(|name| normalize(&pocket.mask(name, site.as_ref())) == shown)
            .map(str::to_owned)
    }

    /// Сайт впереди, если он вообще важен: пока Альфред никуда ничего не вписал, страницу ради этого
    /// не читаем.
    fn filled_here(&self, pocket: &Mutex<Pocket>) -> Option<Site> {
        let filled = lock(pocket).has_filled();
        filled.then(|| self.form_site()).flatten()
    }
}

fn lock(pocket: &Mutex<Pocket>) -> MutexGuard<'_, Pocket> {
    pocket.lock().unwrap_or_else(PoisonError::into_inner)
}
