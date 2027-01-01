//! Firefox: `WebDriver` `BiDi` по одному постоянному WebSocket (`ws://127.0.0.1:<порт>/session`).
//!
//! Команды и ответы сверены со спецификацией W3C `WebDriver` `BiDi`: `session.new`,
//! `browsingContext.{getTree,create,activate,close,navigate,traverseHistory,captureScreenshot}`,
//! `script.evaluate`, `browser.close`. Страница читается и трогается тем же скриптом, что и в CDP.

use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::{Value, json};

use crate::api::Browser;
use crate::controller::{PageEvidence, evidence};
use crate::driver::{Driver, Screenshot, TabInfo, Timings, Work};
use crate::error::WebError;
use crate::rpc::Transport;
use crate::scripts;
use crate::sites::SiteBook;

/// Время на обычный вызов.
const CALL_TIMEOUT: Duration = Duration::from_secs(5);
/// Ждать загрузку страницы не дольше.
const LOAD_TIMEOUT: Duration = Duration::from_secs(8);

/// Граница протокола `BiDi`: вызов команды и ответ. Контроллер зависит от неё, а не от сокета.
pub trait Bidi {
    /// Вызвать команду и дождаться ответа не дольше `timeout`.
    fn call(&mut self, method: &str, params: Value, timeout: Duration) -> Result<Value, WebError>;
}

#[derive(Deserialize)]
struct Incoming {
    #[serde(rename = "type")]
    kind: Option<String>,
    id: Option<u64>,
    result: Option<Value>,
    error: Option<String>,
}

/// Клиент `BiDi` поверх [`Transport`]. События нам не нужны: ждём ответы с нужным номером.
pub struct BidiClient<T: Transport> {
    transport: T,
    next_id: u64,
}

impl<T: Transport> BidiClient<T> {
    /// Создать клиент.
    pub fn new(transport: T) -> Self {
        Self {
            transport,
            next_id: 1,
        }
    }

    /// Открыть сессию (`session.new`): без неё Firefox не принимает другие команды.
    pub fn open_session(&mut self) -> Result<(), WebError> {
        self.call("session.new", json!({"capabilities": {}}), CALL_TIMEOUT)
            .map(drop)
    }
}

/// Код ошибки `BiDi` (строка) в нашу ошибку. Тексты сообщений не берём: в них бывают адреса.
fn map_error(code: &str) -> WebError {
    match code {
        "no such frame" | "no such window" | "no such handle" => WebError::TabNotFound,
        "invalid argument" => WebError::BadInput("команда BiDi"),
        _ => WebError::Protocol("ошибка BiDi"),
    }
}

impl<T: Transport> Bidi for BidiClient<T> {
    fn call(&mut self, method: &str, params: Value, timeout: Duration) -> Result<Value, WebError> {
        let id = self.next_id;
        self.next_id += 1;
        let msg = json!({"id": id, "method": method, "params": params});
        self.transport.send(&msg.to_string())?;
        let deadline = Instant::now() + timeout;
        loop {
            let now = Instant::now();
            if now >= deadline {
                return Err(WebError::Timeout("ответ BiDi"));
            }
            let Some(text) = self.transport.recv(deadline - now)? else {
                continue;
            };
            let Ok(msg) = serde_json::from_str::<Incoming>(&text) else {
                continue;
            };
            if msg.id != Some(id) {
                continue; // событие или запоздалый ответ на прежний вызов
            }
            return match (msg.kind.as_deref(), msg.error) {
                (Some("error"), code) => Err(map_error(code.as_deref().unwrap_or(""))),
                _ => Ok(msg.result.unwrap_or(Value::Null)),
            };
        }
    }
}

/// Управление Firefox по `BiDi`.
pub struct FirefoxController<B: Bidi> {
    bidi: B,
    mru: Option<Box<str>>,
    work: Work,
    timings: Timings,
    sites: SiteBook,
}

