//! Картина к ответу кода: настоящие числа и имена строками языка живого показа. Голос говорит ту
//! же фразу, мозг не нужен. Без чисел и имён строк нет, и ответ идёт как обычно.

use alfred_domain::{ActionOutcome, LoadReport, Period};
use alfred_exec::{Coming, ComingKind, Detail, Due, FolderTold, WaitReport};

use crate::reply_world::{left, period, weight_in};

/// Длиннее имя в строке листа не читается.
const LINE_NAME: usize = 28;
/// Под столбиком и у куска круга места меньше.
const BAR_NAME: usize = 18;
/// Больше строк на листе не разглядеть, вместе с «и ещё».
const LINES: usize = 8;

/// Строки картины к удавшемуся действию. Пусто: показывать нечего.
pub(crate) fn lines(outcome: &ActionOutcome, detail: Option<&Detail>) -> Vec<String> {
    if !matches!(outcome, ActionOutcome::Done { .. }) {
        return Vec::new();
    }
    match detail {
        Some(Detail::Load(load)) => busy(load),
        Some(Detail::Found(found)) if !found.indexing => {
            let names = found.names.iter().map(AsRef::as_ref);
            list(&format!("Найдено: {}", found.total), names, found.total)
        }
        Some(Detail::Folder(told)) if !told.fresh.is_empty() => fresh(told),
        Some(Detail::Folder(told)) => heaviest(told),
        Some(Detail::Timers(report)) => ahead("Поставлено", &report.coming),
        Some(Detail::Waiting(WaitReport::Listed { rows, planned, .. })) => ahead(
            if *planned {
                "Расписание"
            } else {
                "Жду"
            },
            rows,
        ),
        _ => Vec::new(),
    }
}

/// Лист назначенного: слева вид, справа когда. Одному таймеру хватает крупного остатка.
fn ahead(title: &str, coming: &[Coming]) -> Vec<String> {
    match coming {
        [] => return Vec::new(),
        [
            Coming {
                kind: ComingKind::Timer,
                due: Some(due),
            },
        ] => return vec![format!("big {}", countdown(due.in_secs))],
        _ => {}
    }
    let room = if coming.len() > LINES {
        LINES - 1
    } else {
        LINES
    };
    // Первый ряд таблицы это её шапка.
    let mut out = vec![format!("page {title}"), "row Что | Когда".to_owned()];
    let shown = coming.iter().take(room);
    out.extend(shown.map(|one| row(kind_name(one.kind), &when(one.due))));
    let more = coming.len().saturating_sub(room);
    if more > 0 {
        out.push(format!("text и ещё {more}"));
    }
    out
}

const fn kind_name(kind: ComingKind) -> &'static str {
    match kind {
        ComingKind::Timer => "Таймер",
        ComingKind::Reminder => "Напоминание",
        ComingKind::Deed => "Дело",
        ComingKind::Download => "Жду: скачивание",
        ComingKind::Install => "Жду: установку",
        ComingKind::Closing => "Жду: закрытие",
        ComingKind::Opening => "Жду: запуск",
        ComingKind::Shutdown => "Выключение ПК",
        ComingKind::Restart => "Перезагрузка",
    }
}

/// Ближе часа понятнее остаток, дальше время на часах.
fn when(due: Option<Due>) -> String {
    let Some(due) = due else {
        return "когда дождусь".to_owned();
    };
    if due.in_secs < 3600 {
        return format!("через {}", left(due.in_secs));
    }
    let day = match due.ahead {
        0 => String::new(),
        1 => "завтра ".to_owned(),
        _ => format!("{} ", period(Period::Between(due.date, due.date))),
    };
    format!("{day}в {}:{:02}", due.minute / 60, due.minute % 60)
}

/// «12:40», а с часами «1:05:00».
fn countdown(secs: u32) -> String {
    let (hours, minutes, secs) = (secs / 3600, secs / 60 % 60, secs % 60);
    if hours == 0 {
        format!("{minutes}:{secs:02}")
    } else {
        format!("{hours}:{minutes:02}:{secs:02}")
    }
}

/// Столбики процессора, а когда он свободен, столбики памяти: картина на экране одна.
fn busy(load: &LoadReport) -> Vec<String> {
    let (title, rows): (_, Vec<_>) = if load.cpu.is_empty() {
        let rows = load.memory.iter();
        let rows = rows.map(|(name, bytes)| row(name, &weight_in(*bytes, GB)));
        ("Память", rows.collect())
    } else {
        let rows = load.cpu.iter();
        let rows = rows.map(|(name, share)| row(name, &format!("{share} %")));
        ("Процессор", rows.collect())
    };
    chart("bars", title, rows)
}

/// Новые файлы папки. Недосчитанной папке остаток не называем: он неизвестен.
fn fresh(told: &FolderTold) -> Vec<String> {
    let title = match &*told.folder {
        "" => "Новые файлы",
        name => name,
    };
    let names = told.fresh.iter().map(alfred_exec::ForeignText::expose);
    let total = if told.partial { 0 } else { told.files };
    list(title, names, total)
}

