//! Подделка Chrome.

use std::fmt;
use std::sync::Mutex;

use alfred_domain::{Reversibility, WebBrowser, WebEngine, WebScroll, WebTabOp};
use alfred_web::ForeignText;

use super::lock;
use crate::services::{HandsError, Opened, WebHands};

/// Подделка Chrome.
#[derive(Debug, Default)]
pub struct FakeWeb {
    state: Mutex<WebState>,
    shows: Option<Shows>,
}

/// Кому показать открытую страницу: её адрес и название.
struct Shows(Box<ShowPage>);

type ShowPage = dyn Fn(&str, &str) + Send + Sync;

impl fmt::Debug for Shows {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Shows")
    }
}

/// Название страницы, о которой известен только адрес: её сайт.
fn site(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    rest.split('/')
        .next()
        .unwrap_or(rest)
        .trim_start_matches("www.")
}

#[derive(Debug, Default)]
struct WebState {
    calls: Vec<String>,
    page: Option<ForeignText>,
    /// Ответ поиска, когда открытой страницы в своём браузере нет.
    found: Option<ForeignText>,
    fact: Option<crate::Fact>,
    fail: Option<HandsError>,
    already: bool,
    slow: bool,
    tab: Option<crate::ActiveTab>,
    visited: Option<String>,
    pressable: alfred_web::Pressable,
    views: Vec<crate::PageView>,
    shown: Option<crate::PageView>,
    /// Любой названный адрес открывается, на нём этот текст.
    anywhere: Option<Box<str>>,
    /// Ответ на вопрос уже готов.
    early: bool,
}

impl FakeWeb {
    /// Chrome без страницы: чтение вернёт «не найдено».
    pub fn new() -> Self {
        Self::default()
    }

    /// Каждая открытая страница отдаётся ещё и сюда, адресом и названием: у стола, где браузер это
    /// окно с вкладками, она должна там появиться. Пустая вкладка приходит без адреса.
    #[must_use]
    pub fn on_show(mut self, shows: impl Fn(&str, &str) + Send + Sync + 'static) -> Self {
        self.shows = Some(Shows(Box::new(shows)));
        self
    }

    fn put(&self, url: &str, title: &str) {
        if let Some(Shows(shows)) = &self.shows {
            shows(url, title);
        }
    }

    /// Открытая страница с таким текстом (чужим).
    #[must_use]
    pub fn with_page(self, text: &str) -> Self {
        lock(&self.state).page = Some(ForeignText::new(text));
        self
    }

    /// Поиск отвечает этим текстом, а своя страница при этом не открыта: чтение вернёт «не найдено»,
    /// пока её не откроют шагом сайта. Так и на ПК, пока Альфред сам никуда не ходил.
    #[must_use]
    pub fn with_found(self, text: &str) -> Self {
        lock(&self.state).found = Some(ForeignText::new(text));
        self
    }

    /// Служба, у которой на вопросы со словом `weather` готов ответ `said`; прямо о нём спрашивают
    /// словами `about`.
    #[must_use]
    pub fn with_weather(self, said: &str, about: &str) -> Self {
        lock(&self.state).fact = Some(crate::Fact {
            said: said.into(),
            about: about.into(),
        });
        self
    }

    /// Ответ на вопрос нашёлся, пока мозг думал.
    pub fn found_ahead(&self) {
        lock(&self.state).early = true;
    }

    /// Все вызовы отвечают этой ошибкой.
    #[must_use]
    pub fn failing(self, e: HandsError) -> Self {
        lock(&self.state).fail = Some(e);
        self
    }

    /// Открытие отвечает «такая страница уже открыта».
    #[must_use]
    pub fn already_open(self) -> Self {
        lock(&self.state).already = true;
        self
    }

    /// Задать активную вкладку: её отдаёт `active_tab`.
    #[must_use]
    pub fn with_tab(self, title: &str, url: &str) -> Self {
        lock(&self.state).tab = Some(crate::ActiveTab {
            title: title.into(),
            url: url.into(),
            labels: Box::default(),
            site: Box::default(),
        });
        self
    }

    /// Подписи элементов активной вкладки из карты сайта.
    #[must_use]
    pub fn with_labels(self, labels: &str) -> Self {
        if let Some(t) = lock(&self.state).tab.as_mut() {
            t.labels = labels.into();
        }
        self
    }

    /// Справка об изученном сайте активной вкладки.
    #[must_use]
    pub fn with_site(self, site: &str) -> Self {
        if let Some(t) = lock(&self.state).tab.as_mut() {
            t.site = site.into();
        }
        self
    }

