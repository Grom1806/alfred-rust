//! Тесты протокола `WebDriver BiDi`.

use alfred_domain::Reversibility;
use std::collections::{HashMap, VecDeque};

use super::*;
use crate::controller::{OpenHow, ScrollDir, TabId};

/// Подделка `BiDi`: журнал вызовов и заготовленные ответы по имени команды.
#[derive(Default)]
struct FakeBidi {
    calls: Vec<(String, Value)>,
    replies: HashMap<String, VecDeque<Result<Value, WebError>>>,
}

impl FakeBidi {
    fn reply(mut self, method: &str, v: Value) -> Self {
        self.replies
            .entry(method.into())
            .or_default()
            .push_back(Ok(v));
        self
    }
    fn fail(mut self, method: &str, e: WebError) -> Self {
        self.replies
            .entry(method.into())
            .or_default()
            .push_back(Err(e));
        self
    }
    fn methods(&self) -> Vec<&str> {
        self.calls.iter().map(|c| c.0.as_str()).collect()
    }
}

impl Bidi for FakeBidi {
    fn call(&mut self, method: &str, params: Value, _t: Duration) -> Result<Value, WebError> {
        self.calls.push((method.into(), params));
        match self.replies.get_mut(method) {
            Some(q) if q.len() > 1 => q.pop_front().unwrap(),
            Some(q) => q.front().cloned().unwrap_or(Ok(json!({}))),
            None => Ok(json!({})),
        }
    }
}

fn tree(list: &[(&str, &str, &str)]) -> Value {
    json!({"contexts": list.iter().map(|(id, title, url)|
        json!({"context": id, "url": url, "title": title, "children": [], "parent": null})
    ).collect::<Vec<_>>()})
}

fn eval_ok(s: &str) -> Value {
    json!({"type": "success", "realm": "r", "result": {"type": "string", "value": s}})
}

fn base(list: &[(&str, &str, &str)]) -> FakeBidi {
    FakeBidi::default().reply("browsingContext.getTree", tree(list))
}

