//! Окно, на которое хозяин смотрел, когда говорил, если впереди уже другое: начало просьбы сделал код.
//!
//! «Открой блокнот и запиши туда адрес клиники»: блокнот открывается раньше, чем о просьбе узнаёт мозг,
//! и на его экране уже пустой лист. Адрес стоял на странице за ним, но об этом мозгу никто не говорил:
//! он искал его в памяти и файлах и спрашивал хозяина (25.12, семь просьб из десяти).
//!
//! Мозг узнаёт одно то, что такое окно было. Из обычной программы ещё имена её строк, из личной,
//! браузера и документа ничего: за остальным он сходит сам, и там решают прежние правила.

use std::sync::{Arc, MutexGuard, PoisonError};
use std::time::Duration;

use alfred_desktop::{Desktop, UiHands, UiRole, is_shell_surface};
use alfred_domain::{AppId, WindowRef};

use super::page::private_mark;
use super::seen::read_soon;
use super::{NAME_MAX, TITLE_MAX, as_shown, candidates, choose, clean, document, guards_of};
use crate::{Clock, Executor, IntentLog};

/// Столько ждём имён этого окна. Читаются они после окна впереди, а не рядом с ним: у рук два потока,
/// и третье чтение оставило бы мозг без самого экрана.
const NAMES_WAIT: Duration = Duration::from_millis(150);
/// Знаков и штук его имён: файлы папки, строки списка.
const NAMES_CHARS: usize = 600;
const NAMES_MOST: usize = 20;

/// Такое окно.
pub struct Stood {
    app: AppId,
    browser: bool,
    /// Окно, его заголовок и чем прочитать имена. `None`: само оно мозгу не показывается.
    open: Option<(WindowRef, String, Arc<dyn UiHands>)>,
}

/// Строки об этом окне для мозга: со словами с экрана и без них.
pub struct StoodTold {
    /// Программа, заголовок и имена строк.
    pub full: String,
    /// Одна программа.
    pub redacted: String,
}

impl<D: Desktop, C: Clock, L: IntentLog> Executor<D, C, L> {
    /// Что за окно `window`. `None`: оно и сейчас впереди, уже закрыто, это голый рабочий стол или
    /// программа, куда мозгу не заглянуть никогда. Помнится оно до следующей просьбы, см.
    /// [`Self::his_page`].
    pub fn stood(&self, window: Option<WindowRef>) -> Option<Stood> {
        let front = self.desktop.foreground().ok().flatten();
        let window = window.filter(|w| !self.on_shell(*w));
        self.asked_in(window);
        let window = window.filter(|w| front != Some(*w));
        let title = window.and_then(|w| self.desktop.window_title(w).ok().flatten());
        *self.looked() = window.zip(title.clone());
        let window = window?;
        let app = self.desktop.observe(window).ok()?.app;
        let guards = guards_of(Some(&app), title.as_deref())?;
        let browser = self.browser_in(window);
        let plain = guards.is_empty() && !browser && !document::holds(app.as_str());
        let open = title
            .filter(|title| plain && !private_mark(title))
            .zip(self.hands.as_ref())
            .map(|(title, hands)| (window, clean(&title, TITLE_MAX), Arc::clone(hands)));
        Some(Stood { app, browser, open })
    }

    /// Та ли страница в окне `window`, на которую хозяин смотрел, когда говорил: её открыл он сам, а
    /// не шаг мозга.
    pub(super) fn his_page(&self, window: WindowRef) -> bool {
        let title = self.desktop.window_title(window).ok().flatten();
        title.is_some_and(|title| *self.looked() == Some((window, title)))
    }

    /// Рабочий стол и панель задач тоже окна `explorer`, но Проводника за ними нет.
    pub(crate) fn on_shell(&self, window: WindowRef) -> bool {
        let class = self.desktop.window_class(window).ok().flatten();
        class.is_some_and(|class| is_shell_surface(&class))
    }

    fn looked(&self) -> MutexGuard<'_, Option<(WindowRef, Box<str>)>> {
        self.looked.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Stood {
    /// Что об этом окне узнает мозг; зовётся, когда окно впереди уже прочитано. Не хватит места,
    /// останутся имена, названные в `wish`.
    #[must_use]
    pub fn told(self, wish: &str) -> StoodTold {
        let app = self.app.as_str();
        let (what, look) = if self.browser {
            ("была страница в", "read")
        } else {
            ("было окно", "look")
        };
        let hint = format!(
            "\nчего для просьбы не хватает, ищи там раньше, чем в файлах, памяти и у него: \
             `focus {app}`, потом `{look}`, и вернись"
        );
        let told = |more: &str| format!("\nпока он говорил, впереди {what} {app}{more}{hint}");
        let redacted = told("");
        let Some((window, title, hands)) = self.open else {
            return StoodTold {
                full: redacted.clone(),
                redacted,
            };
        };
        let seen = read_soon(&hands, window, NAMES_WAIT, false).unwrap_or_default();
        // Кнопку отсюда не нажать, а файл и строку списка можно назвать и так.
        let mut found = candidates(&seen.all, wish, true, None, false);
        found.retain(|c| matches!(c.role, UiRole::ListItem | UiRole::TreeItem));
        let chosen = choose(&found, NAMES_CHARS, NAMES_MOST, NAME_MAX);
        let names: Vec<String> = chosen
            .iter()
            .map(|&i| as_shown(&found[i].name, NAME_MAX))
            .collect();
        let list = if names.is_empty() {
            String::new()
        } else {
            format!(", в нём: {}", names.join("; "))
        };
        StoodTold {
            full: told(&format!(" «{title}»{list}")),
            redacted,
        }
    }
}
