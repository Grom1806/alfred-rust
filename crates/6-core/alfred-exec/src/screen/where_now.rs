//! Где сейчас идёт дело: программа или сайт, без чтения окна. По этому решается, чей листок нужен.

use alfred_desktop::{Desktop, UiRole};
use alfred_domain::{AppId, WindowRef};

use super::Entry;
use crate::{Clock, Executor, IntentLog};

/// Окно впереди. Адрес и заголовок чужие: в журнал и мозгу отсюда не идут.
#[derive(Clone, PartialEq, Eq)]
pub struct WhereNow {
    /// Само окно; `None`: вкладка браузера Альфреда.
    pub window: Option<WindowRef>,
    /// Программа; у вкладки Альфреда её нет.
    pub app: Option<AppId>,
    /// Заголовок окна или страницы.
    pub title: Box<str>,
    /// Это браузер: чья в нём страница, говорит только адрес.
    pub browser: bool,
    /// Полный адрес. Из окна хозяина он известен, только пока впереди та страница, которую показали
    /// мозгу.
    pub url: Option<Box<str>>,
    /// Видно поле пароля.
    pub login: bool,
}

impl<D: Desktop, C: Clock, L: IntentLog> Executor<D, C, L> {
    /// Место, где мозг работает прямо сейчас. `own`: дело идёт во вкладке Альфреда.
    pub fn where_now(&self, own: bool) -> Option<WhereNow> {
        if own {
            let at = self.page_at()?;
            return Some(WhereNow {
                window: None,
                app: None,
                title: at.title,
                browser: true,
                url: Some(at.url),
                login: at.login,
            });
        }
        let window = self.desktop.foreground().ok().flatten()?;
        let app = self.desktop.observe(window).ok()?.app;
        let title = self.desktop.window_title(window).ok().flatten();
        let browser = self.browser_in(window);
        let t = self.screen.lock();
        let shown = t.window == Some(window);
        Some(WhereNow {
            window: Some(window),
            app: Some(app),
            title: title.unwrap_or_default(),
            browser,
            url: (t.page.as_ref().filter(|_| shown && browser))
                .and_then(|p| p.url())
                .map(Into::into),
            login: shown && t.login,
        })
    }

    /// Подпись ли это самой программы (кнопка, вкладка, пункт меню) на последнем экране, а не строка
    /// списка или ссылка.
    pub fn is_caption(&self, name: &str) -> bool {
        let t = self.screen.lock();
        let mut same = t.entries.iter().filter(|e| *e.name == *name).peekable();
        same.peek().is_some() && same.all(|e| caption(e.role))
    }

    /// Что на последнем экране стоит из данных хозяина: строки списков, ссылки и «Имя Фамилия» где
    /// угодно, кроме подписей программы.
    pub fn shown_data(&self) -> Vec<Box<str>> {
        let t = self.screen.lock();
        let data = |e: &&Entry| {
            let row = matches!(
                e.role,
                UiRole::ListItem | UiRole::TreeItem | UiRole::Hyperlink
            );
            !caption(e.role) && (row || full_name(&e.name))
        };
        let data = t.entries.iter().filter(data);
        data.map(|e| e.name.clone()).collect()
    }
}

/// Подпись самой программы.
const fn caption(role: UiRole) -> bool {
    matches!(
        role,
        UiRole::Button | UiRole::MenuItem | UiRole::Tab | UiRole::CheckBox | UiRole::RadioButton
    )
}

/// Два слова подряд с большой буквы.
fn full_name(text: &str) -> bool {
    let capital = |w: &str| {
        let mut letters = w.chars();
        letters.next().is_some_and(char::is_uppercase)
            && letters.next().is_some_and(char::is_lowercase)
    };
    let words: Vec<bool> = text.split_whitespace().map(capital).collect();
    words.windows(2).any(|p| p[0] && p[1])
}
