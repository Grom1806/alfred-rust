//! Русский текст ответа по итогу действий «в мир»: сайты, файлы, память, дела.
//!
//! Имена файлов и запомненное принадлежат хозяину и могут звучать в ответе (как имя кнопки
//! в «Нажал «Сохранить»»). Текст страницы чужой и сюда не попадает: ответ говорит только
//! «Прочитал страницу», а изложение отдаётся отдельно (`TurnReply::page`).

use alfred_domain::{ActionKind, ActionOutcome, Day, FailReason, Period};
use alfred_exec::{Detail, Drew, FileSeen, ForeignText};

mod ask;
mod desk;
mod each;
mod files;
mod mine;
mod packages;
mod panes;
mod web;

pub(crate) use desk::{day_words, month_name, page_name};
use desk::{draw, forget, recall, remember, remind, remind_at, system, timer, timers};
use files::{
    append_file, attached, create_folder, delete, file_op, find, folder_told, open_file, pdf,
    restore, run_file, sorted, write_file,
};
use packages::{find_installed, find_package, removing};
use panes::{own_player, own_window};
#[cfg(test)]
use web::tabs;
use web::{
    click, find_on_page, open_result, open_site, read_page, search, simple_web, site_app, tab,
    use_browser,
};

pub(crate) use ask::ask;
pub(crate) use files::{file_of, largest, weight_in};
pub(crate) use mine::{form_told, named};

/// Правильная форма слова после числа: 1 файл, 2 файла, 5 файлов.
pub(crate) const fn plural(
    n: usize,
    one: &'static str,
    few: &'static str,
    many: &'static str,
) -> &'static str {
    let (tens, units) = (n % 100 / 10, n % 10);
    if tens == 1 {
        many
    } else {
        match units {
            1 => one,
            2..=4 => few,
            _ => many,
        }
    }
}

/// Срок словами для ответа, теми же единицами, что и говорят: «10 минут», «90 секунд», «3 минуты 30 секунд»,
/// «2 часа 15 минут».
pub(crate) fn span(secs: u32) -> String {
    const MINUTE: u32 = 60;
    const HOUR: u32 = 60 * MINUTE;
    let unit = match secs {
        _ if secs == HOUR || secs >= 2 * HOUR => HOUR,
        _ if secs == MINUTE || secs >= 2 * MINUTE => MINUTE,
        _ => 1,
    };
    let (n, rest) = (secs / unit, secs % unit);
    let word = match unit {
        HOUR => plural(n as usize, "час", "часа", "часов"),
        MINUTE => plural(n as usize, "минуту", "минуты", "минут"),
        _ => plural(n as usize, "секунду", "секунды", "секунд"),
    };
    match (n, rest) {
        (1, 0) => word.to_owned(),
        (_, 0) => format!("{n} {word}"),
        _ => format!("{n} {word} {}", span(rest)),
    }
}

/// Остаток срока для слуха и глаз: «12 минут», «2 часа 5 минут». Секунды называем только в
/// последнюю минуту: «760 секунд» на слух не время.
pub(crate) fn left(secs: u32) -> String {
    if secs < 60 {
        return span(secs);
    }
    let minutes = secs.saturating_add(30) / 60;
    let (hours, rest) = (minutes / 60, minutes % 60);
    match (hours, rest) {
        (0, _) | (_, 0) => span(minutes * 60),
        _ => format!("{} {}", span(hours * 3600), span(rest * 60)),
    }
}

/// Служба не подключена: честно говорим, что умения пока нет.
fn unplugged(outcome: &ActionOutcome) -> bool {
    matches!(
        outcome,
        ActionOutcome::Failed(FailReason::LaunchFailed { detail }) if detail.ends_with("не подключены")
    )
}

const NOT_PLUGGED: &str = "Это пока не подключено.";