#[test]
fn same_page_is_activated_not_navigated() {
    let b = base(&[("A", "t", "https://a.com/x"), ("B", "t", "https://b.com/")]).reply(
        "script.evaluate",
        eval_ok(r#"["https://a.com/x","Заголовок"]"#),
    );
    let mut c = FirefoxController::new(b);
    let r = c.open("https://a.com/x?utm=1").unwrap();
    assert_eq!(r.how, OpenHow::Activated);
    assert_eq!(r.tab.as_str(), "A");
    assert_eq!(r.evidence.title.expose(), "Заголовок");
    let m = c.bidi.methods();
    assert!(m.contains(&"browsingContext.activate"));
    assert!(!m.contains(&"browsingContext.navigate") && !m.contains(&"browsingContext.create"));
}

#[test]
fn navigate_waits_complete_in_last_tab_without_new_window() {
    let b = base(&[("A", "t", "https://a.com/"), ("B", "t", "https://b.com/")]).reply(
        "script.evaluate",
        eval_ok(r#"["https://c.com/","C","complete"]"#),
    );
    let mut c = FirefoxController::new(b);
    let r = c.open("https://c.com/").unwrap();
    assert_eq!((r.how, r.loaded), (OpenHow::Navigated, true));
    assert_eq!(r.tab.as_str(), "B");
    let nav = c
        .bidi
        .calls
        .iter()
        .find(|x| x.0 == "browsingContext.navigate")
        .unwrap();
    assert_eq!(nav.1["wait"], "complete");
    assert_eq!(nav.1["context"], "B");
    assert!(!c.bidi.methods().contains(&"browsingContext.create"));
    assert_eq!(c.mru.as_deref(), Some("B"));
}

#[test]
fn new_tab_is_a_tab_not_a_window() {
    let b = base(&[("A", "t", "https://a.com/")])
        .reply("browsingContext.create", json!({"context": "N"}))
        .reply(
            "script.evaluate",
            eval_ok(r#"["https://c.com/","C","complete"]"#),
        );
    let mut c = FirefoxController::new(b);
    let r = c.open_new_tab("https://c.com/").unwrap();
    assert_eq!(r.how, OpenHow::NewTab);
    let create = c
        .bidi
        .calls
        .iter()
        .find(|x| x.0 == "browsingContext.create")
        .unwrap();
    assert_eq!(create.1["type"], "tab");
    let t = c.new_tab().unwrap();
    assert_eq!(t.as_str(), "N");
}

#[test]
fn navigation_failure_and_timeout() {
    let b = base(&[("A", "t", "https://a.com/")]).fail(
        "browsingContext.navigate",
        WebError::Protocol("ошибка BiDi"),
    );
    let mut c = FirefoxController::new(b);
    assert_eq!(
        c.open("https://zzz.invalid/").unwrap_err(),
        WebError::NavigationFailed
    );
    let b = base(&[("A", "t", "https://a.com/")])
        .fail("browsingContext.navigate", WebError::Timeout("x"))
        .reply(
            "script.evaluate",
            eval_ok(r#"["https://slow.com/","S","loading"]"#),
        );
    let mut c = FirefoxController::new(b);
    let r = c.open("https://slow.com/").unwrap();
    assert!(!r.loaded);
    // обрыв связи не маскируется под ошибку страницы
    let b = base(&[("A", "t", "https://a.com/")])
        .fail("browsingContext.navigate", WebError::Io("сокет"));
    let mut c = FirefoxController::new(b);
    assert!(matches!(c.open("https://x.com/"), Err(WebError::Io(_))));
}

#[test]
fn unsafe_urls_make_no_calls() {
    let mut c = FirefoxController::new(base(&[("A", "t", "https://a.com/")]));
    assert!(matches!(
        c.open("javascript:alert(1)"),
        Err(WebError::UnsafeUrl(_))
    ));
    assert!(c.bidi.calls.is_empty());
}

#[test]
fn read_page_is_one_script() {
    let page =
        json!({"title": "T", "url": "https://a.com/", "ready": "complete", "text": "Привет мир"})
            .to_string();
    let b = base(&[("A", "t", "https://a.com/")]).reply("script.evaluate", eval_ok(&page));
    let mut c = FirefoxController::new(b);
    let p = c.read_page(6).unwrap();
    assert_eq!(p.text.expose(), "Привет");
    let evals = c
        .bidi
        .methods()
        .iter()
        .filter(|m| **m == "script.evaluate")
        .count();
    assert_eq!(evals, 1);
    assert_eq!(c.last_timing().unwrap().op, "read_page");
    let call = c
        .bidi
        .calls
        .iter()
        .find(|x| x.0 == "script.evaluate")
        .unwrap();
    assert_eq!(call.1["target"]["context"], "A");
    assert_eq!(call.1["awaitPromise"], json!(false));
}

#[test]
fn tabs_fetch_missing_titles_by_script() {
    let b = base(&[("A", "", "https://a.com/"), ("B", "Есть", "https://b.com/")])
        .reply("script.evaluate", eval_ok("Добытый"));
    let mut c = FirefoxController::new(b);
    let tabs = c.tabs().unwrap();
    assert_eq!(tabs[0].title.expose(), "Добытый");
    assert_eq!(tabs[1].title.expose(), "Есть");
    assert!(!format!("{tabs:?}").contains("Добытый"));
}

#[test]
fn switch_close_and_last_tab_rules() {
    let both = [
        ("A", "Почта", "https://a.com/"),
        ("B", "Видео", "https://b.com/"),
    ];
    // Список спрашивают пять раз: переключение, ещё одно, активная вкладка, до и после закрытия.
    let b = (0..3)
        .fold(base(&both), |b, _| {
            b.reply("browsingContext.getTree", tree(&both))
        })
        .reply("browsingContext.getTree", tree(&both[..1]))
        .reply("script.evaluate", eval_ok(r#"["https://b.com/","Видео"]"#));
    let mut c = FirefoxController::new(b);
    let r = c.switch_tab("видео").unwrap();
    assert_eq!(r.tab.as_str(), "B");
    assert!(c.bidi.methods().contains(&"browsingContext.activate"));
    assert_eq!(c.switch_tab("банк").unwrap_err(), WebError::TabNotFound);
    c.close_active_tab().unwrap();
    let close = c
        .bidi
        .calls
        .iter()
        .find(|x| x.0 == "browsingContext.close")
        .unwrap();
    assert_eq!(close.1["context"], "B");
    assert_eq!(c.mru.as_deref(), Some("A"));
    let mut one = FirefoxController::new(base(&[("A", "t", "u")]));
    assert_eq!(one.close_active_tab().unwrap_err(), WebError::LastTab);
    assert_eq!(
        one.close_tab(&TabId::parse("Z").unwrap()).unwrap_err(),
        WebError::TabNotFound
    );
}

#[test]
fn dom_ops_interpret_answers() {
    for (answer, expect) in [
        ("ok", Ok(())),
        ("none", Err(WebError::ElementNotFound)),
        ("ambiguous:3", Err(WebError::Ambiguous(3))),
        ("unsafe", Err(WebError::Refused("небезопасный элемент"))),
    ] {
        let b = base(&[("A", "t", "https://a.com/")]).reply("script.evaluate", eval_ok(answer));
        let mut c = FirefoxController::new(b);
        assert_eq!(c.click_text("Войти", Reversibility::Reversible), expect);
        assert_eq!(c.fill_field("Имя", "Аня"), expect);
        assert_eq!(c.download_link("Скачать"), expect);
    }
    let b = base(&[("A", "t", "https://a.com/")]).reply("script.evaluate", eval_ok("ok:2:7"));
    let mut c = FirefoxController::new(b);
    let f = c.find_in_page("слово").unwrap();
    assert_eq!((f.index, f.total), (2, 7));
}

#[test]
fn script_exception_and_screenshot_and_close() {
    let b = base(&[("A", "t", "https://a.com/")]).reply(
        "script.evaluate",
        json!({"type": "exception", "exceptionDetails": {"text": "boom"}}),
    );
    let mut c = FirefoxController::new(b);
    assert!(matches!(
        c.scroll(ScrollDir::Down),
        Err(WebError::Protocol(_))
    ));
    let b = base(&[("A", "t", "https://a.com/")])
        .reply("browsingContext.captureScreenshot", json!({"data": "UE5H"}));
    let mut c = FirefoxController::new(b);
    assert_eq!(c.screenshot().unwrap().base64(), "UE5H");
    let b = base(&[("A", "t", "https://a.com/")]).fail("browser.close", WebError::Io("закрыт"));
    let mut c = FirefoxController::new(b);
    c.close_browser().unwrap();
}

#[test]
fn back_uses_traverse_history() {
    let b = base(&[("A", "t", "https://a.com/")])
        .reply("script.evaluate", eval_ok(r#"["https://a.com/","T"]"#));
    let mut c = FirefoxController::new(b);
    c.back().unwrap();
    let t = c
        .bidi
        .calls
        .iter()
        .find(|x| x.0 == "browsingContext.traverseHistory")
        .unwrap();
    assert_eq!(t.1["delta"], -1);
}

// ---- клиент `BiDi` поверх подделки сокета ----

#[derive(Default)]
struct FakeTransport {
    incoming: VecDeque<String>,
    sent: Vec<String>,
}

impl Transport for FakeTransport {
    fn send(&mut self, text: &str) -> Result<(), WebError> {
        self.sent.push(text.to_owned());
        Ok(())
    }
    fn recv(&mut self, timeout: Duration) -> Result<Option<String>, WebError> {
        if let Some(m) = self.incoming.pop_front() {
            return Ok(Some(m));
        }
        std::thread::sleep(timeout.min(Duration::from_millis(2)));
        Ok(None)
    }
}

fn client(frames: &[&str]) -> BidiClient<FakeTransport> {
    BidiClient::new(FakeTransport {
        incoming: frames.iter().map(|s| (*s).to_owned()).collect(),
        sent: Vec::new(),
    })
}

const T: Duration = Duration::from_millis(50);

#[test]
fn client_matches_id_skips_events_and_stale() {
    let mut c = client(&[
        r#"{"type":"event","method":"browsingContext.load","params":{}}"#,
        r#"{"type":"success","id":99,"result":{"stale":1}}"#,
        r#"{"type":"success","id":1,"result":{"ok":1}}"#,
    ]);
    let r = c.call("browsingContext.getTree", json!({}), T).unwrap();
    assert_eq!(r["ok"], 1);
    let sent: Value = serde_json::from_str(&c.transport.sent[0]).unwrap();
    assert_eq!(sent["id"], 1);
    assert_eq!(sent["method"], "browsingContext.getTree");
}

#[test]
fn client_errors_keep_only_code_class() {
    let mut c = client(&[
        r#"{"type":"error","id":1,"error":"no such frame","message":"https://secret.example"}"#,
        r#"{"type":"error","id":2,"error":"unknown error","message":"NS_ERROR secret"}"#,
    ]);
    assert_eq!(
        c.call("x.y", json!({}), T).unwrap_err(),
        WebError::TabNotFound
    );
    let e = c.call("x.y", json!({}), T).unwrap_err();
    assert!(!e.to_string().contains("secret"));
}

#[test]
fn client_times_out_and_opens_session() {
    let mut c = client(&[]);
    assert!(matches!(
        c.call("x.y", json!({}), Duration::from_millis(20)),
        Err(WebError::Timeout(_))
    ));
    let mut c =
        client(&[r#"{"type":"success","id":1,"result":{"sessionId":"s","capabilities":{}}}"#]);
    c.open_session().unwrap();
    let sent: Value = serde_json::from_str(&c.transport.sent[0]).unwrap();
    assert_eq!(sent["method"], "session.new");
    assert!(sent["params"]["capabilities"].is_object());
}
