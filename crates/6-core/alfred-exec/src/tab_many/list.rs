//! «Что в открытых вкладках»: названия вкладок браузеров хозяина. Только чтение: ничего не
//! переключается и не нажимается.
//!
//! Названия чужие: они звучат хозяину, в историю и журнал не идут, а мозгу говорятся как чужой текст:
//! когда просьба о вкладках ([`beside`]) или названной им вкладки нет ([`tell_open`]). Личные вкладки (почта,
//! переписка, деньги, здоровье) только считаются, частные окна не читаются. Что прочитать не
//! удалось, говорится: число без этого было бы неправдой.

use std::cmp::Reverse;

use alfred_app_maps::private_tab;
use alfred_desktop::{Desktop, UiElement, UiHands, UiQuery, UiRole};
use alfred_domain::{ActionOutcome, ActionRequest, FailReason, Origin, Proof, WindowRef};
use alfred_web::ForeignText;

use super::told;
use crate::hands::{cancelled_before, done, no_hands};
use crate::screen::clean;
use crate::screen::page::{page_title, private_button, private_mark};
use crate::services::{Detail, TabList};
use crate::tab_close::{AWAKES, AWAKES_FRONT, fit, is_browser, seen_soon, strip_in};
use crate::{CancelToken, Clock, Executor, IntentLog};

/// Окон браузера, которые читаются за одну просьбу.
const MAX_WINDOWS: usize = 6;
/// Названий, которые звучат: дальше хозяин уже не слушает.
const MAX_NAMES: usize = 12;
/// Знаков одного названия.
const NAME_CHARS: usize = 60;

const NO_BROWSER: &str = "Открытого браузера не вижу.";
const NO_WINDOWS: &str = "Окна прочитать не смог, вкладок не вижу.";
const PRIVATE: &str = "Открыто частное окно, его вкладки не называю.";
const NO_TABS: &str = "Вкладки в браузере прочитать не смог.";

pub(crate) fn list<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    cancel: &CancelToken,
) -> ActionOutcome {
    if cancel.is_cancelled() {
        return cancelled_before();
    }
    drop(ex.take_detail());
    let Some(hands) = ex.hands.as_deref() else {
        return no_hands();
    };
    let (windows, missed) = browsers(ex);
    let Some(&first) = windows.first() else {
        return told(if missed { NO_WINDOWS } else { NO_BROWSER }.to_owned());
    };
    ex.logged(req, || {
        let mut found = Found {
            missed,
            ..Found::default()
        };
        for window in &windows {
            match read_window(ex, hands, *window) {
                Strip::Tabs(names) => found.names.extend(names),
                Strip::One(name) => {
                    found.names.push(name);
                    found.missed = true;
                }
                Strip::Private => found.closed = true,
                Strip::Unread => found.missed = true,
            }
        }
        if found.names.is_empty() {
            return told(if found.missed { NO_TABS } else { PRIVATE }.to_owned());
        }
        ex.put_detail(Detail::TabList(report(&found)));
        done(&ex.desktop, first, Proof::StateRead)
    })
}

/// Вкладка не нашлась или подходят несколько: мозг узнаёт, какие открыты, похожие первыми, и называет
/// нужную точно или спрашивает хозяина. Сам он этих названий не видит, поэтому раньше повторял ту же
/// строку, пока дело не останавливали. Личные вкладки и частные окна остаются здесь, как и вслух.
pub(crate) fn tell_open<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    asked: &str,
    outcome: &ActionOutcome,
) {
    let lost = matches!(
        outcome,
        ActionOutcome::Failed(FailReason::NotFound) | ActionOutcome::Ambiguous { .. }
    );
    let Some(hands) = ex
        .hands
        .as_deref()
        .filter(|_| lost && matches!(req.origin, Origin::Model { .. }))
    else {
        return;
    };
    let mut found = Found::default();
    for window in browsers(ex).0 {
        match read_window(ex, hands, window) {
            Strip::Tabs(names) => found.names.extend(names),
            Strip::One(name) => {
                found.names.push(name);
                found.missed = true;
            }
            Strip::Unread => found.missed = true,
            Strip::Private => {}
        }
    }
    found.names.sort_by_cached_key(|n| Reverse(fit(n, asked)));
    let open = report(&found).names;
    if !open.is_empty() {
        let part = if found.missed {
            " (в одном из окон видна только открытая)"
        } else {
            ""
        };
        let told = format!("открыты вкладки{part}: {}", open.expose());
        ex.put_detail(Detail::Aside(ForeignText::new(told)));
    }
}

