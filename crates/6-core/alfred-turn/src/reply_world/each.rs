//! Ответ о большом деле: сколько было, сколько сделано, один пример и чем вернуть. Два файла в одну
//! папку это дело маленькое, и ответ о нём короткий: пока голос его договаривает, ждёт итог.

use std::fmt::Write as _;

use alfred_domain::{ActionOutcome, BinSet, EachWork, FailReason};
use alfred_exec::{Detail, EachTold, EachVerb, weight};

use super::files::{file_of, why};
use super::{common, plural};

/// С такого числа файлов хозяин слышит, чем вернуть: глазами он за всеми не уследил.
const MANY: usize = 10;

pub(super) fn each(outcome: &ActionOutcome, work: &EachWork, detail: Option<&Detail>) -> String {
    if let Some(Detail::Each(told)) = detail
        && (outcome.is_success() || matches!(outcome, ActionOutcome::Cancelled { .. }))
    {
        return said(told, work);
    }
    if let Some(t) = common(outcome, "всё ли сделано") {
        return t;
    }
    match outcome {
        ActionOutcome::Failed(FailReason::NotFound) => "Не нашёл такой папки.".to_owned(),
        ActionOutcome::Ambiguous { .. } => {
            "Таких папок несколько. Скажите, какую взять.".to_owned()
        }
        o => why(o).map_or_else(
            || "Не удалось, файлы не тронул.".to_owned(),
            |w| format!("Не сделал: {w}."),
        ),
    }
}

fn files(n: usize) -> String {
    format!("{n} {}", plural(n, "файл", "файла", "файлов"))
}

/// Вопрос перед Корзиной. Имена звучат следом: они чужой текст, в вопросе и в истории их нет.
pub(super) fn to_bin(set: BinSet) -> String {
    let them = if set.files == 1 { "его" } else { "их" };
    let (found, weight) = (files(set.files), weight(set.bytes));
    format!("Нашёл {found}, {weight}. Убрать {them} в Корзину? Скажите «да».")
}

/// Папка, в которую ушло всё. `None`: у файлов они разные, и понятнее назвать пример.
fn one_folder(work: &EachWork) -> Option<&str> {
    let (EachWork::Move(to) | EachWork::Copy(to)) = work else {
        return None;
    };
    let to = to.as_str().trim_end_matches(['\\', '/']);
    let name = file_of(to).trim();
    (!to.contains('{') && !name.is_empty()).then_some(name)
}

fn said(told: &EachTold, work: &EachWork) -> String {
    if let Some(set) = told.waits {
        return to_bin(set);
    }
    let missed = told.missed();
    if told.done == 0 {
        let why = if missed.is_empty() {
            "всё уже так и есть".to_owned()
        } else {
            missed
        };
        let head = if told.stopped {
            "Остановил, ничего не тронул"
        } else {
            "Ничего не изменил"
        };
        return format!("{head}: {why}.");
    }
    let done = files(told.done);
    let mut out = if told.stopped {
        "Остановил. ".to_owned()
    } else {
        String::new()
    };
    let head = match (told.verb, &told.table) {
        (EachVerb::Moved, _) => format!("Разложил {done}"),
        (EachVerb::Copied, _) => format!("Скопировал {done}"),
        (EachVerb::Renamed, _) => format!("Переименовал {done}"),
        (EachVerb::Binned, _) => format!("Убрал в Корзину {done}"),
        (EachVerb::Tabled, name) => {
            let from = plural(told.done, "документа", "документов", "документов");
            let name = name.as_deref().unwrap_or_default();
            format!("Собрал таблицу «{name}» из {} {from}", told.done)
        }
    };
    out.push_str(&head);
    if let Some(folder) = one_folder(work) {
        let _ = write!(out, " в «{folder}»");
    } else if let Some((was, now)) = &told.example {
        let _ = write!(out, ", например «{was}» теперь «{now}»");
    }
    out.push('.');
    if told.ready > 0 {
        let _ = write!(out, " Ещё {} уже были как надо.", told.ready);
    }
    if told.twins > 0 {
        let _ = write!(out, " Имя было занято у {}, добавил номер.", told.twins);
    }
    if !missed.is_empty() {
        let _ = write!(out, " Из {}: {missed}.", files(told.total));
    }
    if told.stopped || told.done >= MANY {
        out.push_str(" Вернуть всё: «верни как было».");
    }
    out
}
