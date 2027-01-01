//! Страница: открыть адрес, снять доказательство, прочитать текст и выдачу поиска.

use serde::Deserialize;

use super::FindReport;
use super::tabs::{active_target, hold, shown_instead};
use crate::controller::{
    MAX_READ_CHARS, OpenHow, OpenReport, PageEvidence, PageText, TabId, evidence, is_service_page,
};
use crate::driver::Driver;
use crate::error::WebError;
use crate::foreign::ForeignText;
use crate::plan::{OpenPlan, plan_open};
use crate::scripts;
use crate::serp::{self, SerpPage};
use crate::sites;
use crate::url::parse_http;

/// Ответ скрипта чтения страницы.
#[derive(Deserialize)]
struct RawPage {
    title: String,
    url: String,
    #[serde(default)]
    ready: String,
    text: String,
}

/// Карта страницы одним вызовом: когда страница устоялась и давно не обходилась. Ошибки не мешают
/// хозяину: карта лишь ускоряет.
pub(super) fn learn_page<D: Driver + ?Sized>(d: &mut D, target: &str, url: &str) {
    if d.sites().should_collect(url) {
        let script = scripts::collect_map(sites::MAX_ELEMS, sites::BUDGET_MS);
        if let Ok(raw) = d.eval(target, &script) {
            d.sites().learn(&raw);
        }
    }
}

pub(super) fn snapshot<D: Driver + ?Sized>(
    d: &mut D,
    target: &str,
) -> Result<PageEvidence, WebError> {
    let raw = d.eval(target, scripts::SNAPSHOT)?;
    let [url, title]: [String; 2] =
        serde_json::from_str(&raw).map_err(|_| WebError::Protocol("снимок страницы"))?;
    Ok(evidence(url, title))
}

pub(super) fn open_impl<D: Driver + ?Sized>(
    d: &mut D,
    url: &str,
    new_tab: bool,
) -> Result<OpenReport, WebError> {
    let parsed = parse_http(url)?;
    let url = url.trim();
    let infos = d.list_tabs()?;
    let (target, how) = match plan_open(&infos, &parsed, d.mru(), new_tab) {
        OpenPlan::Activate(id) => {
            d.activate(&id)?;
            hold(d, Some(&id));
            let evidence = snapshot(d, &id)?;
            learn_page(d, &id, evidence.url.expose());
            d.sites()
                .visit(evidence.url.expose(), evidence.title.expose());
            return Ok(OpenReport {
                tab: TabId::parse(&id)?,
                how: OpenHow::Activated,
                loaded: true,
                evidence,
            });
        }
        OpenPlan::Navigate(id) => {
            // Иначе страница откроется за той, на которую хозяин смотрит, и он её не увидит.
            if shown_instead(d, &infos, &id).is_some() {
                d.activate(&id)?;
            }
            (id, OpenHow::Navigated)
        }
        OpenPlan::NewTab => (d.create_tab()?, OpenHow::NewTab),
    };
    TabId::parse(&target)?;
    let before = infos
        .iter()
        .find(|t| t.id == target)
        .map_or_default(|t| t.url.clone());
    hold(d, Some(&target));
    let key = parsed.page_key();
    let (loaded, evidence) = d.navigate(&target, url, &key, &before)?;
    d.sites().drop_trail();
    if loaded {
        learn_page(d, &target, evidence.url.expose());
        d.sites()
            .visit(evidence.url.expose(), evidence.title.expose());
    }
    Ok(OpenReport {
        tab: TabId::parse(&target)?,
        how,
        loaded,
        evidence,
    })
}

/// Снять результаты поиска с активной вкладки; недогруженную страницу один раз дожидаемся.
pub(super) fn serp_impl<D: Driver + ?Sized>(d: &mut D) -> Result<SerpPage, WebError> {
    let target = active_target(d)?;
    if d.navigating() {
        d.settle(&target);
    }
    let (ready, mut page) = serp::parse(&d.eval(&target, scripts::SERP)?)?;
    if page.items.is_empty() && !ready {
        d.settle(&target);
        page = serp::parse(&d.eval(&target, scripts::SERP)?)?.1;
    }
    Ok(page)
}

pub(super) fn read_impl<D: Driver + ?Sized>(
    d: &mut D,
    max_chars: usize,
) -> Result<PageText, WebError> {
    let max = max_chars.clamp(1, MAX_READ_CHARS);
    let target = active_target(d)?;
    let script = scripts::extract(max);
    // Обычный путь: один скрипт. Недогруженную навигацию сперва дожидаемся.
    if d.navigating() {
        d.settle(&target);
    }
    let mut raw = parse_page(&d.eval(&target, &script)?)?;
    if raw.ready != "complete" || is_service_page(&raw.url) {
        d.settle(&target);
        raw = parse_page(&d.eval(&target, &script)?)?;
    }
    let text = match raw.text.char_indices().nth(max) {
        Some((i, _)) => &raw.text[..i],
        None => &raw.text,
    };
    Ok(PageText {
        title: ForeignText::new(raw.title),
        url: ForeignText::new(raw.url),
        text: ForeignText::new(text),
    })
}

fn parse_page(raw: &str) -> Result<RawPage, WebError> {
    serde_json::from_str(raw).map_err(|_| WebError::Protocol("текст страницы"))
}

pub(super) fn parse_find(answer: &str) -> Result<FindReport, WebError> {
    if answer == "none" {
        return Err(WebError::ElementNotFound);
    }
    let mut parts = answer
        .strip_prefix("ok:")
        .ok_or(WebError::Protocol("ответ скрипта"))?
        .split(':');
    let num = |p: Option<&str>| {
        p.and_then(|x| x.parse::<usize>().ok())
            .ok_or(WebError::Protocol("ответ скрипта"))
    };
    let index = num(parts.next())?;
    let total = num(parts.next())?;
    Ok(FindReport { index, total })
}