    /// Адрес, который отдаёт `visited`.
    #[must_use]
    pub fn with_visited(self, url: &str) -> Self {
        lock(&self.state).visited = Some(url.into());
        self
    }

    /// Подписи, которые отдаёт `pressable`.
    #[must_use]
    pub fn with_pressable(self, found: bool, names: &[&str]) -> Self {
        lock(&self.state).pressable = alfred_web::Pressable {
            found,
            total: names.len(),
            names: names.iter().map(|n| ForeignText::new(*n)).collect(),
        };
        self
    }

    /// Любой адрес открывается, и на нём этот текст (чужой).
    #[must_use]
    pub fn with_any_address(self, text: &str) -> Self {
        lock(&self.state).anywhere = Some(text.into());
        self
    }

    /// Страницы сайта по порядку: каждый взгляд отдаёт следующую, последняя остаётся.
    #[must_use]
    pub fn with_views(self, views: Vec<crate::PageView>) -> Self {
        lock(&self.state).views = views;
        self
    }

    /// Открытие отвечает «страница ещё грузится».
    #[must_use]
    pub fn slow_page(self) -> Self {
        lock(&self.state).slow = true;
        self
    }

    /// Вызовы по порядку: `open <адрес>`, `search <движок> <запрос>`, `read`, `back`, `scroll …`, `click <текст>`, `browser <имя>`, `tab switch|close|new`, `find <текст>`.
    pub fn calls(&self) -> Vec<String> {
        lock(&self.state).calls.clone()
    }

    fn note(&self, call: String) -> Result<(), HandsError> {
        let mut s = lock(&self.state);
        s.calls.push(call);
        s.fail.map_or(Ok(()), Err)
    }

    fn opened(&self) -> Opened {
        let s = lock(&self.state);
        Opened {
            already: s.already,
            loaded: !s.slow,
        }
    }
}

impl WebHands for FakeWeb {
    fn active_tab(&self) -> Option<crate::ActiveTab> {
        lock(&self.state).tab.clone()
    }

    fn show(&self, url: &str) -> Result<Opened, HandsError> {
        self.note(format!("open {url}"))?;
        self.put(url, site(url));
        Ok(self.opened())
    }

    fn search(&self, engine: WebEngine, query: &str) -> Result<Opened, HandsError> {
        self.note(format!("search {} {query}", engine.plan_word()))?;
        // Адрес настоящий: по нему исполнитель узнаёт, что выдача уже впереди, и не ждёт её зря.
        let url = alfred_web::search_url(crate::found::engine_of(engine), query)
            .map_err(|_| HandsError::Failed("запрос не годится"))?;
        self.put(&url, &format!("{query} - поиск"));
        Ok(self.opened())
    }

    fn read_page(&self, _max_chars: usize) -> Result<ForeignText, HandsError> {
        self.note("read".to_owned())?;
        let s = lock(&self.state);
        let walked = s.shown.as_ref().or(s.views.first()).map(|v| &v.text);
        let page = s.page.as_ref().or(walked);
        page.cloned().ok_or(HandsError::NotFound)
    }

    fn visited(&self, words: &str) -> Option<String> {
        self.note(format!("visited {words}")).ok()?;
        lock(&self.state).visited.clone()
    }

    fn show_blank(&self) -> Result<(), HandsError> {
        self.note("blank".to_owned())?;
        self.put("", "Новая вкладка");
        Ok(())
    }

    fn work_on(&self, url: &str, here: bool) -> Result<(), HandsError> {
        self.note(format!("work {url}{}", if here { "" } else { " or stay" }))
    }

    fn back(&self) -> Result<(), HandsError> {
        self.note("back".to_owned())
    }

    fn scroll(&self, dir: WebScroll) -> Result<bool, HandsError> {
        self.note(format!("scroll {dir:?}")).map(|()| true)
    }

    fn click_text(&self, text: &str, _limit: Reversibility) -> Result<(), HandsError> {
        self.note(format!("click {text}"))
    }

    fn pressable(&self, _text: &str) -> Result<alfred_web::Pressable, HandsError> {
        Ok(lock(&self.state).pressable.clone())
    }

    fn use_browser(&self, browser: WebBrowser) -> Result<(), HandsError> {
        self.note(format!("browser {}", browser.plan_word()))
    }

