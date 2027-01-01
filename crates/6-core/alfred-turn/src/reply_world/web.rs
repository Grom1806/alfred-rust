//! Ответы о сайтах и браузере.

use std::fmt::Write as _;

use super::{common, plural};
use alfred_domain::{
    ActionOutcome, FailReason, Proof, ResultPick, TableOp, WebAppOp, WebBrowser, WebEngine,
    WebTabOp,
};
use alfred_exec::{Detail, TabList, TabsReport};

/// Открытый ролик: пошёл или почему стоит. Причина своя, слов страницы в ней нет.
fn video(outcome: &ActionOutcome, detail: Option<&Detail>) -> Option<String> {
    match outcome {
        ActionOutcome::Failed(FailReason::LaunchFailed { detail })
            if detail.starts_with("ролик") =>
        {
            Some(format!("Р{}.", detail.strip_prefix('р')?))
        }
        o if o.is_success() && matches!(detail, Some(Detail::VideoPlays)) => {
            Some("Включил.".to_owned())
        }
        o if o.is_success() && matches!(detail, Some(Detail::VideoUnseen)) => {
            Some("Ролик открыл, но не вижу, играет ли он.".to_owned())
        }
        _ => None,
    }
}

pub(super) fn open_site(outcome: &ActionOutcome, detail: Option<&Detail>) -> String {
    if let Some(t) = video(outcome, detail) {
        return t;
    }
    if let Some(t) = common(outcome, "открылся ли сайт") {
        return t;
    }
    match outcome {
        ActionOutcome::Done { evidence } if evidence.proof == Proof::Dispatched => {
            "Открываю.".to_owned()
        }
        ActionOutcome::Done { .. } => "Открыл.".to_owned(),
        ActionOutcome::AlreadyDone { .. } => "Уже открыто.".to_owned(),
        _ => "Не удалось открыть сайт.".to_owned(),
    }
}

pub(super) fn search(
    outcome: &ActionOutcome,
    engine: WebEngine,
    detail: Option<&Detail>,
) -> String {
    if let Some(t) = common(outcome, "открылся ли поиск") {
        return t;
    }
    match outcome {
        // Варианты хозяину озвучивает чужой текст отдельным каналом (`TurnReply::page`).
        ActionOutcome::Done { .. } | ActionOutcome::AlreadyDone { .. }
            if matches!(detail, Some(Detail::Results(_))) =>
        {
            "Нашёл:".to_owned()
        }
        ActionOutcome::Done { .. } | ActionOutcome::AlreadyDone { .. } => {
            format!("Ищу {}.", engine.locative())
        }
        _ => "Не удалось открыть поиск.".to_owned(),
    }
}

pub(super) fn open_result(
    outcome: &ActionOutcome,
    pick: &ResultPick,
    detail: Option<&Detail>,
) -> String {
    if let Some(t) = video(outcome, detail) {
        return t;
    }
    if let Some(t) = common(outcome, "открылась ли страница") {
        return t;
    }
    match (outcome, pick) {
        (ActionOutcome::Done { evidence }, _) if evidence.proof == Proof::Dispatched => {
            "Открываю.".to_owned()
        }
        (ActionOutcome::Done { .. }, _) => "Открыл.".to_owned(),
        (ActionOutcome::AlreadyDone { .. }, _) => "Уже открыто.".to_owned(),
        (ActionOutcome::Failed(FailReason::NotFound), ResultPick::Visited(_)) => {
            "Не помню такой страницы.".to_owned()
        }
        (ActionOutcome::Failed(FailReason::NotFound), _) => {
            "Не вижу такого результата на странице.".to_owned()
        }
        _ => "Не удалось открыть результат.".to_owned(),
    }
}

