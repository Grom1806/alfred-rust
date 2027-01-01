//! Сквозной интерфейс `Browser` и его живая реализация поверх `alfred_web::LiveBrowser`.

use alfred_domain::{Reversibility, WebBrowser, WebEngine, WebScroll, WebTabOp};
use alfred_exec::{HandsError, Opened};

use super::LABELS_BUDGET;
use alfred_web::{
    BrowserKind, ForeignText, LiveBrowser, OpenHow, ScrollDir, SearchEngine, WebError,
};

/// Что нужно от браузера; настоящий контроллер и подделка в тестах.
pub(crate) trait Browser: Send {
    fn open(&mut self, url: &str) -> Result<Opened, WebError>;
    fn read_page(&mut self, max_chars: usize) -> Result<ForeignText, WebError>;
    fn back(&mut self) -> Result<(), WebError>;
    fn scroll(&mut self, dir: ScrollDir) -> Result<bool, WebError>;
    fn click_text(&mut self, text: &str, limit: Reversibility) -> Result<(), WebError>;
    fn pressable(&mut self, text: &str) -> Result<alfred_web::Pressable, WebError>;
    fn tab(&mut self, op: &WebTabOp) -> Result<(), WebError>;
    fn find_on_page(&mut self, text: &str) -> Result<usize, WebError>;
    fn fill_field(&mut self, label: &str, value: &str) -> Result<(), WebError>;
    fn download_link(&mut self, text: &str) -> Result<(), WebError>;
    fn screenshot(&mut self) -> Result<ForeignText, WebError>;
    /// Жива ли связь. Подделке в тестах всегда жива.
    fn alive(&mut self) -> Result<(), WebError> {
        Ok(())
    }
    /// Закрыть браузер вместе с его окнами.
    fn quit(&mut self) {}
    /// Началась новая просьба: рабочая вкладка выбирается заново. Подделке в тестах всё равно.
    fn new_deed(&mut self) {}
    /// Заголовок, адрес и подписи элементов активной вкладки. Саму страницу не читает: список
    /// вкладок и карта сайта в памяти.
    fn active_tab(&mut self) -> Option<(String, String, String)> {
        None
    }
    /// Руки сайтов-админок: сам браузер, вкладка Альфреда и её адрес. Подделка в тестах без них.
    fn webapp(&mut self) -> Option<AppView<'_>> {
        None
    }
}

/// Браузер, вкладка Альфреда и её адрес для умений на сайтах-админках.
pub(crate) struct AppView<'a> {
    pub(crate) browser: &'a mut dyn alfred_web::Browser,
    pub(crate) tab: alfred_web::TabId,
    pub(crate) url: String,
}

pub(super) fn opened(r: &alfred_web::OpenReport) -> Opened {
    Opened {
        already: r.how == OpenHow::Activated,
        loaded: r.loaded,
    }
}

impl Browser for LiveBrowser {
    fn open(&mut self, url: &str) -> Result<Opened, WebError> {
        alfred_web::Browser::open(&mut **self, url).map(|r| opened(&r))
    }
    fn read_page(&mut self, max_chars: usize) -> Result<ForeignText, WebError> {
        alfred_web::Browser::read_page(&mut **self, max_chars).map(|p| p.text)
    }
    fn back(&mut self) -> Result<(), WebError> {
        alfred_web::Browser::back(&mut **self).map(drop)
    }
    fn scroll(&mut self, dir: ScrollDir) -> Result<bool, WebError> {
        alfred_web::Browser::scroll(&mut **self, dir)
    }
    fn click_text(&mut self, text: &str, limit: Reversibility) -> Result<(), WebError> {
        alfred_web::Browser::click_text(&mut **self, text, limit)
    }
    fn pressable(&mut self, text: &str) -> Result<alfred_web::Pressable, WebError> {
        alfred_web::Browser::pressable(&mut **self, text)
    }
    fn tab(&mut self, op: &WebTabOp) -> Result<(), WebError> {
        match op {
            WebTabOp::Switch(q) => {
                alfred_web::Browser::switch_tab(&mut **self, q.as_str()).map(drop)
            }
            WebTabOp::Close => alfred_web::Browser::close_active_tab(&mut **self),
            // Вкладку сайта закрывают руки окна (`alfred-exec`), сюда просьба не доходит.
            WebTabOp::CloseSite(_)
            | WebTabOp::CloseAll(_)
            | WebTabOp::CloseMany(_)
            | WebTabOp::Reopen
            | WebTabOp::Swap
            | WebTabOp::List
            | WebTabOp::OpenIn { .. } => Err(WebError::TabNotFound),
            WebTabOp::New => alfred_web::Browser::new_tab(&mut **self).map(drop),
        }
    }
    fn find_on_page(&mut self, text: &str) -> Result<usize, WebError> {
        alfred_web::Browser::find_in_page(&mut **self, text).map(|f| f.total)
    }
    fn fill_field(&mut self, label: &str, value: &str) -> Result<(), WebError> {
        alfred_web::Browser::fill_field(&mut **self, label, value)
    }
    fn download_link(&mut self, text: &str) -> Result<(), WebError> {
        alfred_web::Browser::download_link(&mut **self, text)
    }
    fn screenshot(&mut self) -> Result<ForeignText, WebError> {
        alfred_web::Browser::screenshot(&mut **self).map(|s| ForeignText::new(s.base64()))
    }
    fn alive(&mut self) -> Result<(), WebError> {
        match alfred_web::Browser::current_tab(&mut **self) {
            Err(e @ WebError::Io(_)) => Err(e),
            _ => Ok(()),
        }
    }
    fn quit(&mut self) {
        let _ = alfred_web::Browser::close_browser(&mut **self);
    }
    fn new_deed(&mut self) {
        alfred_web::Browser::new_deed(&mut **self);
    }
    fn active_tab(&mut self) -> Option<(String, String, String)> {
        let tab = current_tab(self)?;
        let (title, url) = (tab.title.expose().to_owned(), tab.url.expose().to_owned());
        let labels = alfred_web::Browser::site_labels(&mut **self, &url, LABELS_BUDGET);
        Some((title, url, labels))
    }
    fn webapp(&mut self) -> Option<AppView<'_>> {
        let tab = current_tab(self)?;
        Some(AppView {
            browser: &mut **self,
            tab: tab.id,
            url: tab.url.expose().to_owned(),
        })
    }
}

