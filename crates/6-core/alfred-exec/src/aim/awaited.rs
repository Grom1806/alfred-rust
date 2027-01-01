//! Окно, которое откроет сама Windows: файл, сайт, страница настроек.
//!
//! Она отвечает «принято» раньше, чем окно появится, и до его прихода впереди стоит окно хозяина.
//! Поэтому прежнее окно перестаёт быть целью сразу, а новое узнаётся по тому, что открывали.

use std::time::Duration;

use alfred_desktop::{Desktop, names_file};
use alfred_domain::{ActionKind, AppId, SystemOp, WindowRef};

use super::clicks;
use crate::{Clock, Executor, IntentLog};

/// Чего ждём.
#[derive(Debug, Clone, PartialEq, Eq)]
enum What {
    /// Файл или папка: программа обычно пишет имя в заголовок. Имена: на диске и в просьбе
    /// («Загрузки» на диске зовутся `Downloads`).
    File([Box<str>; 2]),
    /// Сайт: годится только браузер.
    Site,
    /// Окно самой Windows: настройки, Корзина, диспетчер задач.
    System,
}

/// Окно впереди и его заголовок.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Seen {
    window: WindowRef,
    title: Option<Box<str>>,
}

impl Seen {
    fn of<D: Desktop>(desktop: &D, window: WindowRef) -> Self {
        Self {
            window,
            title: desktop.window_title(window).ok().flatten(),
        }
    }
}

/// Экран перед открытием.
#[derive(Debug, Clone, Default)]
pub(super) struct Before {
    front: Option<Seen>,
    /// Какие окна уже стояли: остальные пришли потом.
    stood: Vec<WindowRef>,
    at: Duration,
}

impl Before {
    pub(super) fn now<D: Desktop>(desktop: &D, at: Duration) -> Self {
        let front = desktop.foreground().ok().flatten();
        Self {
            front: front.map(|window| Seen::of(desktop, window)),
            stood: desktop.stacked().unwrap_or_default(),
            at,
        }
    }
}

/// Ожидаемое окно: что открыли и что было на экране до этого.
#[derive(Debug, Clone)]
pub(super) struct Awaited {
    what: What,
    before: Before,
}

/// Открывает ли это действие окно через саму Windows.
pub(super) const fn opens_outside(kind: &ActionKind) -> bool {
    match kind {
        ActionKind::OpenFile { .. } => true,
        kind if kind.shows_site() => true,
        ActionKind::System { op } => matches!(
            op,
            SystemOp::Settings(_)
                | SystemOp::RecycleBin
                | SystemOp::Drive(_)
                | SystemOp::TaskManager
        ),
        _ => false,
    }
}

impl Awaited {
    /// `file`: имя найденного файла. Без него ждём по словам просьбы.
    pub(super) fn new(kind: &ActionKind, file: Option<Box<str>>, before: Before) -> Self {
        let what = match kind {
            ActionKind::OpenFile { query, .. } => {
                let said: Box<str> = query.as_str().into();
                What::File([file.unwrap_or_else(|| said.clone()), said])
            }
            kind if kind.shows_site() => What::Site,
            _ => What::System,
        };
        Self { what, before }
    }

    /// Ждём ли сайт.
    pub(super) const fn site(&self) -> bool {
        matches!(self.what, What::Site)
    }

    /// То ли это окно. Сайт открывается и в том же браузере: тогда меняется заголовок.
    pub(super) fn came<D: Desktop>(&self, desktop: &D, front: WindowRef) -> bool {
        let now = Seen::of(desktop, front);
        match &self.what {
            What::File(names) => {
                let personal = !ordinary(desktop, now.window);
                now.title
                    .is_some_and(|t| names.iter().any(|name| names_file(&t, name, personal)))
            }
            What::Site => {
                crate::tab_close::is_browser(desktop, now.window)
                    && self.before.front.as_ref() != Some(&now)
            }
            What::System => self.other_window(&now),
        }
    }

