//! Что мозг узнаёт о шаге в своём браузере, кроме «вышло»: вся выдача, где теперь вкладка, из чего
//! выбирать после промаха. Всё это чужие слова. Личные страницы не называются и не читаются.

use std::fmt::Write as _;
use std::time::Duration;

use alfred_app_maps::private_path;
use alfred_domain::{ActionRequest, Origin};
use alfred_web::{ForeignText, SerpItem};

use crate::screen::page::private_site;
use crate::services::answer::{ANSWER_CHARS, within};
use crate::services::{ActiveTab, Detail, HandsError, WebHands};
use crate::{Clock, Executor, IntentLog};

/// Столько после нажатия ждём, что вкладка уйдёт на другую страницу.
const TURN_WAIT: Duration = Duration::from_millis(600);
/// Шаг этого ожидания.
const TURN_STEP: Duration = Duration::from_millis(50);
/// Длиннее заголовок вкладки мозгу не нужен.
const TITLE_CHARS: usize = 120;

/// Сколько знаков мозгу уходит на сам список, когда есть и текст страницы.
const LIST_CHARS: usize = 900;
/// По стольким знакам первого заголовка ищется начало результатов в тексте.
const TITLE_START: usize = 20;
/// Сколько результатов называем вслух.
const SPOKEN_RESULTS: usize = 3;
/// Сколько символов заголовка называем вслух.
const SPOKEN_TITLE: usize = 70;

/// «1) заголовок, хост. 2) …»: первые результаты для голоса.
fn spoken(items: &[alfred_web::SerpItem]) -> ForeignText {
    let mut out = String::new();
    for (i, it) in items.iter().take(SPOKEN_RESULTS).enumerate() {
        if i > 0 {
            out.push(' ');
        }
        let title: String = it.title.expose().chars().take(SPOKEN_TITLE).collect();
        let _ = write!(
            out,
            "{}) {}, {}.",
            i + 1,
            title.trim_end_matches(['.', '…']),
            it.host.expose()
        );
    }
    ForeignText::new(out)
}

/// Выдача: вслух первые три, мозгу вся и `text`, слова самой страницы: в них описания.
pub(crate) fn results(items: &[SerpItem], text: &str) -> ForeignText {
    // Место для «; ещё NN».
    let room = if text.is_empty() {
        ANSWER_CHARS - 20
    } else {
        LIST_CHARS
    };
    let (mut out, mut length) = (String::new(), 0);
    for (i, it) in items.iter().enumerate() {
        let mut line = format!("{}) {}, {}", i + 1, it.title.expose(), it.host.expose());
        if !it.snippet.is_empty() {
            let _ = write!(line, ": {}", it.snippet.expose());
        }
        line.push('\n');
        length += line.chars().count();
        if length > room {
            let _ = write!(out, "ещё {}", items.len() - i);
            break;
        }
        out.push_str(&line);
    }
    // До первого заголовка на странице стоят меню и имя хозяина.
    let first = items.first().map_or("", |i| i.title.expose());
    let first: String = first.chars().take(TITLE_START).collect();
    if let Some(at) = text.find(&first) {
        let flat = text[at..].split_whitespace().collect::<Vec<_>>().join(" ");
        let _ = write!(out, "\nна странице: {flat}");
    }
    spoken(items).with_full(within(out.trim_end()))
}

/// Вкладка Альфреда, если о ней можно говорить.
fn open_tab(w: &dyn WebHands) -> Option<ActiveTab> {
    w.active_tab()
        .filter(|t| !private_site(&t.url, &t.title) && !private_path(&t.url))
}

/// Заголовок и адрес. После «?» и «#» бывают личные метки, они остаются здесь.
fn named(tab: &ActiveTab) -> String {
    let title: String = tab.title.chars().take(TITLE_CHARS).collect();
    let address = tab.url.split(['?', '#']).next().unwrap_or_default();
    format!("«{}», {address}", title.trim())
}

/// Ответ о шаге читает только мозг: по прямой просьбе хозяина браузер лишний раз не спрашиваем.
const fn for_brain(req: &ActionRequest) -> bool {
    matches!(req.origin, Origin::Model { .. })
}

/// Где вкладка стоит после шага.
pub(super) fn stand<D, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    w: &dyn WebHands,
) {
    if for_brain(req)
        && let Some(tab) = open_tab(w)
    {
        let told = format!("вкладка теперь: {}", named(&tab));
        ex.put_detail(Detail::Aside(ForeignText::new(within(&told))));
    }
}

/// Нажать и сказать мозгу, сменилась ли страница. Переход начинается не сразу, поэтому недолго ждём.
pub(super) fn stand_after<D, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    w: &dyn WebHands,
    press: impl FnOnce() -> Result<(), HandsError>,
) -> Result<(), HandsError> {
    let at = || w.active_tab().map(|t| (t.url, t.title));
    let before = for_brain(req).then(at).flatten();
    press()?;
    if before.is_none() {
        return Ok(());
    }
    let until = ex.clock.now().saturating_add(TURN_WAIT);
    while ex.clock.now() < until {
        if at().is_some_and(|now| before.as_ref() != Some(&now)) {
            stand(ex, req, w);
            return Ok(());
        }
        ex.clock.sleep(TURN_STEP);
    }
    if let Some(tab) = open_tab(w) {
        let told = format!("адрес и заголовок вкладки прежние: {}", named(&tab));
        ex.put_detail(Detail::Aside(ForeignText::new(within(&told))));
    }
    Ok(())
}

/// Промах по подписи: что подходит под неё, а если ничего, что на странице вообще нажимается.
pub(super) fn choices<D, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    w: &dyn WebHands,
    text: &str,
) {
    if open_tab(w).is_none() {
        return;
    }
    let Ok(seen) = w.pressable(text) else {
        return;
    };
    // Пока читали, вкладка могла уйти на личную страницу.
    if seen.names.is_empty() || open_tab(w).is_none() {
        return;
    }
    let mut told = String::from(if seen.found {
        "подходят: "
    } else {
        "такой подписи нет, нажимается: "
    });
    for (i, name) in seen.names.iter().enumerate() {
        let _ = write!(told, "{}{}", if i > 0 { "; " } else { "" }, name.expose());
    }
    if seen.total > seen.names.len() {
        let _ = write!(told, "; ещё {}", seen.total - seen.names.len());
    }
    ex.put_detail(Detail::Aside(ForeignText::new(within(&told))));
}

/// Названного поля в форме нет: какие в ней есть.
pub(super) fn fields_there<D, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    w: &dyn WebHands,
    why: &HandsError,
) {
    if *why != HandsError::NotFound || !for_brain(req) || open_tab(w).is_none() {
        return;
    }
    let names = w.form_fields();
    // Пока читали, вкладка могла уйти на личную страницу.
    if names.is_empty() || open_tab(w).is_none() {
        return;
    }
    let names: Vec<&str> = names.iter().map(ForeignText::expose).collect();
    let told = format!("на открытой странице поля: {}", names.join("; "));
    ex.put_detail(Detail::Aside(ForeignText::new(within(&told))));
}