pub(super) fn read_page(outcome: &ActionOutcome) -> String {
    if let Some(t) = common(outcome, "прочиталась ли страница") {
        return t;
    }
    match outcome {
        ActionOutcome::Done { .. } | ActionOutcome::AlreadyDone { .. } => {
            "Прочитал страницу.".to_owned()
        }
        ActionOutcome::Failed(FailReason::NotFound) => "Не вижу открытой страницы.".to_owned(),
        // Причина своя, короткая: слов страницы в ней нет.
        ActionOutcome::Failed(FailReason::LaunchFailed { detail }) if !detail.is_empty() => {
            format!("Не прочитал: {detail}.")
        }
        _ => "Не удалось прочитать страницу.".to_owned(),
    }
}

pub(super) fn simple_web(outcome: &ActionOutcome, done: &str, what: &str) -> String {
    if let Some(t) = common(outcome, what) {
        return t;
    }
    match outcome {
        ActionOutcome::Done { .. } | ActionOutcome::AlreadyDone { .. } => done.to_owned(),
        ActionOutcome::Failed(FailReason::NotFound) => "Нет открытой страницы.".to_owned(),
        // Причина своя, короткая: слов страницы в ней нет.
        ActionOutcome::Failed(FailReason::LaunchFailed { detail }) if !detail.is_empty() => {
            format!("Не получилось: {detail}.")
        }
        _ => "Не получилось.".to_owned(),
    }
}

pub(super) fn click(outcome: &ActionOutcome, target: &str) -> String {
    if let Some(t) = common(outcome, "нажалось ли") {
        return t;
    }
    match outcome {
        ActionOutcome::Done { .. } => format!("Нажал «{target}»."),
        ActionOutcome::Ambiguous { .. } => format!("Нашёл несколько «{target}». Какую?"),
        ActionOutcome::Failed(FailReason::NotFound) => format!("Не вижу «{target}» на странице."),
        _ => format!("Не удалось нажать «{target}»."),
    }
}

pub(super) fn use_browser(outcome: &ActionOutcome, browser: WebBrowser) -> String {
    if let Some(t) = common(outcome, "переключился ли браузер") {
        return t;
    }
    match outcome {
        ActionOutcome::Done { .. } | ActionOutcome::AlreadyDone { .. } => {
            format!("Работаю {}.", browser.locative())
        }
        ActionOutcome::Failed(FailReason::LaunchFailed { .. }) => {
            format!("Не вижу браузера {}.", browser.locative())
        }
        _ => "Не получилось.".to_owned(),
    }
}

/// Сайт в новом окне: страницу мы не видим, поэтому «открываю».
fn window(outcome: &ActionOutcome) -> String {
    match outcome {
        ActionOutcome::Done { .. } => "Открываю.",
        _ => "Не смог открыть новое окно, поэтому сайт не открывал.",
    }
    .to_owned()
}

/// Итог просьбы о многих вкладках: числа, без названий.
pub(super) fn tabs(op: &WebTabOp, report: TabsReport) -> String {
    let some = |n| format!("{n} {}", plural(n, "вкладку", "вкладки", "вкладок"));
    match (op, report.count, report.pinned) {
        (WebTabOp::Reopen, 0, _) if report.window => "Вернул закрытое окно браузера.".to_owned(),
        (WebTabOp::Reopen, n, _) if report.window => {
            format!("Вернул {} и закрытое окно браузера.", some(n))
        }
        (WebTabOp::Reopen, n, _) => format!("Вернул {}.", some(n)),
        (_, 0, 0) => "Других вкладок там нет.".to_owned(),
        (_, 0, _) => "Там только закреплённые вкладки, их не закрываю.".to_owned(),
        (_, n, _) if report.blind => {
            format!("Закрыл {}. Одно окно браузера прочитать не смог.", some(n))
        }
        (_, n, 0) => format!("Закрыл {}.", some(n)),
        (_, n, _) => format!("Закрыл {}, закреплённые оставил.", some(n)),
    }
}