    /// Время вышло, а имени файла в заголовке нет: программа могла его и не писать. Годится другое
    /// окно, но не переписка, почта или банк: они всплывают сами.
    pub(super) fn came_unnamed<D: Desktop>(&self, desktop: &D, front: WindowRef) -> bool {
        let now = Seen::of(desktop, front);
        matches!(self.what, What::File(_))
            && self.other_window(&now)
            && ordinary(desktop, now.window)
            && !now
                .title
                .is_some_and(|t| alfred_app_maps::private_title(&t))
    }

    fn other_window(&self, now: &Seen) -> bool {
        let before = self.before.front.as_ref();
        before.is_none_or(|b| b.window != now.window)
    }

    /// Файл показала не `app`: пришло обычное окно другой программы.
    fn elsewhere<D: Desktop>(&self, desktop: &D, app: &AppId) -> bool {
        let others = |w: &WindowRef| desktop.observe(*w).is_ok_and(|now| now.app != *app);
        let all = desktop.stacked().unwrap_or_default();
        all.into_iter()
            .filter(|w| !self.before.stood.contains(w))
            .any(|w| others(&w) && ordinary(desktop, w))
    }
}

impl<D: Desktop, C: Clock, L: IntentLog> Executor<D, C, L> {
    /// Файл уже открывает сама Windows, а следующая строка зовёт программу по имени: `open_file`, за
    /// ним `focus notepad`. Окна файла ещё нет, и вперёд вышел бы другой документ хозяина: набор лёг бы
    /// туда. Без окон запустилась бы вторая, пустая. Поэтому сперва ждём, где файл покажется.
    /// Переписка, почта и браузер файлов не правят, их зовут сразу.
    pub fn await_file(&self, kind: &ActionKind) {
        let calls = !matches!(
            kind,
            ActionKind::CloseApp { .. } | ActionKind::MinimizeApp { .. }
        );
        if let Some(app) = kind.app().filter(|app| calls && edits(app)) {
            self.await_shown(Some(app));
        }
    }

    /// То же для строки, которая пишет в окно впереди: `open_file`, за ним `type`. Чей это лист, решают
    /// до набора, а окна файла ещё нет.
    pub fn await_opened(&self) {
        self.await_shown(None);
    }

    fn await_shown(&self, app: Option<&AppId>) {
        let now = {
            let s = self.aim.lock();
            (s.on && !s.now.stopped).then(|| s.now.clone())
        };
        let Some(now) = now else {
            return;
        };
        let file = |wait: &&Awaited| matches!(wait.what, What::File(_));
        let Some(wait) = now.awaited.as_ref().filter(file) else {
            return;
        };
        // Срок один на все вопросы об этом файле: их задают и решая, и делая.
        let until = wait.before.at.saturating_add(self.cfg.window_timeout);
        // Хозяин щёлкнул сам: окно, которое придёт теперь, за своё уже не считается.
        let quiet = || {
            let hand = self.desktop.owner_hand();
            hand.is_some() && clicks(hand) == clicks(now.hand)
        };
        while quiet() && !self.stop.is_cancelled() {
            let elsewhere = || app.is_some_and(|app| wait.elsewhere(&self.desktop, app));
            if self.settle().is_some() || elsewhere() {
                return;
            }
            if self.clock.now() >= until {
                self.settle_unnamed(&now);
                return;
            }
            self.clock.sleep(self.cfg.poll_every);
        }
    }
}

/// Может ли программа показывать документы хозяина: личные зовут сразу.
fn edits(app: &AppId) -> bool {
    app.as_str() == "explorer" || alfred_app_maps::may_capture(app.as_str())
}

/// Обычная программа: не переписка, почта, банк или браузер. Не узнали, какая, значит, нет.
fn ordinary<D: Desktop>(desktop: &D, window: WindowRef) -> bool {
    let exe = desktop.window_exe(window).ok().flatten();
    exe.is_some_and(|exe| exe == "explorer.exe".into() || alfred_app_maps::may_capture(&exe))
}
