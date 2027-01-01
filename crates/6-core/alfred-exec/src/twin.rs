//! Имя, которое носят и программа, и сайт: «закрой X» закрывает то, что открыто.
//!
//! Вкладка программы это только сайт самой программы: статья о ней носит то же слово в заголовке.
//! Поэтому заголовок лишь отбирает вкладки, а решает адрес. Браузер показывает его у выбранной
//! вкладки, и невыбранную для проверки приходится выбрать; потом на место встаёт прежняя.

use std::sync::Arc;

use alfred_desktop::{Desktop, OwnerHand, UiHands, UiOp};
use alfred_domain::{ActionOutcome, AppId};
use alfred_intent::{bare_host, same_site};

use crate::screen::page::page_title;
use crate::tab_close::{Tab, hits, in_front, selected, strip_tabs, titled};
use crate::{CancelToken, Clock, Executor, IntentLog};

/// Программа, у которой есть сайт с тем же именем.
#[derive(Debug)]
pub(crate) struct SiteTwin {
    /// Программа.
    pub(crate) app: AppId,
    /// Названия сайта через запятую: по ним отбираются вкладки.
    pub(crate) names: String,
    /// Адрес сайта.
    pub(crate) url: &'static str,
}

/// Вкладка, которую надо закрыть вместо программы; `None`: закрывать программу. Открыто и то и
/// другое: вкладка, только если хозяин на неё смотрит. Программа без окон (в трее) вкладке
/// уступает: её не видно.
pub(crate) fn tab_instead<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    app: &AppId,
    cancel: &CancelToken,
) -> Option<Result<Tab, ActionOutcome>> {
    let twin = ex.twins.iter().find(|t| t.app == *app)?;
    let hands = ex.hands.as_ref()?;
    let windows = ex.desktop.find_app(app).ok()?;
    let front = ex.desktop.foreground().ok()?;
    // Программа перед глазами: вкладки можно не искать.
    if front.is_some_and(|f| windows.contains(&f)) {
        return None;
    }
    let mut tabs = hits(ex, &**hands, |t| titled(t, &twin.names)).ok()?;
    let seen = tabs.iter().position(|t| in_front(ex, &**hands, front, t));
    if let Some(i) = seen {
        let tab = tabs.swap_remove(i);
        if shows(ex, hands, &tab, twin.url) {
            return Some(Ok(tab));
        }
    }
    if !windows.is_empty() {
        return None;
    }
    let mut own: Vec<Tab> = Vec::new();
    for tab in tabs {
        if cancel.is_cancelled() {
            return None;
        }
        if is_site(ex, hands, &tab, twin.url) {
            own.push(tab);
        }
    }
    let candidates = own.len();
    let tab = own.pop()?;
    Some(if candidates == 1 {
        Ok(tab)
    } else {
        Err(ActionOutcome::Ambiguous { candidates })
    })
}

/// Открыт ли во вкладке этот сайт. Полоса вкладок остаётся такой, какой была.
fn is_site<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &Arc<dyn UiHands>,
    tab: &Tab,
    url: &str,
) -> bool {
    if selected(ex, &**hands, tab) {
        return shows(ex, hands, tab, url);
    }
    let limit = ex.cfg.press_deadline;
    // Хозяин печатает в этом окне: его буквы и Enter ушли бы на страницу, которую мы выбрали.
    let front = ex.desktop.foreground().ok().flatten() == Some(tab.window);
    if front && ex.desktop.owner_hand().is_none_or(OwnerHand::typing) {
        return false;
    }
    // Прежнюю вкладку не узнать, значит и не вернуть: чужую полосу не трогаем.
    let before = strip_tabs(&**hands, tab.window).unwrap_or_default();
    let Some(before) = before.iter().find(|t| selected(ex, &**hands, t)) else {
        return false;
    };
    if hands
        .act(tab.window, &tab.el, &UiOp::Select, limit)
        .is_err()
    {
        return false;
    }
    let own = switched(ex, &**hands, tab) && shows(ex, hands, tab, url);
    // Хозяин сам перешёл на другую вкладку: прочитан мог быть её адрес, а возвращать его нельзя.
    if !selected(ex, &**hands, tab) {
        return false;
    }
    // Не вернулась: закрытию это не мешает, а повторять незачем.
    let _ = hands.act(before.window, &before.el, &UiOp::Select, limit);
    own
}

/// Дождаться, что окно показывает эту вкладку: до того в строке стоит адрес прежней.
fn switched<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
    tab: &Tab,
) -> bool {
    let deadline = ex.clock.now().saturating_add(ex.cfg.verify_wait);
    loop {
        let title = ex.desktop.window_title(tab.window).ok().flatten();
        // К имени вкладки браузер дописывает своё («звук», «память»), к заголовку окна себя.
        let same = title.is_some_and(|t| {
            let page = page_title(&t);
            t.starts_with(tab.page()) || (!page.is_empty() && tab.page().starts_with(page))
        });
        if same && selected(ex, hands, tab) {
            return true;
        }
        if ex.clock.now() >= deadline {
            return false;
        }
        ex.clock.sleep(ex.cfg.poll_every);
    }
}

/// Стоит ли в окне этой выбранной вкладки адрес сайта `url`. Адреса не видно: нет.
fn shows<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &Arc<dyn UiHands>,
    tab: &Tab,
    url: &str,
) -> bool {
    ex.address_in(hands, tab.window)
        .is_some_and(|open| of_site(&open, url))
}

/// Адрес `open` внутри сайта `site`: тот же узел или его поддомен и тот же раздел, если сайт это
/// раздел («google.com/maps»).
fn of_site(open: &str, site: &str) -> bool {
    let path = |url: &str| {
        let rest = url.split_once("://").map_or(url, |(_, r)| r);
        let path = rest.split_once('/').map_or("", |(_, p)| p);
        path.trim_end_matches('/').to_owned()
    };
    same_site(&bare_host(open), &bare_host(site)) && path(open).starts_with(&path(site))
}

#[cfg(test)]
mod tests {
    use super::of_site;

    #[test]
    fn an_article_about_the_program_is_not_its_site() {
        let site = "https://web.telegram.org/";
        assert!(of_site("web.telegram.org/k/#@name", site));
        assert!(!of_site("https://ru.wikipedia.org/wiki/Telegram", site));
        assert!(!of_site("https://web.telegram.org.example.com/", site));
        let maps = "https://www.google.com/maps";
        assert!(of_site("https://www.google.com/maps/@52.5,13.4", maps));
        assert!(!of_site("google.com/search?q=maps", maps));
    }
}