/// Сколько вкладок открыто. Сами названия звучат отдельно, как чужой текст.
fn tab_list(list: &TabList) -> String {
    let n = list.count;
    let opened = if list.missed {
        "Вижу"
    } else if n % 10 == 1 && n % 100 != 11 {
        "Открыта"
    } else {
        "Открыто"
    };
    let mut said = format!(
        "{opened} {n} {}",
        plural(
            n,
            if list.missed {
                "вкладку"
            } else {
                "вкладка"
            },
            "вкладки",
            "вкладок"
        )
    );
    if list.hidden > 0 {
        let _ = write!(said, ", личных {}, их не называю", list.hidden);
    }
    said.push('.');
    if list.closed {
        said.push_str(" Частное окно не читал.");
    }
    if list.missed {
        said.push_str(" Остальное прочитать не смог.");
    }
    said
}

pub(super) fn tab(outcome: &ActionOutcome, op: &WebTabOp, detail: Option<&Detail>) -> String {
    if let Some(t) = common(outcome, "получилось ли с вкладкой") {
        return t;
    }
    match (outcome, op) {
        (
            ActionOutcome::Done { .. },
            WebTabOp::CloseMany(_) | WebTabOp::CloseAll(_) | WebTabOp::Reopen,
        ) => {
            let report = match detail {
                Some(Detail::Tabs(r)) => *r,
                _ => TabsReport::default(),
            };
            tabs(op, report)
        }
        (ActionOutcome::Done { .. }, WebTabOp::List) => match detail {
            Some(Detail::TabList(l)) => tab_list(l),
            _ => "Открытых вкладок не вижу.".to_owned(),
        },
        (ActionOutcome::Done { .. }, WebTabOp::Swap) => "Закрыл эту и вернул прошлую.".to_owned(),
        // Что успели и почему остановились, исполнитель уже сказал целой фразой.
        (
            ActionOutcome::Failed(FailReason::LaunchFailed { detail }),
            WebTabOp::CloseMany(_)
            | WebTabOp::CloseAll(_)
            | WebTabOp::Reopen
            | WebTabOp::Swap
            | WebTabOp::Close
            | WebTabOp::CloseSite(_)
            | WebTabOp::Switch(_)
            | WebTabOp::New
            | WebTabOp::List,
        ) if detail.ends_with('.') => detail.clone(),
        (ActionOutcome::Done { .. }, WebTabOp::Switch(_))
            if let Some(Detail::Tabs(r)) = detail
                && r.count > 1 =>
        {
            format!(
                "Подходят {}, открыл одну. Повторите, и открою следующую.",
                r.count
            )
        }
        (_, WebTabOp::OpenIn { .. }) => window(outcome),
        (ActionOutcome::Done { .. }, WebTabOp::Switch(_)) => "Переключился.".to_owned(),
        (ActionOutcome::Done { .. }, WebTabOp::Close | WebTabOp::CloseSite(_)) => {
            "Закрыл вкладку.".to_owned()
        }
        (ActionOutcome::Done { .. }, WebTabOp::New) => "Открыл новую вкладку.".to_owned(),
        (ActionOutcome::Ambiguous { candidates }, WebTabOp::CloseSite(_)) => {
            format!("Таких вкладок {candidates}. Откройте нужную и скажите «закрой вкладку».")
        }
        (ActionOutcome::Ambiguous { .. }, _) => "Подходит несколько вкладок. Какую?".to_owned(),
        (
            ActionOutcome::Failed(FailReason::NotFound),
            WebTabOp::Switch(_) | WebTabOp::CloseSite(_) | WebTabOp::CloseAll(_),
        ) => match detail {
            Some(Detail::Tabs(r)) if r.blind => {
                "Такой вкладки не вижу, но в одном из окон браузера видны не все.".to_owned()
            }
            _ => "Такой вкладки не вижу.".to_owned(),
        },
        (ActionOutcome::Failed(FailReason::NotFound), _) => "Нет открытой страницы.".to_owned(),
        (ActionOutcome::Failed(FailReason::LaunchFailed { detail }), WebTabOp::Close)
            if detail.contains("последнюю") =>
        {
            "Последнюю вкладку не закрываю.".to_owned()
        }
        (ActionOutcome::Failed(FailReason::LaunchFailed { detail }), WebTabOp::Close)
            if !detail.is_empty() =>
        {
            format!("Не получилось: {detail}.")
        }
        _ => "Не получилось.".to_owned(),
    }
}

