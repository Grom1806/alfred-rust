//! Книга Excel: строки с номерами, как их видно в программе, и готовые суммы по столбцам.

use std::fmt::Write as _;
use std::io::Cursor;

use calamine::{Data, ExcelDateTime, Range, Reader, SheetType, SheetVisible};

use crate::xml::CELL;
use crate::{MAX_CHARS, MAX_PARTS, Paper, PaperError, Unit};

/// Со стольких чисел в столбце сумма уже что-то значит.
const ENOUGH: usize = 3;
/// Начала слов в строке, где итог посчитан и без нас: второй раз он в сумму не входит.
const TOTALS: &[&str] = &[
    "итог",
    "всего",
    "сумма",
    "total",
    "sum",
    "gesamt",
    "summe",
    "insgesamt",
];

/// Число так, как его пишет человек: без хвоста двоичной дроби.
fn number(value: f64) -> String {
    let text = format!("{value:.10}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0" } else { text }.to_owned()
}

fn moment(at: ExcelDateTime) -> String {
    let (year, month, day, hour, minute, ..) = at.to_ymd_hms_milli();
    if at.is_duration() {
        let hours = (at.as_f64() * 24.0).floor();
        return format!("{hours}:{minute:02}");
    }
    let time = format!("{hour:02}:{minute:02}");
    // Меньше суток от начала счёта: в ячейке только время.
    if at.as_f64() < 1.0 {
        return time;
    }
    let date = format!("{day:02}.{month:02}.{year}");
    if (hour, minute) == (0, 0) {
        date
    } else {
        format!("{date} {time}")
    }
}

/// Ячейка одной строкой: перевод строки внутри неё ломал бы таблицу.
fn cell(data: &Data) -> String {
    match data {
        Data::Empty => String::new(),
        Data::Int(n) => n.to_string(),
        Data::Float(n) => number(*n),
        Data::Bool(yes) => if *yes { "да" } else { "нет" }.to_owned(),
        Data::DateTime(at) => moment(*at),
        Data::Error(what) => what.to_string(),
        Data::String(s) | Data::DateTimeIso(s) | Data::DurationIso(s) => {
            s.split_whitespace().collect::<Vec<_>>().join(" ")
        }
    }
}

/// Буквы столбца, с нуля: 0 это A, 27 это AB.
fn letters(mut at: u32) -> String {
    let mut out = String::new();
    loop {
        let letter = u8::try_from(at % 26).unwrap_or(0);
        out.insert(0, char::from(b'A' + letter));
        if at < 26 {
            return out;
        }
        at = at / 26 - 1;
    }
}

fn is_total(row: &[Data]) -> bool {
    let first = row.iter().find(|c| **c != Data::Empty);
    first.is_some_and(|c| {
        let low = cell(c).to_lowercase();
        TOTALS.iter().any(|t| low.starts_with(t))
    })
}

/// Суммы столбцов из чисел: на длинном листе мозг видит не все строки, а складывать в уме ошибается.
fn sums(range: &Range<Data>, left: u32) -> String {
    let mut told = Vec::new();
    for at in 0..range.width() {
        let column = || range.rows().filter(|r| !is_total(r)).map(move |r| &r[at]);
        let numbers = column().filter_map(|c| match c {
            Data::Float(n) => Some(*n),
            #[allow(clippy::cast_precision_loss)] // до 2^53 точно, а больше в таблицах не бывает
            Data::Int(n) => Some(*n as f64),
            _ => None,
        });
        let (count, sum) = numbers.fold((0_usize, 0.0), |(n, sum), x| (n + 1, sum + x));
        let filled = column().filter(|c| **c != Data::Empty).count();
        // Числа вперемешку с текстом это не столбец чисел; одна строка сверху это его название.
        if count >= ENOUGH && count + 1 >= filled {
            let name = letters(left + u32::try_from(at).unwrap_or(0));
            told.push(format!("{name}: {} (чисел {count})", number(sum)));
        }
    }
    if told.is_empty() {
        return String::new();
    }
    format!(
        "Суммы по столбцам, посчитаны без строк «Итого»: {}.\n",
        told.join("; ")
    )
}

/// Лист: буквы столбцов, суммы и строки, у каждой её номер.
fn page(range: &Range<Data>, room: usize) -> String {
    let Some((top, left)) = range.start() else {
        return String::new();
    };
    let columns = 0..u32::try_from(range.width()).unwrap_or(0);
    let names: Vec<String> = columns.map(|at| letters(left + at)).collect();
    let mut out = format!("Столбцы: {}\n", names.join(CELL));
    out.push_str(&sums(range, left));
    for (at, row) in range.rows().enumerate() {
        let used = row.iter().rposition(|c| *c != Data::Empty);
        let Some(used) = used else { continue };
        let cells: Vec<String> = row[..=used].iter().map(cell).collect();
        let number = u64::from(top) + at as u64 + 1;
        let _ = writeln!(out, "{number}. {}", cells.join(CELL));
        // Дальше предела всё равно не возьмут, а в байтах текст не короче, чем в знаках.
        if out.len() / 4 > room {
            break;
        }
    }
    out.truncate(out.trim_end().len());
    out
}

pub(crate) fn read(bytes: &[u8]) -> Result<Paper, PaperError> {
    let mut book =
        calamine::open_workbook_auto_from_rs(Cursor::new(bytes)).map_err(|_| PaperError::Broken)?;
    let sheets: Vec<(String, bool)> = book
        .sheets_metadata()
        .iter()
        .filter(|s| s.typ == SheetType::WorkSheet)
        .map(|s| (s.name.clone(), s.visible == SheetVisible::Visible))
        .collect();
    let mut paper = Paper {
        unit: Unit::Sheet,
        cut: sheets.len() > MAX_PARTS,
        ..Paper::default()
    };
    for (name, seen) in sheets.into_iter().take(MAX_PARTS) {
        let range = book
            .worksheet_range(&name)
            .map_err(|_| PaperError::Broken)?;
        paper.parts.push(page(&range, MAX_CHARS));
        let hidden = if seen { "" } else { " (скрытый)" };
        paper.names.push(format!("{name}{hidden}"));
    }
    Ok(paper)
}