/// Самый большой файл против всего остального, оба числа в одних единицах.
fn heaviest(told: &FolderTold) -> Vec<String> {
    let rest = told.bytes.saturating_sub(told.largest);
    if told.partial || told.largest == 0 || rest == 0 {
        return Vec::new();
    }
    let unit = if told.bytes >= GB { GB } else { MB };
    let rows = vec![
        row(told.names.expose(), &weight_in(told.largest, unit)),
        row("остальное", &weight_in(rest, unit)),
    ];
    let title = match &*told.folder {
        "" => "Открытая папка",
        name => name,
    };
    chart("pie", title, rows)
}

const MB: u64 = 1 << 20;
const GB: u64 = 1 << 30;

fn chart(kind: &str, title: &str, rows: Vec<String>) -> Vec<String> {
    if rows.is_empty() {
        return rows;
    }
    let mut out = vec![format!("chart {kind} {}", safe(title, LINE_NAME))];
    out.extend(rows);
    out
}

fn row(name: &str, value: &str) -> String {
    format!("row {} | {value}", safe(name, BAR_NAME))
}

/// Лист со списком имён; `total` больше показанного даёт строку «и ещё».
fn list<'a>(title: &str, names: impl Iterator<Item = &'a str>, total: usize) -> Vec<String> {
    let names: Vec<&str> = names.collect();
    if names.is_empty() {
        return Vec::new();
    }
    let room = if total.max(names.len()) > LINES {
        LINES - 1
    } else {
        LINES
    };
    let mut out = vec![format!("page {}", safe(title, LINE_NAME))];
    let shown = names.iter().take(room);
    out.extend(shown.map(|name| format!("item {}", safe(name, LINE_NAME))));
    let more = total.saturating_sub(names.len().min(room));
    if more > 0 {
        out.push(format!("text и ещё {more}"));
    }
    out
}

/// Чужое имя одной безобидной строкой: черта делит клетки, звёздочки делают жирным, крышка
/// поднимает в степень, а перевод строки начал бы новую команду.
fn safe(name: &str, most: usize) -> String {
    let plain = name.chars().map(|c| match c {
        '|' => '/',
        '*' | '^' | '\u{2028}' | '\u{2029}' => ' ',
        c if c.is_control() => ' ',
        c => c,
    });
    let plain: String = plain.collect();
    let plain = plain.trim();
    if plain.chars().count() <= most {
        return plain.to_owned();
    }
    let head: String = plain.chars().take(most - 1).collect();
    format!("{}…", head.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Имя файла пишет кто угодно: оно не должно ни начать свою строку, ни разломать таблицу.
    #[test]
    fn a_foreign_name_stays_one_harmless_line() {
        assert_eq!(safe("a|b\nsay **x^2**", 28), "a/b say   x 2");
        assert_eq!(
            safe("очень-длинное имя файла.docx", 18),
            "очень-длинное имя…"
        );
    }

    #[test]
    fn a_long_list_keeps_eight_lines_and_counts_the_rest() {
        let names = ["а"; 9];
        let out = list("Найдено: 12", names.into_iter(), 12);
        assert_eq!(out.len(), 1 + LINES);
        assert_eq!(out.last().map(String::as_str), Some("text и ещё 5"));
    }

    fn coming(kind: ComingKind, in_secs: u32, ahead: u32) -> Coming {
        let date = alfred_domain::Day {
            year: 2027,
            month: 1,
            day: 3,
        };
        let due = Due {
            in_secs,
            minute: 540,
            ahead,
            date,
        };
        Coming {
            kind,
            due: Some(due),
        }
    }

    #[test]
    fn a_lone_timer_is_a_large_countdown() {
        let one = |secs| ahead("Поставлено", &[coming(ComingKind::Timer, secs, 0)]);
        assert_eq!(one(760), ["big 12:40"]);
        assert_eq!(one(3905), ["big 1:05:05"]);
    }

    /// Остаток склоняется, дальний срок назван днём, лишнее сосчитано.
    #[test]
    fn a_sheet_of_deeds_says_when_and_keeps_eight_rows() {
        let mut all = vec![
            coming(ComingKind::Timer, 21 * 60, 0),
            coming(ComingKind::Reminder, 90_000, 1),
            coming(ComingKind::Shutdown, 900_000, 10),
        ];
        assert_eq!(
            ahead("Поставлено", &all)[2..],
            [
                "row Таймер | через 21 минуту",
                "row Напоминание | завтра в 9:00",
                "row Выключение ПК | 3 января в 9:00",
            ]
        );
        all.resize(9, coming(ComingKind::Timer, 120, 0));
        let out = ahead("Поставлено", &all);
        assert_eq!(out.len(), 2 + LINES);
        assert_eq!(out.last().map(String::as_str), Some("text и ещё 2"));
    }

    #[test]
    fn a_free_processor_shows_the_memory() {
        let load = LoadReport {
            said: String::new(),
            cpu: Vec::new(),
            memory: vec![("Браузер".into(), 3 * GB + GB / 2)],
        };
        assert_eq!(busy(&load), ["chart bars Память", "row Браузер | 3,5 ГБ"]);
    }
}
