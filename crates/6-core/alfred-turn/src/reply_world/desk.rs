//! Ответы о делах: напоминания, память, рисунки, таймеры и система.

use std::fmt::Write as _;
use std::time::Duration;

use super::{common, left, span};
use alfred_domain::{
    ActionOutcome, FailReason, RemindDay, SettingsPage, SystemOp, TimersOp, WatchOp,
};
use alfred_exec::{Detail, Drew, NamedDay, SavedAs, Stored};

pub(super) fn remind_at(outcome: &ActionOutcome, minute: u16, detail: Option<&Detail>) -> String {
    if let Some(t) = common(outcome, "записалось ли напоминание") {
        return t;
    }
    match outcome {
        ActionOutcome::Ambiguous { .. } => {
            "Не понял, это ближайший такой день или через неделю? Назовите число.".to_owned()
        }
        ActionOutcome::Failed(FailReason::NotFound) => {
            "Такого дня нет или он уже прошёл. Назовите другой.".to_owned()
        }
        ActionOutcome::Done { .. } => {
            let (minute, tomorrow) = match detail {
                Some(Detail::Reminded(r)) => {
                    if let Some(on) = r.named {
                        return on_day(r.minute, on);
                    }
                    (r.minute, r.tomorrow)
                }
                _ => (minute, false),
            };
            let day = if tomorrow { "завтра " } else { "" };
            format!("Напомню {day}в {}:{:02}.", minute / 60, minute % 60)
        }
        _ => "Не удалось поставить напоминание.".to_owned(),
    }
}

/// «Напомню в пятницу, 25 декабря, в 15:00.»: хозяин слышит, на какой день поставлено.
fn on_day(minute: u16, on: NamedDay) -> String {
    let day = day_words(on);
    let at = format!("в {}:{:02}", minute / 60, minute % 60);
    if on.every == 0 {
        return format!("Напомню {day}, {at}.");
    }
    let every = RemindDay::every_words(on.every);
    format!("Буду напоминать {every} {at}. Первый раз {day}.")
}

/// «Декабря» по номеру месяца.
pub(crate) fn month_name(month: u8) -> &'static str {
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
    MONTHS[usize::from(month.clamp(1, 12)) - 1]
}

/// «завтра, 24 декабря», «в пятницу, 1 января 2027 года».
pub(crate) fn day_words(on: NamedDay) -> String {
    const DAYS: [&str; 7] = [
        "в понедельник",
        "во вторник",
        "в среду",
        "в четверг",
        "в пятницу",
        "в субботу",
        "в воскресенье",
    ];
    let month = month_name(on.date.month);
    let year = if on.other_year {
        format!(" {} года", on.date.year)
    } else {
        String::new()
    };
    let name = match on.ahead {
        0 => "сегодня",
        1 => "завтра",
        _ => DAYS[usize::from(on.date.weekday() % 7)],
    };
    format!("{name}, {} {month}{year}", on.date.day)
}

pub(super) fn remember(outcome: &ActionOutcome, detail: Option<&Detail>) -> String {
    if let Some(t) = common(outcome, "запомнилось ли") {
        return t;
    }
    match (outcome, detail) {
        (ActionOutcome::AlreadyDone { .. }, _) | (_, Some(Detail::Stored(Stored::Already))) => {
            "Это я уже помню.".to_owned()
        }
        (ActionOutcome::Done { .. }, _) => "Запомнил.".to_owned(),
        _ => "Не удалось запомнить.".to_owned(),
    }
}

pub(super) fn recall(outcome: &ActionOutcome, detail: Option<&Detail>) -> String {
    if let Some(t) = common(outcome, "вспомнилось ли") {
        return t;
    }
    match (outcome, detail) {
        (ActionOutcome::Done { .. }, Some(Detail::Recalled(facts))) => {
            let list: Vec<&str> = facts.iter().map(AsRef::as_ref).collect();
            format!("Помню: {}.", list.join("; "))
        }
        (ActionOutcome::Failed(FailReason::NotFound), _) => "Об этом ничего не помню.".to_owned(),
        _ => "Не удалось вспомнить.".to_owned(),
    }
}

