//! Драйвер Chromium (Chrome, Edge, Brave, Opera, Vivaldi, Яндекс): CDP по одному постоянному
//! WebSocket. Работает через [`Cdp`], поэтому проверяется без браузера.
//!
//! Высокие операции (открыть, прочитать, нажать, вкладки) живут в [`crate::api::Browser`] и
//! одинаковы для всех браузеров; здесь только то, что в CDP устроено по-своему.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::api::Browser;
use crate::driver::{Driver, Screenshot, TabInfo, Timings, Work};
use crate::error::WebError;
use crate::foreign::ForeignText;
use crate::rpc::Cdp;
use crate::scripts;
use crate::sites::SiteBook;

/// Время на обычный вызов CDP.
const CALL_TIMEOUT: Duration = Duration::from_secs(5);
/// Ждать загрузку страницы не дольше.
const LOAD_TIMEOUT: Duration = Duration::from_secs(8);
/// Шаг опроса готовности страницы: запрос к вкладке стоит около миллисекунды.
const POLL_STEP: Duration = Duration::from_millis(15);
/// Ждать смену страницы после «назад».
const BACK_TIMEOUT: Duration = Duration::from_millis(1500);
/// Пределы длины читаемого текста.
pub(crate) const MAX_READ_CHARS: usize = 100_000;
pub(crate) const MAX_TYPED_CHARS: usize = 10_000;
pub(crate) const MAX_CLICK_CHARS: usize = 200;

/// Идентификатор вкладки (`targetId` Chrome), проверен на безопасные символы.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TabId(Box<str>);

impl TabId {
    /// Принять идентификатор из внешнего ввода.
    pub fn parse(raw: &str) -> Result<Self, WebError> {
        if raw.is_empty() || raw.len() > 64 || !raw.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Err(WebError::BadInput("номер вкладки"));
        }
        Ok(Self(raw.into()))
    }

    /// Текст идентификатора.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Как был открыт адрес.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenHow {
    /// Такая страница уже была открыта, показана она.
    Activated,
    /// Адрес загружен в существующую вкладку.
    Navigated,
    /// Создана вкладка (по просьбе или потому что вкладок не было).
    NewTab,
}

/// Доказательство: что реально открыто.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageEvidence {
    /// Итоговый адрес после перенаправлений.
    pub url: ForeignText,
    /// Заголовок страницы.
    pub title: ForeignText,
}

/// Итог открытия адреса.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenReport {
    /// Вкладка.
    pub tab: TabId,
    /// Как открыто.
    pub how: OpenHow,
    /// Страница дозагрузилась за отведённое время.
    pub loaded: bool,
    /// Итоговый адрес и заголовок.
    pub evidence: PageEvidence,
}

/// Прочитанная страница. Тексты чужие: не в планировщик, историю и журнал.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageText {
    /// Заголовок.
    pub title: ForeignText,
    /// Адрес.
    pub url: ForeignText,
    /// Основной текст, сжатый по пробелам и обрезанный до `max_chars`.
    pub text: ForeignText,
}

/// Вкладка в списке.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tab {
    /// Идентификатор.
    pub id: TabId,
    /// Заголовок (чужой).
    pub title: ForeignText,
    /// Адрес (чужой).
    pub url: ForeignText,
}

/// Направление прокрутки.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollDir {
    /// Вверх на экран.
    Up,
    /// Вниз на экран.
    Down,
    /// В начало.
    Top,
    /// В конец.
    Bottom,
}

/// Управление Chromium по CDP.
pub struct ChromeController<C: Cdp> {
    cdp: C,
    sessions: HashMap<Box<str>, Box<str>>,
    mru: Option<Box<str>>,
    work: Work,
    /// Вкладка, где последняя навигация не дозагрузилась: `read_page` подождёт её ещё.
    pending: Option<Pending>,
    timings: Timings,
    sites: SiteBook,
}

/// Недозагруженная навигация.
struct Pending {
    target: Box<str>,
    key: String,
    before: String,
}

impl<C: Cdp> ChromeController<C> {
    /// Обернуть соединение CDP.
    pub fn new(cdp: C) -> Self {
        Self {
            cdp,
            sessions: HashMap::new(),
            mru: None,
            work: Work::default(),
            pending: None,
            timings: Timings::default(),
            sites: SiteBook::new(),
        }
    }

    /// Хранить карты сайтов в этом контроллере (например, загруженные из файла).
    #[must_use]
    pub fn with_sites(mut self, sites: SiteBook) -> Self {
        self.sites = sites;
        self
    }

    fn call(
        &mut self,
        session: Option<&str>,
        method: &str,
        params: Value,
    ) -> Result<Value, WebError> {
        self.cdp.call(session, method, params, CALL_TIMEOUT)
    }

    /// Сессия вкладки: подключаемся один раз, включаем события страницы.
    fn session(&mut self, target: &str) -> Result<Box<str>, WebError> {
        if let Some(s) = self.sessions.get(target) {
            return Ok(s.clone());
        }
        let r = self.call(
            None,
            "Target.attachToTarget",
            json!({"targetId": target, "flatten": true}),
        )?;
        let session: Box<str> = r["sessionId"]
            .as_str()
            .ok_or(WebError::Protocol("attachToTarget"))?
            .into();
        self.call(Some(&session), "Page.enable", json!({}))?;
        self.sessions.insert(target.into(), session.clone());
        Ok(session)
    }