/// Вкладка, с которой Альфред работает сейчас.
fn current_tab(b: &mut LiveBrowser) -> Option<alfred_web::Tab> {
    alfred_web::Browser::current_tab(&mut **b).ok()
}

/// Ошибка браузера для хозяина: коротко и без адресов и текстов страниц.
pub(crate) fn map_err(e: &WebError) -> HandsError {
    match e {
        WebError::Unavailable(_) => HandsError::Unavailable,
        WebError::UnsafeUrl(_) => HandsError::Refused("адрес отклонён защитой"),
        WebError::TooLong => HandsError::Failed("текст слишком длинный, браузеру не передал"),
        WebError::BadInput(_) => HandsError::Failed("не понял, что открыть"),
        WebError::NoTab | WebError::TabNotFound | WebError::ElementNotFound => HandsError::NotFound,
        WebError::Ambiguous(n) => HandsError::Ambiguous(*n),
        WebError::Refused(why) => HandsError::Refused(why),
        WebError::Disabled => HandsError::Failed("эта кнопка на странице сейчас не нажимается"),
        WebError::LastTab => HandsError::Failed("последнюю вкладку не закрываю"),
        WebError::NoHistory => HandsError::Failed("назад идти некуда"),
        WebError::TabStays => HandsError::Failed("страница не дала закрыть вкладку"),
        WebError::NavigationFailed => HandsError::Failed("страница не открылась"),
        WebError::Timeout(_) => HandsError::Failed("браузер не ответил вовремя"),
        WebError::Io(_) | WebError::Cdp(_) | WebError::Protocol(_) => {
            HandsError::Failed("сбой связи с браузером")
        }
    }
}

pub(super) const fn engine(e: WebEngine) -> SearchEngine {
    match e {
        WebEngine::Google => SearchEngine::Google,
        WebEngine::Yandex => SearchEngine::Yandex,
        WebEngine::YouTube => SearchEngine::YouTube,
        WebEngine::Bing => SearchEngine::Bing,
        WebEngine::DuckDuckGo => SearchEngine::DuckDuckGo,
    }
}

pub(super) const fn scroll_dir(d: WebScroll) -> ScrollDir {
    match d {
        WebScroll::Up => ScrollDir::Up,
        WebScroll::Down => ScrollDir::Down,
        WebScroll::Top => ScrollDir::Top,
        WebScroll::Bottom => ScrollDir::Bottom,
    }
}

pub(super) const fn kind(b: WebBrowser) -> BrowserKind {
    match b {
        WebBrowser::Chrome => BrowserKind::Chrome,
        WebBrowser::Edge => BrowserKind::Edge,
        WebBrowser::Brave => BrowserKind::Brave,
        WebBrowser::Opera => BrowserKind::Opera,
        WebBrowser::Vivaldi => BrowserKind::Vivaldi,
        WebBrowser::Yandex => BrowserKind::Yandex,
        WebBrowser::Firefox => BrowserKind::Firefox,
    }
}