pub(super) fn forget(outcome: &ActionOutcome, detail: Option<&Detail>) -> String {
    if let Some(t) = common(outcome, "забылось ли") {
        return t;
    }
    match outcome {
        ActionOutcome::Done { .. } => {
            let Some(Detail::Forgot(gone)) = detail else {
                return "Забыл.".to_owned();
            };
            let mut said = "Забыл.".to_owned();
            if gone.facts > 1 {
                said = format!("Забыл, фактов об этом было {}.", gone.facts);
            }
            if gone.kept > 0 {
                let _ = write!(
                    said,
                    " Записей голоса с этими словами осталось {}: это другие просьбы. \
                     Стереть все: «удали записи голоса».",
                    gone.kept
                );
            }
            said
        }
        ActionOutcome::Failed(FailReason::NotFound) => "Об этом нечего забывать.".to_owned(),
        // Причина уже словами для хозяина: часть могла быть забыта, часть осталась.
        ActionOutcome::Failed(FailReason::LaunchFailed { detail }) if !detail.is_empty() => {
            format!("Не получилось забыть до конца: {detail}.")
        }
        _ => "Не удалось забыть.".to_owned(),
    }
}

pub(super) fn remind(outcome: &ActionOutcome, after_secs: u32) -> String {
    if let Some(t) = common(outcome, "записалось ли напоминание") {
        return t;
    }
    match outcome {
        ActionOutcome::Done { .. } => format!("Напомню через {}.", span(after_secs)),
        _ => "Не удалось поставить напоминание.".to_owned(),
    }
}

/// Рисунок: вставлен в программу, открыт картинкой или нарисован мышью.
pub(super) fn draw(outcome: &ActionOutcome, detail: Option<&Detail>) -> String {
    if let Some(t) = common(outcome, "получился ли рисунок") {
        return t;
    }
    match (outcome, detail) {
        (ActionOutcome::Done { .. }, Some(Detail::Drawn(done))) => drew(done),
        (ActionOutcome::Done { .. }, _) => "Нарисовал.".to_owned(),
        // Причина уже словами для хозяина («этой таблицы нет среди открытых»).
        (ActionOutcome::Failed(FailReason::LaunchFailed { detail }), _) if !detail.is_empty() => {
            format!("Не получилось: {detail}.")
        }
        _ => "Не получилось нарисовать.".to_owned(),
    }
}

