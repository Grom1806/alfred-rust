//! Записать новый файл и дописать в конец или начало готового, не открывая его окна. Окно, где он уже
//! открыт, при этом видно.

use std::cell::Cell;

use alfred_desktop::Desktop;
use alfred_domain::{ActionOutcome, AppId, WindowRef};

use super::failed;
use crate::{
    Before, Clock, Detail, Executor, FileDone, FileHands, HandsError, IntentLog, Wrote,
    names_passwords,
};

/// Дописанное мимо окна пропало бы при первом же сохранении оттуда.
const UNSAVED: &str = "он открыт, и в окне есть несохранённый текст; сперва сохраните его там";
const PASSWORDS: &str = "судя по имени, там пароли, а такие файлы я не трогаю";
/// Окно само файл не перечитывает.
pub const STALE: &str = ". Он открыт, в окне пока старый текст: откройте файл заново";

/// Как файл виден среди окон.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Shown {
    No,
    Open,
    Unsaved,
}

pub(super) fn to_ready<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    f: &dyn FileHands,
    (name, top): (&str, bool),
    text: &str,
) -> ActionOutcome {
    let open = Cell::new(false);
    let shut = |found: &str| {
        if names_passwords(found) {
            return Some(HandsError::Refused(PASSWORDS));
        }
        let shown = shown(&ex.desktop, found);
        open.set(shown == Shown::Open);
        (shown == Shown::Unsaved).then_some(HandsError::Failed(UNSAVED))
    };
    match f.append_text(name, text, top, &shut) {
        Ok(done) => ex.file_done(Ok(told(done, open.get()))),
        Err(e) => {
            ex.name_several(f, name, false, Some(&e));
            failed(e)
        }
    }
}

/// Записать новый файл. Свой же, созданный этой просьбой, переписывается, если в окне нет несохранённого.
pub(super) fn to_new<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    f: &dyn FileHands,
    (name, folder): (&str, &str),
    text: &str,
) -> ActionOutcome {
    let open = Cell::new(false);
    let busy = |found: &str| {
        let shown = shown(&ex.desktop, found);
        open.set(shown == Shown::Open);
        shown == Shown::Unsaved
    };
    let read = |found: &str| ex.seen_text(found);
    let before = Before {
        busy: &busy,
        read: &read,
    };
    match f.write_text(name, folder, text, &before) {
        Err(e) => failed(e),
        Ok((done, how)) => {
            // Новый файл ни в каком окне не открыт, а тот, рядом с которым он лёг, не изменился.
            let changed = matches!(how, Wrote::Again | Wrote::Fixed { .. });
            let open = changed && open.get();
            let name = done.name.clone();
            let outcome = ex.file_done(Ok(told(done, open)));
            if matches!(how, Wrote::Fixed { .. } | Wrote::Beside(_)) {
                ex.put_detail(Detail::Wrote { name, how, open });
            }
            outcome
        }
    }
}

/// Файл, открытый в окне: там пока прежний текст.
fn told(mut done: FileDone, open: bool) -> FileDone {
    if open {
        done.name = format!("{}{STALE}", done.name).into();
    }
    done
}

/// Открыт ли файл `name` в каком-нибудь окне. Свёрнутые окна видны только у Блокнота.
fn shown<D: Desktop>(desktop: &D, name: &str) -> Shown {
    let mut all: Vec<WindowRef> = desktop.stacked().unwrap_or_default();
    all.extend(
        AppId::new("notepad")
            .and_then(|app| desktop.find_app(&app).ok())
            .unwrap_or_default(),
    );
    let title = |w: WindowRef| desktop.window_title(w).ok().flatten();
    all.into_iter()
        .filter_map(title)
        .map(|title| in_title(&title, name))
        .max()
        .unwrap_or(Shown::No)
}

impl<D: Desktop, C: Clock, L: IntentLog> Executor<D, C, L> {
    /// Открыт ли файл `name` в окне впереди. Папка перед именем не сверяется: заголовок её не знает.
    pub fn front_shows(&self, name: &str) -> bool {
        let name = name.rsplit(['\\', '/']).next().unwrap_or(name).trim();
        let front = self.desktop.foreground().ok().flatten();
        let title = front.and_then(|w| self.desktop.window_title(w).ok().flatten());
        !name.is_empty() && title.is_some_and(|title| in_title(&title, name) != Shown::No)
    }
}

/// Назван ли файл в заголовке редактора и стоит ли у него знак несохранённого: «*список.txt –
/// Editor», «● список.txt - Code», «*C:\\Проба\\список.txt - Notepad++». Блокнот пишет имя и без вида.
fn in_title(title: &str, name: &str) -> Shown {
    const MARKS: [char; 3] = ['*', '●', '•'];
    let (title, name) = (title.trim().to_lowercase(), name.to_lowercase());
    let bare = title.trim_start_matches(|c| MARKS.contains(&c) || c == ' ');
    let stem = name.rsplit_once('.').map_or(&*name, |(stem, _)| stem);
    let starts = |at: usize| at == 0 || bare[..at].ends_with(['\\', '/']);
    let whole = bare
        .match_indices(&*name)
        .find(|(at, _)| starts(*at))
        .map(|(at, _)| &bare[at + name.len()..])
        .filter(|rest| !rest.starts_with(|c: char| c.is_alphanumeric() || c == '.'));
    let short = || {
        let rest = bare.strip_prefix(stem)?;
        let mut next = rest.chars();
        let ends = next.next() == Some('*')
            || rest.starts_with(' ') && next.next().is_some_and(|c| "-–—".contains(c));
        ends.then_some(rest)
    };
    match whole.or_else(short) {
        None => Shown::No,
        Some(rest) if bare.len() < title.len() || rest.trim_start().starts_with(MARKS) => {
            Shown::Unsaved
        }
        Some(_) => Shown::Open,
    }
}

#[cfg(test)]
mod tests {
    use super::{Shown, in_title};

    #[test]
    fn an_unsaved_window_is_known_by_its_title() {
        for (title, seen) in [
            ("*список.txt – Editor", Shown::Unsaved),
            ("*Список – Блокнот", Shown::Unsaved),
            ("● список.txt - дом - Visual Studio Code", Shown::Unsaved),
            (r"*C:\Проба\список.txt - Notepad++", Shown::Unsaved),
            ("Список – Блокнот", Shown::Open),
            (r"C:\Проба\список.txt - Notepad++", Shown::Open),
            ("*мой список.txt – Блокнот", Shown::No),
            ("*список дел.txt – Блокнот", Shown::No),
            ("*список.txt.bak – Блокнот", Shown::No),
        ] {
            assert!(in_title(title, "список.txt") == seen, "{title}");
        }
    }
}