    fn show_window(&self, url: &str, private: bool) -> Result<(), HandsError> {
        self.note(format!("window private={private} {url}"))?;
        self.put(url, site(url));
        Ok(())
    }

    fn tab(&self, op: &WebTabOp) -> Result<(), HandsError> {
        match op {
            WebTabOp::Switch(q) => self.note(format!("tab switch {}", q.as_str())),
            WebTabOp::Close => self.note("tab close".to_owned()),
            WebTabOp::CloseSite(q) => self.note(format!("tab close {}", q.as_str())),
            WebTabOp::CloseAll(_)
            | WebTabOp::CloseMany(_)
            | WebTabOp::Reopen
            | WebTabOp::Swap
            | WebTabOp::List
            | WebTabOp::OpenIn { .. } => Err(HandsError::NotFound),
            WebTabOp::New => self.note("tab new".to_owned()),
        }
    }

    fn find_on_page(&self, text: &str) -> Result<usize, HandsError> {
        self.note(format!("find {text}"))?;
        Ok(1)
    }

    fn app_learn(
        &self,
        practice: bool,
        _stop: &dyn Fn() -> bool,
    ) -> Result<ForeignText, HandsError> {
        self.note(format!("learn {practice}"))?;
        Ok(ForeignText::new("изучил сайт"))
    }

    fn app_table(&self, op: &alfred_domain::TableOp) -> Result<ForeignText, HandsError> {
        self.note(format!("table {op:?}"))?;
        Ok(ForeignText::new("готово"))
    }

    fn walk(&self, op: &alfred_domain::WalkOp) -> Result<(), HandsError> {
        use alfred_domain::WalkOp::{Follow, Open, Search};
        {
            let mut s = lock(&self.state);
            if let (Open(t), Some(text)) = (op, s.anywhere.clone()) {
                let url = t.as_str().trim_start_matches("https://");
                s.views = vec![crate::PageView {
                    url: format!("https://{url}").into(),
                    title: url.into(),
                    text: ForeignText::new(text),
                    cut: false,
                    links: Vec::new(),
                    search: true,
                    login: false,
                }];
            }
        }
        self.note(match op {
            Open(t) => format!("browse {}", t.as_str()),
            Follow(t) => format!("follow {}", t.as_str()),
            Search(t) => format!("site_search {}", t.as_str()),
        })
    }

    fn fact(&self, question: &str, _cancelled: &dyn Fn() -> bool) -> Option<crate::Fact> {
        let known = question.starts_with("weather ");
        let fact = lock(&self.state).fact.clone().filter(|_| known)?;
        self.note(format!("lookup {question}")).ok()?;
        Some(fact)
    }

    fn answer(
        &self,
        question: &str,
        _cancelled: &dyn Fn() -> bool,
    ) -> Result<ForeignText, HandsError> {
        self.note(format!("lookup {question}"))?;
        let s = lock(&self.state);
        let found = s.found.as_ref().or(s.page.as_ref());
        found.cloned().ok_or(HandsError::NotFound)
    }

    fn look_ahead(&self, phrase: &str) {
        let _ = self.note(format!("ahead {phrase}"));
    }

    fn answer_ready(&self, _question: &str) -> bool {
        lock(&self.state).early
    }

    fn page_view(&self, _about: &str) -> Result<crate::PageView, HandsError> {
        let mut s = lock(&self.state);
        let now = if s.views.len() > 1 {
            s.views.remove(0)
        } else {
            s.views.first().cloned().ok_or(HandsError::NotFound)?
        };
        s.shown = Some(now.clone());
        Ok(now)
    }

    fn page_at(&self) -> Result<crate::PageAt, HandsError> {
        let s = lock(&self.state);
        let v = s.shown.as_ref().or(s.views.first());
        let at = v.map(|v| crate::PageAt {
            url: v.url.clone(),
            title: v.title.clone(),
            login: v.login,
        });
        // У текста без своего адреса обычный сайт.
        let plain = || crate::PageAt {
            url: "https://example.org/page".into(),
            title: "Страница".into(),
            login: false,
        };
        at.or_else(|| s.page.as_ref().map(|_| plain()))
            .ok_or(HandsError::NotFound)
    }

    fn app_form(
        &self,
        page: &str,
        fields: &[(&str, &str)],
        save: bool,
        _stop: &dyn Fn() -> bool,
    ) -> Result<ForeignText, HandsError> {
        self.note(format!("form {page} {} save={save}", fields.len()))?;
        Ok(ForeignText::new("заполнил форму"))
    }
}