fn drew(done: &Drew) -> String {
    match done {
        // Сам ответ идёт отдельно, как прочитанная страница.
        Drew::Told { .. } => "Посмотрел.".to_owned(),
        Drew::Pasted(place) => format!("Готово, вставил в {place}."),
        Drew::Unseen {
            place,
            looked: true,
        } => format!("Вставлял в {place}, но картинки там не вижу."),
        Drew::Unseen { place, .. } => format!("Вставил в {place}, проверить не могу."),
        Drew::Opened => "Открываю картинку.".to_owned(),
        Drew::Apart { place } => {
            format!("Вставить рисунок в {place} не вышло, открываю картинку отдельно.")
        }
        Drew::Built { failed: 0 } => "Готово, собрал в Figma.".to_owned(),
        Drew::Built { .. } => "Собрал в Figma, но часть элементов не вышла.".to_owned(),
        Drew::Made { place, failed: 0 } => format!("Готово, сделал в {place}."),
        Drew::Made { place, failed } => {
            let what = if *failed == 1 {
                "элемент не вышел"
            } else {
                "элементов не вышло"
            };
            // «Верни как было» есть для Excel и PowerPoint; для Word обещать нечего.
            let undo = if place.contains("Excel") || place.contains("PowerPoint") {
                " Если не годится, скажите «верни как было»."
            } else {
                ""
            };
            let finish = if place.contains("Excel") {
                " Скажите «доделай», и я допишу."
            } else {
                ""
            };
            format!("Сделал в {place}, но {failed} {what}.{finish}{undo}")
        }
        // Для Word возврат не обещаем, как и выше.
        Drew::Short { place, missing } if place.contains("Word") => {
            format!("Сделал в {place}, но {missing}.")
        }
        Drew::Short { place, missing } => {
            format!("Сделал в {place}, но {missing}. Если не годится, скажите «верни как было».")
        }
        Drew::Reread(Some(rest), _) => drew(rest),
        Drew::NoUndo(rest) => format!(
            "{} Вернуть это я не смогу: копия не снялась.",
            drew(rest).replace(" Если не годится, скажите «верни как было».", "")
        ),
        Drew::OtherName(rest) => format!(
            "{} Имя листа было занято, поэтому новый назван с цифрой.",
            drew(rest)
        ),
        Drew::ReadOnly(rest) => format!(
            "{} Книга открыта только для чтения, сохраните её под другим именем.",
            drew(rest)
        ),
        Drew::WidthOnly(rest) => format!(
            "{} Таблица длинная, поэтому вписал только по ширине, а не на одну страницу.",
            drew(rest)
        ),
        Drew::Saved { rest, what, file } => saved(rest, *what, file),
        Drew::NoOffice(rest) => format!(
            "{} Напрямую в программе сделать не вышло, поэтому картинкой.",
            drew(rest)
        ),
        Drew::NoPlugin(rest) => format!(
            "{} Плагин Альфреда в Figma не запущен: Плагины → Разработка → Alfred.",
            drew(rest)
        ),
        _ => "Нарисовал.".to_owned(),
    }
}

/// Правка и файл после неё.
fn saved(rest: &Drew, what: SavedAs, file: &Result<Box<str>, Box<str>>) -> String {
    let (rest, what) = match rest {
        // Копия и PDF легли рядом: об одной папке говорится один раз.
        Drew::Saved {
            rest,
            what: SavedAs::Copy,
            file: beside,
        } if what == SavedAs::Pdf && beside.is_ok() && beside == file => (&**rest, "Копию и PDF"),
        rest => {
            let what = match what {
                SavedAs::Pdf => "PDF",
                SavedAs::Copy => "Копию",
                SavedAs::Itself => "Файл",
            };
            (rest, what)
        }
    };
    let done = drew(rest);
    match file {
        Ok(place) if place.is_empty() => format!("{done} {what} сохранил."),
        Ok(place) => format!("{done} {what} сохранил {place}."),
        // «Готово» рядом с тем, чего нет, звучало бы как успех.
        Err(why) => {
            let done = done.strip_prefix("Готово, сделал").map_or_else(
                || done.clone(),
                |place| format!("Сделал только правку{place}"),
            );
            format!("{done} {what} не сохранил: {why}.")
        }
    }
}

pub(super) fn timer(outcome: &ActionOutcome, secs: u32) -> String {
    if let Some(t) = common(outcome, "поставился ли таймер") {
        return t;
    }
    match outcome {
        ActionOutcome::Done { .. } => format!("Таймер на {}.", span(secs)),
        _ => "Не удалось поставить таймер.".to_owned(),
    }
}