/// Начала слов, при которых речь может идти о другой вкладке: о ней самой, закрыть, открыть, найти
/// открытое. Нет их, и названия мозг узнаёт, как раньше, кругом позже ([`tell_open`]).
const ABOUT_TABS: [&str; 14] = [
    "вклад",
    "закр",
    "убер",
    "убра",
    "откр",
    "верн",
    "перей",
    "переключ",
    "покаж",
    "tab",
    "clos",
    "open",
    "switch",
    "show",
];

/// С чего в описании экрана начинается строка с названиями соседних вкладок.
pub const TABS_BESIDE: &str = "вкладки рядом: ";

/// Соседние вкладки окна впереди, какими их видит мозг.
#[derive(Default)]
pub(crate) struct Beside {
    /// Сколько их.
    pub(crate) others: usize,
    /// Как называются, если просьба `wish` может быть о них. Слова чужие: место им под меткой страницы.
    pub(crate) names: Option<String>,
}

/// «Одна вкладка не про растения, закрой её»: какая, без названий не узнать, и мозг обходил их по одной
/// (25.12, пять кругов). Всё уже прочитано вместе с окном `title`, спрашивать браузер ещё раз незачем.
pub(crate) fn beside(
    window: WindowRef,
    all: &[UiElement],
    title: Option<&str>,
    wish: &str,
) -> Beside {
    let mut strip = strip_in(window, all);
    let others = strip.len().saturating_sub(1);
    let low = wish.to_lowercase();
    let about = low
        .split(|c: char| !c.is_alphanumeric())
        .any(|w| ABOUT_TABS.iter().any(|s| w.starts_with(s)));
    let Some(title) = title
        .filter(|t| others > 0 && about && !private_mark(t) && !all.iter().any(private_button))
    else {
        return Beside {
            others,
            names: None,
        };
    };
    // Открытую называет само окно.
    let open = page_title(title);
    if let Some(at) = (strip.iter()).position(|t| t.page().trim() == open.trim()) {
        strip.remove(at);
    }
    let list = report(&Found {
        names: (strip.iter()).map(|t| t.page().to_owned()).collect(),
        ..Found::default()
    });
    let names = (!list.names.is_empty()).then(|| {
        let own = match list.hidden {
            0 => String::new(),
            n => format!("; личных, без названия: {n}"),
        };
        format!("{TABS_BESIDE}{}{own}", list.names.expose())
    });
    Beside { others, names }
}

/// Что прочитано во всех окнах.
#[derive(Default)]
struct Found {
    names: Vec<String>,
    closed: bool,
    missed: bool,
}

/// Одно окно браузера.
enum Strip {
    Tabs(Vec<String>),
    /// Видна только открытая.
    One(String),
    /// Частное: не читается.
    Private,
    /// Не прочиталось: сбой, полосы не видно, окно свёрнуто.
    Unread,
}

/// Окна браузеров, первым то, что впереди. `true`: видны не все.
pub(super) fn browsers<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
) -> (Vec<WindowRef>, bool) {
    let mut missed = false;
    let front = ex.desktop.foreground().ok().flatten();
    let apps = ex.desktop.open_apps().unwrap_or_else(|_| {
        missed = true;
        Vec::new()
    });
    let mut all: Vec<WindowRef> = front.into_iter().collect();
    for app in &apps {
        match ex.desktop.find_app(app) {
            Ok(windows) => all.extend(windows),
            Err(_) => missed = true,
        }
    }
    let mut found: Vec<WindowRef> = Vec::new();
    for window in all {
        if !found.contains(&window) && is_browser(&ex.desktop, window) {
            found.push(window);
        }
    }
    missed |= found.len() > MAX_WINDOWS;
    found.truncate(MAX_WINDOWS);
    (found, missed)
}

