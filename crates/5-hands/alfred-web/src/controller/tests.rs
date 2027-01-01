//! Тесты драйвера Chromium на поддельном CDP.

use alfred_domain::{RISKY_FOUND, Reversibility};
use std::collections::VecDeque;

use super::*;
use crate::url::SearchEngine;

/// Подделка CDP: журнал вызовов и заготовленные ответы по имени метода.
#[derive(Default)]
struct FakeCdp {
    calls: Vec<(Option<String>, String, Value)>,
    replies: HashMap<String, VecDeque<Result<Value, WebError>>>,
    load_fires: bool,
}

impl FakeCdp {
    fn reply(mut self, method: &str, v: Value) -> Self {
        self.replies
            .entry(method.into())
            .or_default()
            .push_back(Ok(v));
        self
    }
    fn methods(&self) -> Vec<&str> {
        self.calls.iter().map(|c| c.1.as_str()).collect()
    }
}

impl Cdp for FakeCdp {
    fn call(
        &mut self,
        session: Option<&str>,
        method: &str,
        params: Value,
        _t: Duration,
    ) -> Result<Value, WebError> {
        self.calls
            .push((session.map(Into::into), method.into(), params));
        match self.replies.get_mut(method) {
            Some(q) if q.len() > 1 => q.pop_front().unwrap(),
            Some(q) => q.front().cloned().unwrap_or(Ok(json!({}))),
            None => Ok(json!({})),
        }
    }
    fn wait_event(&mut self, _s: Option<&str>, _m: &str, _t: Duration) -> Result<bool, WebError> {
        Ok(self.load_fires)
    }
    fn clear_events(&mut self) {}
}

fn targets(list: &[(&str, &str, &str)]) -> Value {
    let infos: Vec<Value> = list
        .iter()
        .map(|(id, title, url)| json!({"targetId": id, "type": "page", "title": title, "url": url}))
        .collect();
    let mut all = infos;
    all.push(json!({"targetId": "SW", "type": "service_worker", "title": "", "url": "x"}));
    json!({"targetInfos": all})
}

fn eval_reply(s: &str) -> Value {
    json!({"result": {"type": "string", "value": s}})
}

fn base(list: &[(&str, &str, &str)]) -> FakeCdp {
    FakeCdp {
        load_fires: true,
        ..FakeCdp::default()
    }
    .reply("Target.getTargets", targets(list))
    .reply("Target.attachToTarget", json!({"sessionId": "S1"}))
}