pub(super) fn system(outcome: &ActionOutcome, op: SystemOp, detail: Option<&Detail>) -> String {
    if let Some(t) = common(outcome, "получилось ли") {
        return t;
    }
    let done = match op {
        SystemOp::Settings(page) => return settings_page(outcome, page),
        SystemOp::Drive(letter) => {
            return match outcome {
                ActionOutcome::Done { .. } => format!("Открываю диск {letter}."),
                _ => format!("Диска {letter} не нашёл."),
            };
        }
        SystemOp::Load => match detail {
            Some(Detail::Load(load)) => &load.said,
            _ => return "Не вышло посмотреть, что грузит компьютер.".to_owned(),
        },
        SystemOp::RecycleBin => "Открываю Корзину.",
        SystemOp::TaskManager => "Открываю диспетчер задач.",
        SystemOp::EmptyRecycleBin => "Очистил Корзину.",
        SystemOp::ShowDesktop => "Свернул все окна.",
        SystemOp::OnlyFront => "Свернул остальные окна.",
        SystemOp::RestoreWindows => "Вернул окна.",
        SystemOp::Screenshot => "Сделал снимок экрана, он в папке «Снимки экрана».",
        SystemOp::Lock => "Заблокировал.",
        SystemOp::Sleep => "Перевожу в спящий режим.",
        SystemOp::SignOut => "Выхожу из учётной записи.",
        SystemOp::Restart => "Перезагружаю через десять секунд.",
        SystemOp::Shutdown => "Выключаю через десять секунд.",
        SystemOp::AbortShutdown => "Отменил.",
        SystemOp::Autostart(true) => "Буду запускаться вместе с Windows.",
        SystemOp::Autostart(false) => "Больше не запускаюсь вместе с Windows.",
    };
    match outcome {
        ActionOutcome::Done { .. } => done.to_owned(),
        _ if op == SystemOp::AbortShutdown && detail.is_some() => {
            "Выключение и так не назначено.".to_owned()
        }
        _ if op == SystemOp::Autostart(true) => {
            "Не получилось. Запускаться вместе с Windows могу, только когда установлен: команда alfred --install."
                .to_owned()
        }
        _ => "Не получилось: система не приняла просьбу.".to_owned(),
    }
}

/// Настройки чего: «звука», «Wi-Fi».
pub(crate) const fn page_name(page: SettingsPage) -> &'static str {
    match page {
        SettingsPage::Wifi => "Wi-Fi",
        SettingsPage::Network => "сети",
        SettingsPage::Bluetooth => "Bluetooth",
        SettingsPage::Airplane => "режима полёта",
        SettingsPage::Display => "экрана и яркости",
        SettingsPage::NightLight => "ночного света",
        SettingsPage::Sound => "звука",
        SettingsPage::Battery => "экономии заряда",
        SettingsPage::Notifications => "уведомлений",
        SettingsPage::Personalization => "обоев",
        SettingsPage::Update => "обновления Windows",
        SettingsPage::Mouse => "мыши",
        SettingsPage::Storage => "хранилища",
        SettingsPage::Home => "Windows",
    }
}

fn settings_page(outcome: &ActionOutcome, page: SettingsPage) -> String {
    let name = page_name(page);
    match outcome {
        ActionOutcome::Done { .. } => format!("Открываю настройки {name}."),
        _ => format!("Не удалось открыть настройки {name}."),
    }
}

pub(super) fn timers(outcome: &ActionOutcome, op: TimersOp, detail: Option<&Detail>) -> String {
    if let Some(t) = common(outcome, "что с таймерами") {
        return t;
    }
    let ActionOutcome::Done { .. } = outcome else {
        return "Не удалось сделать это с таймерами.".to_owned();
    };
    if let (TimersOp::Watch(op), Some(Detail::Watch(shown))) = (op, detail) {
        return watch(op, *shown);
    }
    let Some(Detail::Timers(r)) = detail else {
        return "Готово.".to_owned();
    };
    let next = r.next_in_secs.map(left);
    match op {
        TimersOp::CancelNext | TimersOp::CancelTimers if r.count == 0 && r.reminders > 0 => {
            format!(
                "Таймеров нет. Напоминаний {}: чтобы снять одно, скажите, о чём оно.",
                r.reminders
            )
        }
        _ if op.cancels() && r.count == 0 => "Поставленных таймеров нет.".to_owned(),
        TimersOp::CancelNext => "Отменил таймер.".to_owned(),
        TimersOp::CancelTimers => format!("Отменил таймеры: {}.", r.count),
        TimersOp::CancelAll => format!(
            "Отменил все напоминания и таймеры: {}. Если зря, скажите «верни как было».",
            r.count
        ),
        TimersOp::Remaining | TimersOp::List => match next {
            None => "Поставленных таймеров нет.".to_owned(),
            Some(n) if r.count == 1 => format!("Один, сработает через {n}."),
            Some(n) => format!("Поставлено {}, ближайший через {n}.", r.count),
        },
        TimersOp::Watch(_) => "Готово.".to_owned(),
    }
}