/// Общее для всех: отмена, неопределённость, служба не подключена. `None` — итог особый.
pub(crate) fn common(outcome: &ActionOutcome, what: &str) -> Option<String> {
    Some(match outcome {
        ActionOutcome::Cancelled { .. } => "Остановил.".to_owned(),
        ActionOutcome::Unknown => format!("Не уверен, {what}: проверить не удалось."),
        o if unplugged(o) => NOT_PLUGGED.to_owned(),
        ActionOutcome::Failed(FailReason::LaunchFailed { detail })
            if detail == alfred_exec::STILL_LOOKING =>
        {
            "Ещё просматриваю диск. Повторите через полминуты.".to_owned()
        }
        _ => return None,
    })
}

fn file_name(detail: Option<&Detail>) -> &str {
    match detail {
        Some(Detail::File(name) | Detail::Opened(name, _) | Detail::Wrote { name, .. }) => name,
        _ => "",
    }
}

/// Названного нет; похожее на него называется, а выбирает хозяин.
fn absent(what: &str, detail: Option<&Detail>) -> String {
    match detail {
        Some(Detail::Near(near)) if near.alike && !near.files.is_empty() => {
            let first: Vec<String> = near.files.iter().take(3).map(FileSeen::spoken).collect();
            format!("{what} Похожие: {}.", first.join(", "))
        }
        _ => what.to_owned(),
    }
}

/// Выбор за хозяином: первые имена с папками, чтобы было из чего выбирать.
fn several(candidates: usize, detail: Option<&Detail>) -> String {
    let Some(Detail::Found(found)) = detail else {
        return format!("Подходит несколько ({candidates}). Назовите точнее.");
    };
    let first: Vec<String> = found.files.iter().take(3).map(FileSeen::spoken).collect();
    let more = if found.total > first.len() {
        " и другие"
    } else {
        ""
    };
    let first = first.join(", ");
    format!(
        "Подходит несколько ({}): {first}{more}. Назовите точнее.",
        found.total
    )
}

/// Ответ на действие «в мир». `None` — действие не из них.
pub(crate) fn text(
    outcome: &ActionOutcome,
    kind: &ActionKind,
    detail: Option<&Detail>,
) -> Option<String> {
    Some(match kind {
        ActionKind::OpenSite { .. } => open_site(outcome, detail),
        ActionKind::WebSearch { engine, .. } => search(outcome, *engine, detail),
        ActionKind::OpenResult { pick } => open_result(outcome, pick, detail),
        ActionKind::ReadPage => read_page(outcome),
        ActionKind::WebBack => simple_web(outcome, "Вернулся назад.", "вернулся ли назад"),
        ActionKind::WebScroll { .. } => match outcome {
            ActionOutcome::AlreadyDone { .. } => "Дальше листать некуда.".to_owned(),
            _ => simple_web(outcome, "Пролистал.", "пролистал ли"),
        },
        ActionKind::ClickText { text } => click(outcome, text.as_str()),
        ActionKind::UseBrowser { browser } => use_browser(outcome, *browser),
        ActionKind::WebTab { op } => tab(outcome, op, detail),
        ActionKind::FindOnPage { text } => find_on_page(outcome, text.as_str()),
        ActionKind::WebApp { op } => match detail {
            _ if matches!(**op, alfred_domain::WebAppOp::Attach { .. }) => {
                attached(outcome, detail)
            }
            Some(Detail::Fact(fact)) if outcome.is_success() => fact.said.to_string(),
            _ => site_app(outcome, op),
        },
        ActionKind::FindFile { .. } => find(outcome, detail),
        ActionKind::OpenFile { folder, .. } => open_file(outcome, *folder, detail),
        ActionKind::CopyFile { .. } => file_op(outcome, "Скопировал", "скопировать", detail),
        ActionKind::MoveFile { .. } => file_op(outcome, "Перенёс", "перенести", detail),
        ActionKind::RenameFile { .. } => file_op(outcome, "Переименовал", "переименовать", detail),
        ActionKind::DeleteFile { .. } => delete(outcome, detail),
        ActionKind::RunFile { .. } => run_file(outcome, detail),
        ActionKind::FindPackage { .. } => find_package(outcome, detail),
        ActionKind::FindInstalled { .. } => find_installed(outcome, detail),
        ActionKind::RemovePackage { pack } => removing(outcome, pack.name.as_str()),
        ActionKind::InstallPackage { pack, .. } => match common(outcome, "началась ли установка")
        {
            Some(said) => said,
            None if outcome.is_success() => format!(
                "Ставлю {}. Если Windows спросит разрешение, ответьте сами. Скажу, когда закончу.",
                pack.name.as_str()
            ),
            None => "Установка не началась.".to_owned(),
        },
        ActionKind::RestoreFile { .. } => restore(outcome, detail),
        ActionKind::CreateFolder { .. } => create_folder(outcome, detail),
        ActionKind::SortFiles { .. } => sorted(outcome, detail),
        ActionKind::EachFile { rule } => each::each(outcome, &rule.work, detail),
        ActionKind::AskFolder { ask, .. } => folder_told(outcome, *ask, detail),
        ActionKind::WriteFile { file } if file.appends() => {
            append_file(outcome, detail, file.on_top())
        }
        ActionKind::WriteFile { .. } => write_file(outcome, detail),
        ActionKind::Pdf { op } => pdf(outcome, op, detail),
        ActionKind::Remember { .. } => remember(outcome, detail),
        ActionKind::Recall { .. } => recall(outcome, detail),
        ActionKind::Forget { .. } => forget(outcome, detail),
        ActionKind::Remind { after_secs, .. } => remind(outcome, *after_secs),
        ActionKind::RemindAt { minute, .. } => remind_at(outcome, *minute, detail),
        ActionKind::Timer { secs } => timer(outcome, *secs),
        ActionKind::Timers { op } => timers(outcome, *op, detail),
        ActionKind::Wait { op } => crate::reply_wait::text(outcome, op, detail),
        ActionKind::System { op } => system(outcome, *op, detail),
        ActionKind::Draw { .. } => draw(outcome, detail),
        ActionKind::OwnPlayer { op } => own_player(outcome, op, detail),
        ActionKind::OwnWindow { op } => own_window(outcome, op, detail),
        _ => return None,
    })
}

