//! Вкладки: какая из них рабочая, какую назвал хозяин, как закрыть.

use std::time::{Duration, Instant};

use crate::controller::is_service_page;
use crate::driver::{Driver, TabInfo};
use crate::error::WebError;

/// Сколько ждать исчезновения закрытой вкладки из списка.
const CLOSE_WAIT: Duration = Duration::from_millis(1500);
/// Шаг опроса списка вкладок после закрытия.
const CLOSE_STEP: Duration = Duration::from_millis(5);

/// Сколько после нажатия новая вкладка считается открытой им.
const BORN: Duration = Duration::from_secs(5);

/// Вкладка, с которой работаем. В начале просьбы это последняя использованная (иначе последняя в
/// списке), а если её закрывает другая, то та, что на виду. Дальше она держится: сменить её может
/// только своё нажатие, открывшее новую.
pub(super) fn active_tab<D: Driver + ?Sized>(d: &mut D) -> Result<TabInfo, WebError> {
    let mut infos = d.list_tabs()?;
    let find = |id: Option<&str>| infos.iter().position(|t| Some(t.id.as_str()) == id);
    let last = find(d.mru());
    let at = if d.work().held {
        match last {
            Some(at) => born(d, &infos, at).unwrap_or(at),
            // Вкладку дела закрыли. Ту, что открыло своё нажатие, сменяет прежняя, чужую не берём.
            None => find(d.work().from.as_deref()).ok_or(WebError::TabNotFound)?,
        }
    } else {
        let at = last
            .or_else(|| infos.len().checked_sub(1))
            .ok_or(WebError::NoTab)?;
        shown_instead(d, &infos, &infos[at].id).unwrap_or(at)
    };
    let tab = infos.swap_remove(at);
    hold(d, Some(&tab.id));
    Ok(tab)
}

/// Дело идёт в этой вкладке.
pub(super) fn hold<D: Driver + ?Sized>(d: &mut D, id: Option<&str>) {
    d.set_mru(id);
    d.work().held = id.is_some();
}

/// Вкладка, которую открыло последнее нажатие: её не было, она открыта из рабочей и теперь на виду
/// вместо неё. Та, что хозяин в эти же секунды открыл сам, рабочей не становится.
fn born<D: Driver + ?Sized>(d: &mut D, infos: &[TabInfo], at: usize) -> Option<usize> {
    let (when, before) = d.work().pressed.take()?;
    let from = Some(infos[at].id.as_str());
    let new = |t: &TabInfo| {
        t.opener.as_deref() == from && !before.contains(&t.id) && !is_service_page(&t.url)
    };
    let shown = if when.elapsed() < BORN && infos.iter().any(new) {
        shown_instead(d, infos, &infos[at].id).filter(|i| new(&infos[*i]))
    } else {
        None
    };
    if shown.is_some() {
        d.work().from = Some(infos[at].id.clone());
    } else if when.elapsed() < BORN {
        d.work().pressed = Some((when, before));
    }
    shown
}

/// Сейчас будет нажатие: запомнить, какие вкладки были до него.
pub(super) fn before_press<D: Driver + ?Sized>(d: &mut D) -> Result<(), WebError> {
    let ids = d.list_tabs()?.into_iter().map(|t| t.id).collect();
    d.work().pressed = Some((Instant::now(), ids));
    Ok(())
}

/// Её номер и адрес.
pub(super) fn active_page<D: Driver + ?Sized>(d: &mut D) -> Result<(String, String), WebError> {
    active_tab(d).map(|t| (t.id, t.url))
}

/// Какая вкладка на виду вместо `id`. `None`: на виду она сама или не видно ни одной (окно
/// свёрнуто либо закрыто другим), тогда судить не о чем.
pub(super) fn shown_instead<D: Driver + ?Sized>(
    d: &mut D,
    infos: &[TabInfo],
    id: &str,
) -> Option<usize> {
    let mut state = |id: &str| d.eval(id, "document.visibilityState").unwrap_or_default();
    if infos.len() < 2 || state(id) != "hidden" {
        return None;
    }
    infos
        .iter()
        .position(|t| t.id != id && state(&t.id) == "visible")
}

pub(super) fn active_target<D: Driver + ?Sized>(d: &mut D) -> Result<String, WebError> {
    active_page(d).map(|p| p.0)
}

pub(super) fn close_by_id<D: Driver + ?Sized>(d: &mut D, id: &str) -> Result<(), WebError> {
    let infos = d.list_tabs()?;
    if !infos.iter().any(|t| t.id == id) {
        return Err(WebError::TabNotFound);
    }
    if infos.len() <= 1 {
        return Err(WebError::LastTab);
    }
    d.close_tab_raw(id)?;
    // Браузер закрывает вкладку чуть позже ответа: ждём, пока она пропадёт из списка, иначе
    // следующий вызов увидит закрытую вкладку живой.
    let deadline = Instant::now() + CLOSE_WAIT;
    while d.list_tabs()?.iter().any(|t| t.id == id) {
        if Instant::now() >= deadline {
            return Err(WebError::TabStays);
        }
        std::thread::sleep(CLOSE_STEP);
    }
    if d.mru() == Some(id) {
        // Следующей рабочей становится последняя из оставшихся вкладок.
        let next = infos
            .iter()
            .rev()
            .find(|t| t.id != id)
            .map(|t| t.id.clone());
        hold(d, next.as_deref());
    }
    Ok(())
}

/// Какую вкладку хозяин имел в виду. Число — номер с единицы; иначе слова из заголовка или адреса.
pub(super) fn pick_tab<'a>(tabs: &'a [TabInfo], query: &str) -> Result<&'a TabInfo, WebError> {
    if let Ok(n) = query.parse::<usize>() {
        return n
            .checked_sub(1)
            .and_then(|i| tabs.get(i))
            .ok_or(WebError::TabNotFound);
    }
    let q = query.to_lowercase();
    let has =
        |t: &&TabInfo| t.title.to_lowercase().contains(&q) || t.url.to_lowercase().contains(&q);
    let mut hits: Vec<&TabInfo> = tabs.iter().filter(has).collect();
    // Названия одного сайта через запятую: подходит любое, но целыми словами.
    if hits.is_empty() && q.contains(',') {
        let named = |t: &&TabInfo| {
            let text = format!("{} {}", t.title, t.url).to_lowercase();
            let words: Vec<&str> = text.split(|c: char| !c.is_alphanumeric()).collect();
            q.split(',')
                .map(str::trim)
                .any(|name| !name.is_empty() && name.split_whitespace().all(|w| words.contains(&w)))
        };
        hits = tabs.iter().filter(named).collect();
    }
    // Названа в падеже, другими буквами или не по порядку: «вкладка с погодой».
    if hits.is_empty() {
        let said = |t: &&TabInfo| alfred_fuzzy::says(query, &t.title).is_some();
        hits = tabs.iter().filter(said).collect();
    }
    match hits.as_slice() {
        [] => Err(WebError::TabNotFound),
        [one] => Ok(one),
        many => {
            let exact: Vec<&&TabInfo> = many
                .iter()
                .filter(|t| t.title.to_lowercase() == q)
                .collect();
            match exact.as_slice() {
                [one] => Ok(**one),
                _ => Err(WebError::Ambiguous(many.len())),
            }
        }
    }
}