/// Ответ секундомера; `shown`: сколько на нём.
fn watch(op: WatchOp, shown: Option<Duration>) -> String {
    let Some(shown) = shown else {
        return "Секундомер не запущен.".to_owned();
    };
    let secs = u32::try_from(shown.as_secs()).unwrap_or(u32::MAX);
    let (minutes, rest) = (secs / 60, secs % 60);
    // Здесь важны и секунды, поэтому не [`left`]: он их округляет.
    let time = match (minutes, rest) {
        (0, _) | (_, 0) => span(secs),
        (m, _) if m < 60 => format!("{} {}", span(m * 60), span(rest)),
        _ => left(secs),
    };
    match op {
        WatchOp::Start if secs == 0 => "Секундомер пошёл.".to_owned(),
        WatchOp::Start => format!("Идёт дальше, уже {time}."),
        WatchOp::Stop => format!("Остановил: {time}."),
        WatchOp::Read => format!("На секундомере {time}."),
        WatchOp::Reset => "Сбросил секундомер.".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Забыто не всё: хозяин слышит, что осталось, а не общее «не удалось».
    #[test]
    fn a_half_done_forgetting_names_what_is_left() {
        let why = "из памяти убрал, а запись голоса не удалилась";
        let outcome = ActionOutcome::Failed(FailReason::LaunchFailed {
            detail: why.to_owned(),
        });
        assert!(forget(&outcome, None).contains(why));
    }

    /// Правка вышла, а файл нет: «готово» не звучит.
    #[test]
    fn an_edit_without_its_file_is_not_called_ready() {
        let saved = |failed, file| {
            drew(&Drew::Saved {
                rest: Box::new(Drew::Made {
                    place: "Word".into(),
                    failed,
                }),
                what: SavedAs::Pdf,
                file,
            })
        };
        let there = saved(0, Ok("на рабочий стол".into()));
        assert_eq!(
            there,
            "Готово, сделал в Word. PDF сохранил на рабочий стол."
        );
        let both = |pdf: &str| {
            let copy = Drew::Made {
                place: "Word".into(),
                failed: 0,
            };
            drew(&Drew::Saved {
                rest: Box::new(Drew::Saved {
                    rest: Box::new(copy),
                    what: SavedAs::Copy,
                    file: Ok("в папку «География»".into()),
                }),
                what: SavedAs::Pdf,
                file: Ok(pdf.into()),
            })
        };
        assert_eq!(
            both("в папку «География»"),
            "Готово, сделал в Word. Копию и PDF сохранил в папку «География»."
        );
        assert!(both("на рабочий стол").contains("Копию сохранил в папку «География»."));
        let lost = saved(0, Err("не нашёл такую папку".into()));
        let want = "Сделал только правку в Word. PDF не сохранил: не нашёл такую папку.";
        assert_eq!(lost, want);
        assert!(saved(1, Err("сначала нужна вся правка".into())).contains("элемент не вышел"));
    }

    #[test]
    fn a_reminder_says_its_day_aloud() {
        let mut on = NamedDay {
            date: alfred_domain::Day {
                year: 2027,
                month: 1,
                day: 1,
            },
            ahead: 9,
            other_year: true,
            every: 0,
        };
        let day = "в пятницу, 1 января 2027 года";
        assert_eq!(on_day(900, on), format!("Напомню {day}, в 15:00."));
        on.every = 0b1_0101;
        let want = "Буду напоминать по понедельникам, средам и пятницам в 9:00. Первый раз ";
        assert_eq!(on_day(540, on), format!("{want}{day}."));
    }
}