#[test]
fn same_page_is_activated_not_navigated() {
    let cdp = base(&[("A", "t", "https://a.com/x"), ("B", "t", "https://b.com/")]).reply(
        "Runtime.evaluate",
        eval_reply(r#"["https://a.com/x","Заголовок"]"#),
    );
    let mut c = ChromeController::new(cdp);
    let r = c.open("https://a.com/x?utm=1").unwrap();
    assert_eq!(r.how, OpenHow::Activated);
    assert_eq!(r.tab.as_str(), "A");
    assert_eq!(r.evidence.title.expose(), "Заголовок");
    let m = c.cdp.methods();
    assert!(m.contains(&"Target.activateTarget"));
    assert!(!m.contains(&"Page.navigate") && !m.contains(&"Target.createTarget"));
}

#[test]
fn other_page_navigates_last_tab_without_new_window() {
    let cdp = base(&[("A", "t", "https://a.com/"), ("B", "t", "https://b.com/")])
        .reply("Page.navigate", json!({"frameId": "F"}))
        .reply(
            "Runtime.evaluate",
            eval_reply(r#"["https://c.com/","C","complete"]"#),
        );
    let mut c = ChromeController::new(cdp);
    let r = c.open("https://c.com/").unwrap();
    assert_eq!((r.how, r.loaded), (OpenHow::Navigated, true));
    assert_eq!(r.tab.as_str(), "B");
    let nav = c.cdp.calls.iter().find(|x| x.1 == "Page.navigate").unwrap();
    assert_eq!(nav.0.as_deref(), Some("S1"));
    assert!(!c.cdp.methods().contains(&"Target.createTarget"));
    // следующая навигация идёт в ту же вкладку (MRU)
    c.open("https://d.com/").unwrap();
    let navs: Vec<_> = c
        .cdp
        .calls
        .iter()
        .filter(|x| x.1 == "Page.navigate")
        .collect();
    assert_eq!(navs.len(), 2);
    assert_eq!(c.mru.as_deref(), Some("B"));
}

#[test]
fn close_browser_sends_browser_close_and_forgets_sessions() {
    let cdp = base(&[("A", "t", "https://a.com/")])
        .reply("Page.navigate", json!({"frameId": "F"}))
        .reply(
            "Runtime.evaluate",
            eval_reply(r#"["https://b.com/","B","complete"]"#),
        );
    let mut c = ChromeController::new(cdp);
    c.open("https://b.com/").unwrap();
    assert!(!c.sessions.is_empty());
    c.close_browser().unwrap();
    assert!(c.cdp.methods().contains(&"Browser.close"));
    assert!(c.sessions.is_empty() && c.mru.is_none());
}

#[test]
fn new_tab_only_on_request_and_same_window() {
    let cdp = base(&[("A", "t", "https://a.com/")])
        .reply("Target.createTarget", json!({"targetId": "N"}))
        .reply(
            "Runtime.evaluate",
            eval_reply(r#"["https://c.com/","C","complete"]"#),
        );
    let mut c = ChromeController::new(cdp);
    let r = c.open_new_tab("https://c.com/").unwrap();
    assert_eq!(r.how, OpenHow::NewTab);
    let create = c
        .cdp
        .calls
        .iter()
        .find(|x| x.1 == "Target.createTarget")
        .unwrap();
    assert_eq!(create.2["newWindow"], json!(false));
}

#[test]
fn unsafe_urls_make_no_calls() {
    let mut c = ChromeController::new(base(&[("A", "t", "https://a.com/")]));
    for u in [
        "javascript:alert(1)",
        "file:///etc/passwd",
        "data:text/html,x",
    ] {
        assert!(matches!(c.open(u), Err(WebError::UnsafeUrl(_))));
        assert!(matches!(c.open_new_tab(u), Err(WebError::UnsafeUrl(_))));
    }
    assert!(c.cdp.calls.is_empty());
}

#[test]
fn navigation_error_and_download_refused() {
    let cdp = base(&[("A", "t", "https://a.com/")]).reply(
        "Page.navigate",
        json!({"errorText": "net::ERR_NAME_NOT_RESOLVED"}),
    );
    let mut c = ChromeController::new(cdp);
    assert_eq!(
        c.open("https://zzz.invalid/").unwrap_err(),
        WebError::NavigationFailed
    );
    let cdp =
        base(&[("A", "t", "https://a.com/")]).reply("Page.navigate", json!({"isDownload": true}));
    let mut c = ChromeController::new(cdp);
    assert!(matches!(
        c.open("https://a.com/f.zip"),
        Err(WebError::Refused(_))
    ));
}

#[test]
fn search_opens_built_url() {
    let cdp = base(&[("A", "t", "https://a.com/")])
        .reply("Runtime.evaluate", eval_reply(r#"["u","t","complete"]"#));
    let mut c = ChromeController::new(cdp);
    c.search("кошки", SearchEngine::YouTube).unwrap();
    let nav = c.cdp.calls.iter().find(|x| x.1 == "Page.navigate").unwrap();
    assert!(
        nav.2["url"]
            .as_str()
            .unwrap()
            .starts_with("https://www.youtube.com/results?search_query=%D0%BA")
    );
}

#[test]
fn read_page_is_foreign_and_truncated_in_one_script() {
    let page =
        json!({"title": "T", "url": "https://a.com/", "ready": "complete", "text": "ёёёёёёёёёё"})
            .to_string();
    let cdp = base(&[("A", "t", "https://a.com/")]).reply("Runtime.evaluate", eval_reply(&page));
    let mut c = ChromeController::new(cdp);
    let p = c.read_page(4).unwrap();
    assert_eq!(p.text.expose(), "ёёёё");
    assert!(!format!("{p:?}").contains('ё'));
    assert!(!serde_json::to_string(&p.text).unwrap().contains('ё'));
    let evals = c
        .cdp
        .methods()
        .iter()
        .filter(|m| **m == "Runtime.evaluate")
        .count();
    assert_eq!(evals, 1, "чтение страницы это один Runtime.evaluate");
    assert_eq!(c.last_timing().unwrap().op, "read_page");
}

/// Регресс: сразу после запуска Chrome событие загрузки стартовой страницы принималось за
/// загрузку нужной, и чтение видело чужой документ. Теперь ждём именно запрошенный адрес.
#[test]
fn stale_startup_page_load_is_not_taken_for_target() {
    let cdp = base(&[("A", "New Tab", "chrome://newtab/")])
        .reply("Page.navigate", json!({"frameId": "F", "loaderId": "L"}))
        // load стартовой страницы уже «сработал» (load_fires), документ ещё прежний
        .reply(
            "Runtime.evaluate",
            eval_reply(r#"["chrome://newtab/","New Tab","complete"]"#),
        )
        .reply(
            "Runtime.evaluate",
            eval_reply(r#"["about:blank","","complete"]"#),
        )
        .reply(
            "Runtime.evaluate",
            eval_reply(r#"["https://example.com/","Example","loading"]"#),
        )
        .reply(
            "Runtime.evaluate",
            eval_reply(r#"["https://example.com/","Example Domain","complete"]"#),
        );
    let mut c = ChromeController::new(cdp);
    let r = c.open("https://example.com/").unwrap();
    assert!(r.loaded);
    assert_eq!(r.evidence.url.expose(), "https://example.com/");
    assert_eq!(r.evidence.title.expose(), "Example Domain");
    let evals = c
        .cdp
        .methods()
        .iter()
        .filter(|m| **m == "Runtime.evaluate")
        .count();
    // четыре опроса документа и один обход страницы для карты сайта
    assert_eq!(evals, 5);
    assert!(c.pending.is_none());
}

#[test]
fn old_ready_document_is_not_the_navigation_target() {
    let cdp = base(&[("A", "t", "https://a.com/")]).reply(
        "Runtime.evaluate",
        eval_reply(r#"["https://a.com/","t","complete"]"#),
    );
    let mut c = ChromeController::new(cdp);
    // готовая прежняя страница при той же вкладке и другом адресе — не цель
    let (ok, _) = c
        .wait_navigated(
            "A",
            "https://c.com/",
            "https://a.com/",
            Duration::from_millis(100),
        )
        .unwrap();
    assert!(!ok);
}

#[test]
fn read_page_waits_for_document_to_complete() {
    let loading =
        json!({"title": "T", "url": "https://a.com/", "ready": "loading", "text": "ещё грузится"})
            .to_string();
    let done = json!({"title": "T", "url": "https://a.com/", "ready": "complete", "text": "Example Domain"}).to_string();
    let cdp = base(&[("A", "t", "https://a.com/")])
        .reply("Runtime.evaluate", eval_reply(&loading))
        .reply(
            "Runtime.evaluate",
            eval_reply(r#"["https://a.com/","T","complete"]"#),
        )
        .reply("Runtime.evaluate", eval_reply(&done));
    let mut c = ChromeController::new(cdp);
    assert_eq!(c.read_page(100).unwrap().text.expose(), "Example Domain");
    let evals = c
        .cdp
        .methods()
        .iter()
        .filter(|m| **m == "Runtime.evaluate")
        .count();
    assert_eq!(evals, 3);
}

#[test]
fn read_after_slow_navigation_waits_for_target_first() {
    // навигация не уложилась в предел: pending; чтение сперва дожидается нужного документа
    let done =
        json!({"title": "T", "url": "https://slow.com/", "ready": "complete", "text": "готово"})
            .to_string();
    let cdp = base(&[("A", "t", "https://a.com/")])
        .reply("Page.navigate", json!({"frameId": "F"}))
        .reply(
            "Runtime.evaluate",
            eval_reply(r#"["https://a.com/","t","complete"]"#),
        )
        .reply(
            "Runtime.evaluate",
            eval_reply(r#"["https://slow.com/","S","complete"]"#),
        )
        .reply("Runtime.evaluate", eval_reply(&done));
    let mut c = ChromeController::new(cdp);
    c.pending = Some(Pending {
        target: "A".into(),
        key: "https://slow.com:443".into(),
        before: "https://a.com/".into(),
    });
    assert!(c.navigating());
    assert_eq!(c.read_page(100).unwrap().text.expose(), "готово");
    assert!(!c.navigating());
}

#[test]
fn read_page_without_tabs_is_error() {
    let mut c = ChromeController::new(base(&[]));
    assert_eq!(c.read_page(100).unwrap_err(), WebError::NoTab);
}

#[test]
fn click_and_type_interpretation() {
    for (answer, expect) in [
        ("ok", Ok(())),
        ("none", Err(WebError::ElementNotFound)),
        ("ambiguous:2", Err(WebError::Ambiguous(2))),
        ("unsafe", Err(WebError::Refused("небезопасный элемент"))),
    ] {
        let cdp =
            base(&[("A", "t", "https://a.com/")]).reply("Runtime.evaluate", eval_reply(answer));
        let mut c = ChromeController::new(cdp);
        assert_eq!(c.click_text("Войти", Reversibility::Reversible), expect);
    }
    let mut c = ChromeController::new(base(&[("A", "t", "https://a.com/")]));
    assert!(c.click_text("  ", Reversibility::Reversible).is_err());
    assert!(c.type_into("", "x", false).is_err());
}

#[test]
fn script_exception_is_error() {
    let cdp = base(&[("A", "t", "https://a.com/")]).reply(
        "Runtime.evaluate",
        json!({"exceptionDetails": {"text": "boom"}}),
    );
    let mut c = ChromeController::new(cdp);
    assert!(matches!(
        c.scroll(ScrollDir::Down),
        Err(WebError::Protocol(_))
    ));
}

#[test]
fn close_tab_rules() {
    let mut c = ChromeController::new(base(&[("A", "t", "https://a.com/")]));
    assert_eq!(
        c.close_tab(&TabId::parse("A").unwrap()).unwrap_err(),
        WebError::LastTab
    );
    let both = [("A", "t", "u1"), ("B", "t", "u2")];
    let mut c = ChromeController::new(
        base(&both)
            .reply("Target.getTargets", targets(&both))
            .reply("Target.getTargets", targets(&both[..1])),
    );
    assert_eq!(
        c.close_tab(&TabId::parse("Z").unwrap()).unwrap_err(),
        WebError::TabNotFound
    );
    c.close_tab(&TabId::parse("B").unwrap()).unwrap();
    assert!(c.cdp.methods().contains(&"Target.closeTarget"));
    // Страница удержала вкладку: «закрыл» говорить нельзя.
    let mut held = ChromeController::new(base(&both));
    assert_eq!(
        held.close_tab(&TabId::parse("B").unwrap()).unwrap_err(),
        WebError::TabStays
    );
}

#[test]
fn tabs_lists_only_pages_and_hides_text() {
    let mut c = ChromeController::new(base(&[("A", "секрет", "https://a.com/")]));
    let tabs = c.tabs().unwrap();
    assert_eq!(tabs.len(), 1);
    assert!(!format!("{tabs:?}").contains("секрет"));
}

#[test]
fn tab_id_validation() {
    assert!(TabId::parse("AB12").is_ok());
    for bad in ["", "a b", "a/../b", &"x".repeat(65), "я"] {
        assert!(TabId::parse(bad).is_err());
    }
}

#[test]
fn tab_ops_in_same_window_and_active_tab_follows() {
    let cdp = base(&[
        ("A", "Почта", "https://a.com/"),
        ("B", "Видео", "https://b.com/"),
    ])
    .reply("Target.createTarget", json!({"targetId": "N"}))
    .reply(
        "Runtime.evaluate",
        eval_reply(r#"["https://a.com/","Почта"]"#),
    );
    let mut c = ChromeController::new(cdp);
    let r = c.switch_tab("почта").unwrap();
    assert_eq!((r.tab.as_str(), r.how), ("A", OpenHow::Activated));
    assert!(c.cdp.methods().contains(&"Target.activateTarget"));
    assert_eq!(c.mru.as_deref(), Some("A"));
    let n = c.new_tab().unwrap();
    assert_eq!(n.as_str(), "N");
    let create = c
        .cdp
        .calls
        .iter()
        .find(|x| x.1 == "Target.createTarget")
        .unwrap();
    assert_eq!(create.2["newWindow"], json!(false));
    assert_eq!(c.mru.as_deref(), Some("N"));
    assert_eq!(c.switch_tab("банк").unwrap_err(), WebError::TabNotFound);
    assert_eq!(c.switch_tab("").unwrap_err(), WebError::BadInput("вкладка"));
}

#[test]
fn close_active_tab_picks_remaining_as_next() {
    let both = [("A", "t", "u1"), ("B", "t", "u2")];
    let cdp = base(&both)
        .reply("Target.getTargets", targets(&both))
        .reply("Target.getTargets", targets(&both[..1]));
    let mut c = ChromeController::new(cdp);
    c.set_mru(Some("B"));
    c.close_active_tab().unwrap();
    let close = c
        .cdp
        .calls
        .iter()
        .find(|x| x.1 == "Target.closeTarget")
        .unwrap();
    assert_eq!(close.2["targetId"], "B");
    assert_eq!(c.mru.as_deref(), Some("A"));
    let mut one = ChromeController::new(base(&[("A", "t", "u")]));
    assert_eq!(one.close_active_tab().unwrap_err(), WebError::LastTab);
}

#[test]
fn find_fill_download_and_screenshot() {
    let cdp = base(&[("A", "t", "https://a.com/")])
        .reply("Runtime.evaluate", eval_reply("ok:1:3"))
        .reply("Page.captureScreenshot", json!({"data": "UE5HX0RBVEE="}));
    let mut c = ChromeController::new(cdp);
    assert_eq!(
        c.find_in_page("слово").unwrap(),
        crate::FindReport { index: 1, total: 3 }
    );
    assert_eq!(c.screenshot().unwrap().base64(), "UE5HX0RBVEE=");
    assert!(c.find_in_page("  ").is_err());
    assert!(c.fill_field("", "x").is_err());
    assert!(c.download_link("").is_err());
    let long = "я".repeat(MAX_TYPED_CHARS + 1);
    assert_eq!(c.fill_field("Имя", &long).unwrap_err(), WebError::TooLong);
    // скрипты ушли в страницу строкой JSON, а не склейкой
    let sent: Vec<&Value> = c
        .cdp
        .calls
        .iter()
        .filter(|x| x.1 == "Runtime.evaluate")
        .map(|x| &x.2["expression"])
        .collect();
    assert!(sent[0].as_str().unwrap().contains("__alfredFind"));
}

#[test]
fn timings_recorded_for_every_op() {
    let cdp = base(&[("A", "t", "https://a.com/")]).reply("Runtime.evaluate", eval_reply("ok"));
    let mut c = ChromeController::new(cdp);
    c.scroll(ScrollDir::Down).unwrap();
    c.click_text("ОК", Reversibility::Reversible).unwrap();
    let ops: Vec<_> = c.recent_timings().iter().map(|t| t.op).collect();
    assert_eq!(ops, ["scroll", "click_text"]);
}

#[test]
fn back_waits_for_changed_document_not_for_load_event() {
    let cdp = base(&[("A", "t", "https://b.com/")])
        .reply("Page.getNavigationHistory", json!({"currentIndex": 2}))
        .reply(
            "Runtime.evaluate",
            eval_reply(r#"["https://b.com/","B","complete"]"#),
        )
        .reply("Runtime.evaluate", eval_reply("ok"))
        .reply(
            "Runtime.evaluate",
            eval_reply(r#"["https://b.com/","B","complete"]"#),
        )
        .reply(
            "Runtime.evaluate",
            eval_reply(r#"["https://a.com/","A","complete"]"#),
        )
        .reply("Runtime.evaluate", eval_reply(r#"["https://a.com/","A"]"#));
    let mut c = ChromeController::new(cdp);
    let started = Instant::now();
    let e = c.back().unwrap();
    assert_eq!(e.title.expose(), "A");
    assert!(started.elapsed() < Duration::from_millis(500));
}

#[test]
fn back_at_history_start_is_refused_at_once() {
    let cdp = base(&[("A", "t", "https://a.com/")])
        .reply("Page.getNavigationHistory", json!({"currentIndex": 0}));
    let mut c = ChromeController::new(cdp);
    let started = Instant::now();
    assert_eq!(c.back().unwrap_err(), WebError::NoHistory);
    assert!(started.elapsed() < Duration::from_millis(500));
    let evals = c
        .cdp
        .methods()
        .iter()
        .filter(|m| **m == "Runtime.evaluate")
        .count();
    assert_eq!(evals, 0, "страницу не трогаем");
}

fn mapped(c: &mut ChromeController<FakeCdp>) {
    let page = json!({"o": "https://a.com", "p": "/x", "ms": 3, "e": [
        ["button", "Настройки", "#cfg", "", "menu", 1],
        ["input", "Город", "#city", "", "form", 1]
    ]});
    c.sites.learn(&page.to_string());
}

fn evals(c: &ChromeController<FakeCdp>) -> Vec<String> {
    c.cdp
        .calls
        .iter()
        .filter(|x| x.1 == "Runtime.evaluate")
        .map(|x| x.2["expression"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn click_and_fill_go_by_site_map_in_one_call() {
    let cdp = base(&[("A", "t", "https://a.com/x")]).reply("Runtime.evaluate", eval_reply("ok"));
    let mut c = ChromeController::new(cdp);
    mapped(&mut c);
    c.click_text("настроики", Reversibility::Reversible)
        .unwrap();
    c.fill_field("город", "Казань").unwrap();
    let e = evals(&c);
    assert_eq!(e.len(), 2, "по одному вызову на действие");
    assert!(e[0].contains("\"#cfg\"") && e[0].contains("lab(e)!=="));
    assert!(e[1].contains("\"#city\"") && e[1].contains("Казань"));
}

#[test]
fn stale_map_falls_back_to_live_search_and_is_forgotten() {
    let cdp = base(&[("A", "t", "https://a.com/x")])
        .reply("Runtime.evaluate", eval_reply("none"))
        .reply("Runtime.evaluate", eval_reply("ok"));
    let mut c = ChromeController::new(cdp);
    mapped(&mut c);
    c.click_text("Настройки", Reversibility::Reversible)
        .unwrap();
    let e = evals(&c);
    assert_eq!(e.len(), 2);
    assert!(e[1].contains("querySelectorAll('a[href],button"));
    // забытый элемент больше по карте не нажимается
    c.click_text("Настройки", Reversibility::Reversible)
        .unwrap();
    assert!(!evals(&c)[2].contains("lab(e)!=="));
}

#[test]
fn partial_label_is_checked_before_the_click() {
    let run = |label: &str| {
        let cdp = base(&[("A", "t", "https://a.com/x")])
            .reply("Runtime.evaluate", eval_reply(label))
            .reply("Runtime.evaluate", eval_reply("ok"));
        let mut c = ChromeController::new(cdp);
        let r = c.click_text("подтвердить", Reversibility::Reversible);
        (r, evals(&c).len())
    };
    assert_eq!(
        run("button:подтвердить и оплатить"),
        (Err(WebError::Refused(RISKY_FOUND)), 1)
    );
    assert_eq!(run("button:подтвердить адрес"), (Ok(()), 2));
    assert_eq!(
        run("link:как подтвердить почту и оплатить налоги онлайн в этом году"),
        (Ok(()), 2)
    );
}

/// Названо в падеже и не по порядку: берётся единственная подпись с этими словами, из двух не
/// выбирается, а опасная по похожей подписи не нажимается.
#[test]
fn a_label_said_loosely_is_found_by_its_words() {
    let run = |said: &str, names: &str| {
        let cdp = base(&[("A", "t", "https://a.com/x")])
            .reply("Runtime.evaluate", eval_reply("none"))
            .reply("Runtime.evaluate", eval_reply(names))
            .reply("Runtime.evaluate", eval_reply("ok"));
        let mut c = ChromeController::new(cdp);
        let r = c.click_text(said, Reversibility::Reversible);
        (r, evals(&c).last().cloned().unwrap_or_default())
    };
    let page = r#"[false,3,["История города Гейдельберг","Климат","Оплатить заказ"]]"#;
    let (went, last) = run("городу история", page);
    assert_eq!(went, Ok(()));
    assert!(last.contains("История города Гейдельберг"), "{last}");
    let two = r#"[false,2,["История города","История городу Майнц"]]"#;
    assert_eq!(run("историю города", two).0, Ok(()));
    let two = r#"[false,2,["История замка","История моста"]]"#;
    assert_eq!(run("историю", two).0, Err(WebError::Ambiguous(2)));
    let order = r#"[false,1,["Отменить заказ"]]"#;
    assert_eq!(run("заказы", order).0, Err(WebError::ElementNotFound));
    assert_eq!(run("погода", page).0, Err(WebError::ElementNotFound));
    let paid = run("заказа оплатить", page).0;
    assert_eq!(paid, Err(WebError::ElementNotFound));
}

#[test]
fn missing_element_replays_learned_path() {
    let cdp = base(&[("A", "t", "https://a.com/x")])
        .reply("Runtime.evaluate", eval_reply("none")) // «профиль» не видно
        .reply("Runtime.evaluate", eval_reply("[false,1,[\"Аватар\"]]")) // похожего тоже нет
        .reply("Runtime.evaluate", eval_reply("ok")) // аватар
        .reply("Runtime.evaluate", eval_reply("ok")) // профиль
        .reply("Runtime.evaluate", eval_reply("none")) // в другой раз снова не видно
        .reply("Runtime.evaluate", eval_reply("ok"));
    let mut c = ChromeController::new(cdp);
    assert_eq!(
        c.click_text("профиль", Reversibility::Reversible)
            .unwrap_err(),
        WebError::ElementNotFound
    );
    c.click_text("аватар", Reversibility::Reversible).unwrap();
    c.click_text("профиль", Reversibility::Reversible).unwrap();
    // выучено: дальше «профиль» сам нажимает аватар, потом профиль
    let before = evals(&c).len();
    c.click_text("профиль", Reversibility::Reversible).unwrap();
    assert_eq!(evals(&c).len() - before, 3, "промах, аватар, профиль");
}