    /// Выполнить скрипт на вкладке; результат обязан быть строкой.
    /// `pressed`: страница считает это нажатием живого человека.
    fn script(
        &mut self,
        target: &str,
        expression: &str,
        pressed: bool,
    ) -> Result<String, WebError> {
        let session = self.session(target)?;
        let r = self.cdp.call(
            Some(&session),
            "Runtime.evaluate",
            json!({"expression": expression, "returnByValue": true, "userGesture": pressed}),
            CALL_TIMEOUT,
        );
        let r = match r {
            Err(e @ WebError::Cdp(_)) => {
                self.sessions.remove(target); // сессия могла умереть вместе со вкладкой
                return Err(e);
            }
            other => other?,
        };
        if r.get("exceptionDetails").is_some() {
            return Err(WebError::Protocol("скрипт страницы"));
        }
        r["result"]["value"]
            .as_str()
            .map(str::to_owned)
            .ok_or(WebError::Protocol("результат скрипта"))
    }

    fn run_script(&mut self, target: &str, expression: &str) -> Result<String, WebError> {
        self.script(target, expression, false)
    }

    /// Ждать, пока во вкладке загрузится именно запрошенная страница, а не стартовая или прежняя.
    /// Событие `Page.loadEventFired` для этого не годится: оно приходит и от пустой/стартовой
    /// страницы, и тогда чтение видит чужой документ. Поэтому опрашиваем документ: он готов
    /// (`complete`), не служебный и либо та же страница, либо уже не прежний адрес.
    /// `loaded == false` — предел вышел, вернём то, что есть.
    fn wait_navigated(
        &mut self,
        target: &str,
        key: &str,
        before: &str,
        limit: Duration,
    ) -> Result<(bool, PageEvidence), WebError> {
        let deadline = Instant::now() + limit;
        loop {
            let (url, title, ready) = self.probe(target)?;
            let is_target = crate::url::parse_http(&url).is_ok_and(|u| u.page_key() == key);
            if ready == "complete" && !is_service_page(&url) && (is_target || url != before) {
                return Ok((true, evidence(url, title)));
            }
            if Instant::now() >= deadline {
                return Ok((false, evidence(url, title)));
            }
            std::thread::sleep(POLL_STEP);
        }
    }

    /// Адрес, заголовок и `readyState` документа вкладки.
    fn probe(&mut self, target: &str) -> Result<(String, String, String), WebError> {
        let raw = self.run_script(target, scripts::READY)?;
        let [url, title, ready]: [String; 3] =
            serde_json::from_str(&raw).map_err(|_| WebError::Protocol("состояние страницы"))?;
        Ok((url, title, ready))
    }
}

impl<C: Cdp> Browser for ChromeController<C> {}

impl<C: Cdp> Driver for ChromeController<C> {
    fn timings(&mut self) -> &mut Timings {
        &mut self.timings
    }

    fn sites(&mut self) -> &mut SiteBook {
        &mut self.sites
    }

    fn work(&mut self) -> &mut Work {
        &mut self.work
    }
    fn mru(&self) -> Option<&str> {
        self.mru.as_deref()
    }

    fn set_mru(&mut self, id: Option<&str>) {
        self.mru = id.map(Into::into);
    }

    fn list_tabs(&mut self) -> Result<Vec<TabInfo>, WebError> {
        let r = self.call(None, "Target.getTargets", json!({}))?;
        let list = r["targetInfos"]
            .as_array()
            .ok_or(WebError::Protocol("getTargets"))?;
        let s = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        Ok(list
            .iter()
            .filter(|t| t["type"].as_str() == Some("page"))
            .filter_map(|t| {
                let id = s(&t["targetId"]);
                (!id.is_empty()).then(|| TabInfo {
                    id,
                    title: s(&t["title"]),
                    url: s(&t["url"]),
                    opener: t["openerId"].as_str().map(str::to_owned),
                })
            })
            .collect())
    }

    fn activate(&mut self, id: &str) -> Result<(), WebError> {
        self.call(None, "Target.activateTarget", json!({"targetId": id}))
            .map(drop)
    }

    fn create_tab(&mut self) -> Result<String, WebError> {
        let r = self.call(
            None,
            "Target.createTarget",
            json!({"url": "about:blank", "newWindow": false}),
        )?;
        r["targetId"]
            .as_str()
            .map(str::to_owned)
            .ok_or(WebError::Protocol("createTarget"))
    }

    fn close_tab_raw(&mut self, id: &str) -> Result<(), WebError> {
        self.call(None, "Target.closeTarget", json!({"targetId": id}))?;
        self.sessions.remove(id);
        if self.pending.as_ref().is_some_and(|p| &*p.target == id) {
            self.pending = None;
        }
        Ok(())
    }