fn read_window<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
    window: WindowRef,
) -> Strip {
    // Не видно, частное ли окно: его вкладки не читаются.
    let Some(title) = ex.desktop.window_title(window).ok().flatten() else {
        return Strip::Unread;
    };
    let buttons = || hands.find(window, &UiQuery::new("", Some(UiRole::Button)));
    let Ok(first) = buttons() else {
        return Strip::Unread;
    };
    if private_mark(&title) || first.iter().any(private_button) {
        return Strip::Private;
    }
    let front = ex.desktop.foreground().ok().flatten() == Some(window);
    let wait = if front { AWAKES_FRONT } else { AWAKES };
    let tabs = seen_soon(ex, hands, window, wait);
    // Спящий браузер сперва отвечает без кнопок, и метка частного окна приходит вместе с вкладками.
    if first.is_empty() && buttons().is_ok_and(|now| now.iter().any(private_button)) {
        return Strip::Private;
    }
    match tabs {
        Ok(tabs) if !tabs.is_empty() => {
            Strip::Tabs(tabs.iter().map(|t| t.page().to_owned()).collect())
        }
        // Открытую вкладку называет само окно, остальных не видно.
        _ => Strip::One(page_title(&title).to_owned()),
    }
}

fn report(found: &Found) -> TabList {
    let names = &found.names;
    let private = |n: &&String| private_tab(n);
    let shown: Vec<String> = names
        .iter()
        .filter(|n| !private(n))
        .map(|n| clean(n, NAME_CHARS))
        .filter(|n| !n.is_empty())
        .collect();
    let mut said = shown[..shown.len().min(MAX_NAMES)].join("; ");
    if shown.len() > MAX_NAMES {
        said = format!("{said}; и ещё {}", shown.len() - MAX_NAMES);
    }
    TabList {
        count: names.len(),
        hidden: names.iter().filter(private).count(),
        closed: found.closed,
        missed: found.missed,
        names: ForeignText::new(said),
    }
}

#[cfg(test)]
mod tests {
    use alfred_desktop::{UiElement, UiRect, UiRole};
    use alfred_domain::WindowRef;

    use super::{Found, beside, report};

    /// Соседние названы, только когда просьба может быть о них. Частное окно, видно это по заголовку или
    /// по кнопке, не названо никогда, и когда хозяин его открыл; число вкладок остаётся.
    #[test]
    fn tabs_beside_are_named_for_a_request_about_them_and_never_in_a_private_window() {
        const FRONT: &str = "Кактусы - Google Chrome";
        let at = |id: i32, name: &str, role: UiRole| {
            let mut e = UiElement::new([id].into(), name, role, true);
            e.rect = Some(UiRect {
                left: id * 100,
                top: 5,
                right: id * 100 + 100,
                bottom: 25,
            });
            e
        };
        let strip = |button: &str| {
            vec![
                at(3, "Поезда - Memory usage - 120 MB", UiRole::Tab),
                at(
                    1,
                    "Вкладка \"Кактусы\" использует 90 МБ памяти",
                    UiRole::Tab,
                ),
                at(2, "Фикусы", UiRole::Tab),
                at(9, button, UiRole::Button),
            ]
        };
        let window = WindowRef { handle: 1, pid: 1 };
        for (title, button, wish, named) in [
            (FRONT, "Меню", "закрой ту, что не про растения", true),
            (FRONT, "Меню", "Переключи на поезда", true),
            (FRONT, "Меню", "как часто поливать", false),
            (FRONT, "Инкогнито", "закрой ту, что не про растения", false),
            ("Кактусы (InPrivate)", "Меню", "закрой поезда", false),
        ] {
            let seen = beside(window, &strip(button), Some(title), wish);
            assert_eq!(seen.others, 2, "{title} {wish}");
            let names = named.then_some("вкладки рядом: Фикусы; Поезда");
            assert_eq!(seen.names.as_deref(), names, "{title} {button} {wish}");
        }
        let one = [at(1, "Кактусы", UiRole::Tab)];
        let seen = beside(window, &one, Some(FRONT), "закрой вкладку");
        assert_eq!((seen.others, seen.names), (0, None));
    }

    #[test]
    fn private_tabs_are_counted_and_not_named() {
        let all = Found {
            names: ["Дроби - Урок 5", "Входящие (3) - Почта", "WhatsApp"]
                .map(str::to_owned)
                .into(),
            ..Found::default()
        };
        let list = report(&all);
        assert_eq!((list.count, list.hidden), (3, 2));
        assert_eq!(list.names.expose(), "Дроби - Урок 5");
    }
}