impl<B: Bidi> FirefoxController<B> {
    /// Обернуть соединение `BiDi` (сессия уже открыта).
    pub fn new(bidi: B) -> Self {
        Self {
            bidi,
            mru: None,
            work: Work::default(),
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

    fn call(&mut self, method: &str, params: Value) -> Result<Value, WebError> {
        self.bidi.call(method, params, CALL_TIMEOUT)
    }

    /// `pressed`: страница считает это нажатием живого человека.
    fn script(&mut self, id: &str, expression: &str, pressed: bool) -> Result<String, WebError> {
        let r = self.call(
            "script.evaluate",
            json!({
                "expression": expression,
                "target": {"context": id},
                "awaitPromise": false,
                "resultOwnership": "none",
                "userActivation": pressed,
            }),
        )?;
        if r["type"].as_str() == Some("exception") {
            return Err(WebError::Protocol("скрипт страницы"));
        }
        r["result"]["value"]
            .as_str()
            .map(str::to_owned)
            .ok_or(WebError::Protocol("результат скрипта"))
    }

    /// Адрес, заголовок и `readyState`: после навигации по таймауту.
    fn probe(&mut self, id: &str) -> Result<(String, String, String), WebError> {
        let raw = self.eval(id, scripts::READY)?;
        let [url, title, ready]: [String; 3] =
            serde_json::from_str(&raw).map_err(|_| WebError::Protocol("состояние страницы"))?;
        Ok((url, title, ready))
    }
}

impl<B: Bidi> Browser for FirefoxController<B> {}

impl<B: Bidi> Driver for FirefoxController<B> {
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
        let r = self.call("browsingContext.getTree", json!({"maxDepth": 0}))?;
        let list = r["contexts"]
            .as_array()
            .ok_or(WebError::Protocol("getTree"))?;
        let s = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        Ok(list
            .iter()
            .filter_map(|t| {
                let id = s(&t["context"]);
                (!id.is_empty()).then(|| TabInfo {
                    id,
                    title: s(&t["title"]),
                    url: s(&t["url"]),
                    opener: t["originalOpener"].as_str().map(str::to_owned),
                })
            })
            .collect())
    }

    fn activate(&mut self, id: &str) -> Result<(), WebError> {
        self.call("browsingContext.activate", json!({"context": id}))
            .map(drop)
    }

    fn create_tab(&mut self) -> Result<String, WebError> {
        // `tab`, а не `window`: окон мы не плодим.
        let r = self.call("browsingContext.create", json!({"type": "tab"}))?;
        r["context"]
            .as_str()
            .map(str::to_owned)
            .ok_or(WebError::Protocol("create"))
    }

    fn close_tab_raw(&mut self, id: &str) -> Result<(), WebError> {
        self.call("browsingContext.close", json!({"context": id}))
            .map(drop)
    }

    fn navigate(
        &mut self,
        id: &str,
        url: &str,
        _key: &str,
        _before: &str,
    ) -> Result<(bool, PageEvidence), WebError> {
        // `complete`: ответ приходит, когда загружена именно эта навигация; опрашивать нечего.
        let r = self.bidi.call(
            "browsingContext.navigate",
            json!({"context": id, "url": url, "wait": "complete"}),
            LOAD_TIMEOUT,
        );
        let loaded = match r {
            Ok(_) => true,
            Err(WebError::Timeout(_)) => false,
            Err(WebError::Io(e)) => return Err(WebError::Io(e)),
            Err(_) => return Err(WebError::NavigationFailed),
        };
        let (url, title, _) = self.probe(id)?;
        Ok((loaded, evidence(url, title)))
    }

    fn eval(&mut self, id: &str, expression: &str) -> Result<String, WebError> {
        self.script(id, expression, false)
    }

    fn eval_pressed(&mut self, id: &str, expression: &str) -> Result<String, WebError> {
        self.script(id, expression, true)
    }

    fn settle(&mut self, _id: &str) {}

    fn history_back(&mut self, id: &str) -> Result<(), WebError> {
        self.call(
            "browsingContext.traverseHistory",
            json!({"context": id, "delta": -1}),
        )
        .map(drop)
    }

    fn capture(&mut self, id: &str) -> Result<Screenshot, WebError> {
        let r = self.call("browsingContext.captureScreenshot", json!({"context": id}))?;
        r["data"]
            .as_str()
            .map(Screenshot::new)
            .ok_or(WebError::Protocol("captureScreenshot"))
    }

    fn shutdown(&mut self) -> Result<(), WebError> {
        match self.call("browser.close", json!({})) {
            Ok(_) | Err(WebError::Io(_) | WebError::Timeout(_)) => {}
            Err(e) => return Err(e),
        }
        self.mru = None;
        self.work = Work::default();
        Ok(())
    }
}

#[cfg(test)]
mod tests;