    fn navigate(
        &mut self,
        id: &str,
        url: &str,
        key: &str,
        before: &str,
    ) -> Result<(bool, PageEvidence), WebError> {
        let session = self.session(id)?;
        self.cdp.clear_events();
        let nav = self.call(Some(&session), "Page.navigate", json!({"url": url}))?;
        if nav.get("errorText").is_some() {
            return Err(WebError::NavigationFailed);
        }
        if nav["isDownload"].as_bool() == Some(true) {
            return Err(WebError::Refused("скачивание"));
        }
        let (loaded, evidence) = self.wait_navigated(id, key, before, LOAD_TIMEOUT)?;
        self.pending = (!loaded).then(|| Pending {
            target: id.into(),
            key: key.to_owned(),
            before: before.to_owned(),
        });
        Ok((loaded, evidence))
    }

    fn eval(&mut self, id: &str, expression: &str) -> Result<String, WebError> {
        self.run_script(id, expression)
    }

    fn eval_pressed(&mut self, id: &str, expression: &str) -> Result<String, WebError> {
        self.script(id, expression, true)
    }

    fn navigating(&self) -> bool {
        self.pending.is_some()
    }

    /// Перед чтением: если прошлая навигация не успела, дождаться её; иначе убедиться, что
    /// документ готов (`complete`). Предел общий, ошибки опроса не мешают чтению.
    fn settle(&mut self, target: &str) {
        let pending = self.pending.take().filter(|p| &*p.target == target);
        let deadline = Instant::now() + LOAD_TIMEOUT;
        loop {
            let Ok((url, _, ready)) = self.probe(target) else {
                return;
            };
            let ready = ready == "complete" && !is_service_page(&url);
            let fresh = pending.as_ref().is_none_or(|p| {
                crate::url::parse_http(&url).is_ok_and(|u| u.page_key() == p.key) || url != p.before
            });
            // Служебная страница без ожидаемой навигации — это то, что хозяин и видит: не ждём.
            let nothing_to_wait = pending.is_none() && is_service_page(&url);
            if (ready && fresh) || nothing_to_wait || Instant::now() >= deadline {
                return;
            }
            std::thread::sleep(POLL_STEP);
        }
    }

    /// Назад по истории. Событие загрузки для этого не годится: страница из кэша «вперёд-назад»
    /// восстанавливается без него, и ожидание событий съедало секунды. Поэтому опрашиваем документ:
    /// адрес сменился и документ готов.
    fn history_back(&mut self, id: &str) -> Result<(), WebError> {
        let session = self.session(id)?;
        let hist = self.call(Some(&session), "Page.getNavigationHistory", json!({}))?;
        if hist["currentIndex"].as_i64() == Some(0) {
            return Err(WebError::NoHistory);
        }
        let (before, _, _) = self.probe(id)?;
        self.run_script(id, "(history.back(), 'ok')")?;
        let deadline = Instant::now() + BACK_TIMEOUT;
        loop {
            let (url, _, ready) = self.probe(id)?;
            if url != before && ready == "complete" {
                return Ok(());
            }
            if Instant::now() >= deadline {
                // Адрес тот же у соседних записей истории или страница ещё грузится: верим
                // только месту в истории.
                let now = self.call(Some(&session), "Page.getNavigationHistory", json!({}))?;
                let moved = now["currentIndex"].as_i64() < hist["currentIndex"].as_i64();
                return if moved {
                    Ok(())
                } else {
                    Err(WebError::Timeout("назад"))
                };
            }
            std::thread::sleep(POLL_STEP);
        }
    }

    fn capture(&mut self, id: &str) -> Result<Screenshot, WebError> {
        let session = self.session(id)?;
        let r = self.call(
            Some(&session),
            "Page.captureScreenshot",
            json!({"format": "png"}),
        )?;
        r["data"]
            .as_str()
            .map(Screenshot::new)
            .ok_or(WebError::Protocol("captureScreenshot"))
    }

    /// Закрыть сам браузер Альфреда со всеми его вкладками. Профиль у него свой, поэтому обычный
    /// браузер хозяина не задевается. Он мог закрыться, не успев ответить: обрыв связи и
    /// таймаут на этом вызове не ошибка.
    fn shutdown(&mut self) -> Result<(), WebError> {
        match self.call(None, "Browser.close", json!({})) {
            Ok(_) | Err(WebError::Io(_) | WebError::Timeout(_)) => {}
            Err(e) => return Err(e),
        }
        self.sessions.clear();
        self.mru = None;
        self.work = Work::default();
        self.pending = None;
        Ok(())
    }
}

/// Служебная страница браузера (пустая, новая вкладка): это не то, что просил хозяин.
pub(crate) fn is_service_page(url: &str) -> bool {
    url.is_empty()
        || url.starts_with("about:")
        || url.starts_with("chrome")
        || url.starts_with("edge:")
        || url.starts_with("opera:")
        || url.starts_with("vivaldi:")
        || url.starts_with("brave:")
        || url.starts_with("browser:")
        || url.starts_with("moz-extension:")
}

pub(crate) fn evidence(url: String, title: String) -> PageEvidence {
    PageEvidence {
        url: ForeignText::new(url),
        title: ForeignText::new(title),
    }
}

#[cfg(test)]
mod tests;