pub(super) fn find_on_page(outcome: &ActionOutcome, text: &str) -> String {
    if let Some(t) = common(outcome, "нашлось ли на странице") {
        return t;
    }
    match outcome {
        ActionOutcome::Done { .. } => format!("Нашёл «{text}» на странице."),
        ActionOutcome::Failed(FailReason::NotFound) => format!("Не вижу «{text}» на странице."),
        // Причина своя, короткая: слов страницы в ней нет.
        ActionOutcome::Failed(FailReason::LaunchFailed { detail }) if !detail.is_empty() => {
            format!("Не получилось: {detail}.")
        }
        _ => "Не получилось.".to_owned(),
    }
}

/// Работа на сайте-админке. Слов сайта здесь нет: причина отказа своя и короткая.
pub(super) fn site_app(outcome: &ActionOutcome, op: &WebAppOp) -> String {
    if let Some(t) = common(outcome, "получилось ли на сайте") {
        return t;
    }
    match (outcome, op) {
        (
            ActionOutcome::Done { .. } | ActionOutcome::AlreadyDone { .. },
            WebAppOp::Learn { .. },
        ) => "Изучил сайт.".to_owned(),
        (
            ActionOutcome::Done { .. } | ActionOutcome::AlreadyDone { .. },
            WebAppOp::Form { save, .. },
        ) => {
            if *save {
                "Заполнил и сохранил.".to_owned()
            } else {
                "Заполнил, не сохранял.".to_owned()
            }
        }
        (ActionOutcome::Done { .. } | ActionOutcome::AlreadyDone { .. }, WebAppOp::Table(t)) => {
            match t {
                TableOp::Find(_) => "Нашёл в таблице.".to_owned(),
                TableOp::Open(_) => "Открыл строку.".to_owned(),
                TableOp::Sort(_) => "Отсортировал.".to_owned(),
            }
        }
        (ActionOutcome::Done { .. } | ActionOutcome::AlreadyDone { .. }, WebAppOp::Walk(_)) => {
            "Открыл страницу.".to_owned()
        }
        (ActionOutcome::Failed(FailReason::NotFound), WebAppOp::Walk(_)) => {
            "Не нашёл такого на странице.".to_owned()
        }
        (ActionOutcome::Ambiguous { .. }, WebAppOp::Table(_)) => {
            "Подходит несколько строк. Назовите точнее.".to_owned()
        }
        (ActionOutcome::Failed(FailReason::NotFound), WebAppOp::Table(_)) => {
            "Не нашёл такой строки или столбца в таблице.".to_owned()
        }
        // Сам ответ чужой и звучит отдельно.
        (ActionOutcome::Done { .. } | ActionOutcome::AlreadyDone { .. }, WebAppOp::Lookup(_)) => {
            String::new()
        }
        (ActionOutcome::Cancelled { .. }, WebAppOp::Lookup(_)) => "Остановил.".to_owned(),
        (_, WebAppOp::Lookup(_)) => "Ответа в интернете не нашёл.".to_owned(),
        (ActionOutcome::Failed(FailReason::NotFound), _) => {
            "Не нашёл такой страницы или поля. Сайт я ещё не изучил? Скажите «изучи этот сайт»."
                .to_owned()
        }
        (ActionOutcome::Failed(FailReason::LaunchFailed { detail }), _) => {
            format!("Не вышло: {detail}.")
        }
        _ => "Не получилось на сайте.".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::{TabList, tab_list};

    #[test]
    fn unread_windows_are_told() {
        let mut list = TabList {
            count: 5,
            closed: true,
            ..TabList::default()
        };
        assert_eq!(tab_list(&list), "Открыто 5 вкладок. Частное окно не читал.");
        list.closed = false;
        list.missed = true;
        assert_eq!(
            tab_list(&list),
            "Вижу 5 вкладок. Остальное прочитать не смог."
        );
    }
}