/// Чужой текст подробности: его слышит только хозяин.
pub(crate) fn foreign(detail: Detail) -> Option<ForeignText> {
    match detail {
        Detail::Page(page)
        | Detail::Results(page)
        | Detail::Drawn(Drew::Told { text: page, .. }) => Some(page),
        Detail::Drawn(Drew::Reread(_, now)) => now.answer,
        Detail::TabList(list) => Some(list.names).filter(|n| !n.is_empty()),
        Detail::Folder(told) if told.largest > 0 => Some(ForeignText::new(largest(&told))),
        Detail::Folder(told) => Some(told.names).filter(|n| !n.is_empty()),
        Detail::Each(told) => Some(told.names).filter(|n| !n.is_empty()),
        _ => None,
    }
}

/// Чужой текст подробности прозвучит вместо прежнего; своего нет, остаётся прежний.
pub(crate) fn hear(detail: Detail, page: &mut Option<ForeignText>) {
    if let Some(text) = foreign(detail) {
        *page = Some(text);
    }
}

/// Срок словами: «Сегодня», «За 3 дня», «С 30 ноября по 5 декабря».
pub(crate) fn period(p: Period) -> String {
    const MONTHS: [&str; 12] = [
        "января",
        "февраля",
        "марта",
        "апреля",
        "мая",
        "июня",
        "июля",
        "августа",
        "сентября",
        "октября",
        "ноября",
        "декабря",
    ];
    let day = |d: Day| {
        let month = usize::from(d.month).checked_sub(1);
        let month = month.and_then(|m| MONTHS.get(m)).unwrap_or(&"");
        format!("{} {month}", d.day)
    };
    match p {
        Period::Today => "Сегодня".to_owned(),
        Period::Yesterday => "Вчера".to_owned(),
        Period::LastDays(7) => "За неделю".to_owned(),
        Period::LastDays(30) => "За месяц".to_owned(),
        Period::LastDays(n) => format!("За {n} {}", plural(n.into(), "день", "дня", "дней")),
        Period::Ever => "Всего".to_owned(),
        Period::Between(from, to) if from == to => day(from),
        Period::Between(from, to) => format!("С {} по {}", day(from), day(to)),
    }
}

#[cfg(test)]
mod tests;
