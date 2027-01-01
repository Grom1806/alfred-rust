//! Что мозгу сказать о документе после дела: что в нём стало, что не вышло и почему, а при
//! неудаче из чего выбирать. Живёт в памяти одного `draw`, никуда не записывается.

use std::cell::RefCell;

use alfred_exec::{Drew, HandsError, Reread};
use alfred_office::{App, Report, SaveRequest, changed, contents};
use alfred_web::ForeignText;
use alfred_windows::OfficeFail;

/// Столько знаков отдаётся о содержимом; причины и начало ответа добавляются сверху.
pub(crate) const ROOM: usize = 1500;
/// Столько причин несделанного называется.
const REASONS: usize = 5;

/// Собранное за одно дело.
struct Seen {
    app: App,
    /// Карта, которую видел мозг макета. `None`: документ новый или дело сделано без карты.
    before: Option<String>,
    /// Документ Word после дела.
    now: Option<String>,
    /// Почему не вышли операции.
    failed: Vec<String>,
    /// Ответ на вопрос хозяина, присланный вместе с правками, и лист, о котором он.
    answer: Option<(String, Option<u64>)>,
    /// Просьба сохранить файл, присланная вместе с правками.
    save: Option<SaveRequest>,
    /// Что вышло с файлом, строкой для мозга.
    file: Option<String>,
}

thread_local! {
    // Дело целиком идёт на одном потоке, от карты до итога.
    static SEEN: RefCell<Option<Seen>> = const { RefCell::new(None) };
    static READY: RefCell<Option<Reread>> = const { RefCell::new(None) };
}

/// Началось другое дело.
pub(crate) fn forget() {
    SEEN.take();
    READY.take();
}

/// Дело с документом началось; `before` — его карта.
pub(crate) fn begin(app: App, before: Option<&str>) {
    let before = before.map(str::to_owned);
    SEEN.set(Some(Seen {
        app,
        before,
        now: None,
        failed: Vec::new(),
        answer: None,
        save: None,
        file: None,
    }));
}

/// Итог операций. Заходов бывает несколько: документ важен последний.
pub(crate) fn note(result: &Result<Report, OfficeFail>) {
    SEEN.with_borrow_mut(|seen| {
        if let (Some(seen), Ok(report)) = (seen.as_mut(), result) {
            if report.now.is_some() {
                seen.now.clone_from(&report.now);
            }
            for (_, why) in &report.failed {
                if !seen.failed.contains(why) {
                    seen.failed.push(why.clone());
                }
            }
        }
    });
}

/// Мозг макета вместе с правками ответил на вопрос; `place`: лист, чью карту он видел.
pub(crate) fn answer(text: String, place: Option<u64>) {
    SEEN.with_borrow_mut(|seen| {
        if let Some(seen) = seen {
            seen.answer = Some((text, place));
        }
    });
}

/// Мозг макета вместе с правками просит сохранить файл.
pub(crate) fn save(ask: SaveRequest) {
    SEEN.with_borrow_mut(|seen| {
        if let Some(seen) = seen {
            seen.save = Some(ask);
        }
    });
}

/// Забрать эту просьбу: правка кончилась.
pub(crate) fn take_save() -> Option<SaveRequest> {
    SEEN.with_borrow_mut(|seen| seen.as_mut()?.save.take())
}

/// Что вышло с файлом: мозгу с именем, хозяину имя вслух не говорится.
pub(crate) fn file(line: String) {
    SEEN.with_borrow_mut(|seen| {
        if let Some(seen) = seen {
            seen.file = Some(line);
        }
    });
}

/// Ответ звучит, только когда правка вышла вся: он описывает документ после неё. Числа таблицы
/// считает сама таблица, уже новая.
fn answered(seen: &Seen, done: &Result<Option<Drew>, HandsError>) -> Option<String> {
    let (text, place) = seen.answer.as_ref()?;
    // Несохранённый файл ответу о документе не мешает.
    let edit = match done {
        Ok(Some(Drew::Saved { rest, .. })) => rest,
        Ok(Some(done)) => done,
        _ => return None,
    };
    if !edit.whole() {
        return None;
    }
    alfred_office::plain_answer(text).or_else(|| {
        // Лист занят: ответа нет, и мозг узнаёт об этом вместе с содержимым.
        if seen.app != App::Excel {
            return None;
        }
        alfred_windows::excel_answer(*place, text).ok()
    })
}

/// Дело кончилось: собрать ответ. Таблица перечитывается здесь, после всех проверок и правок.
pub(crate) fn end(done: &Result<Option<Drew>, HandsError>) {
    let Some(seen) = SEEN.take() else { return };
    if matches!(done, Ok(None | Some(Drew::Stopped | Drew::Told { .. }))) {
        return;
    }
    let answer = answered(&seen, done);
    let mut text = match done {
        // Слайды здесь не перечитываются.
        _ if seen.app == App::PowerPoint => None,
        Ok(Some(done)) => Some(made(&seen, done)),
        _ => failed(&seen),
    };
    if seen.answer.is_some() && answer.is_none() {
        let text = text.get_or_insert_default();
        text.insert_str(0, "на вопрос хозяина ответа ещё нет\n");
    }
    if let Some(file) = &seen.file {
        let text = text.get_or_insert_default();
        text.insert_str(0, &format!("{file}\n"));
    }
    if answer.is_some() {
        text.get_or_insert_default();
    }
    READY.set(text.map(|text| Reread {
        text: ForeignText::new(text),
        own: seen.app == App::Excel,
        answer: answer.map(ForeignText::new),
    }));
}

/// Собранный ответ, один раз.
pub(crate) fn take() -> Option<Reread> {
    READY.take()
}

/// Документ после дела. Таблицу бесплатное облако видело без значений: такая карта для сравнения
/// не годится, показывается сам лист.
fn now(seen: &Seen) -> Option<String> {
    let (before, now) = if seen.app == App::Excel {
        let brief = crate::commands::draw::free_cloud();
        let before = seen.before.as_deref().filter(|_| !brief);
        (before, alfred_windows::excel_map(false, true).ok()?.0)
    } else {
        (seen.before.as_deref(), seen.now.clone()?)
    };
    Some(changed(seen.app, before, &now, ROOM))
}

fn reasons(seen: &Seen) -> Option<String> {
    let first = &seen.failed[..seen.failed.len().min(REASONS)];
    (!first.is_empty()).then(|| format!("не вышло: {}", first.join("; ")))
}

fn made(seen: &Seen, done: &Drew) -> String {
    let mut parts = Vec::new();
    if !done.whole() {
        parts.push("сделано не всё".to_owned());
        parts.extend(done.missing().map(str::to_owned));
        parts.extend(reasons(seen));
    }
    parts.push(now(seen).unwrap_or_else(|| {
        "записано, но перечитать документ не вышло: что в нём стало, неизвестно".to_owned()
    }));
    parts.join("\n")
}

/// Из чего выбрать. Причина словами для хозяина уже стоит в самом итоге.
fn failed(seen: &Seen) -> Option<String> {
    // Часть правок Word могла лечь: важнее то, что в нём теперь.
    let there = match (&seen.now, &seen.before) {
        (Some(_), _) => now(seen),
        (None, before) => before.as_deref().map(|map| contents(map, ROOM)),
    };
    let parts: Vec<String> = reasons(seen).into_iter().chain(there).collect();
    (!parts.is_empty()).then(|| parts.join("\n"))
}
