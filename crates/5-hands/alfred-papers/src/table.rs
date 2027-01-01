//! Новая книга Excel с одним листом: заголовок и строки.
//!
//! Чужое значение ложится текстом или числом и формулой не становится никогда: в `xlsx` это разные
//! виды ячеек, поэтому «=…» из документа остаётся словами.

use std::fmt::Write as _;
use std::io::{Cursor, Write as _};

use zip::ZipWriter;
use zip::write::SimpleFileOptions;

const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>";
const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const RELS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PACK: &str = "http://schemas.openxmlformats.org/package/2006";
/// Больше цифр Excel в числе не хранит: длинный номер потерял бы хвост.
const MAX_DIGITS: usize = 15;
const MONEY: [&str; 10] = [
    "€", "$", "₽", "£", "EUR", "USD", "RUB", "GBP", "руб.", "руб",
];
/// Первый стиль денег: до него обычный и заголовок.
const FIRST_MONEY: usize = 2;

/// Число, как его понял бы человек: `1.234,56 €` это 1234.56 и знак денег.
#[derive(Debug, PartialEq, Eq)]
struct Number {
    digits: String,
    money: &'static str,
}

/// `None`: это не число или его можно понять двояко («1.234»), и оно остаётся текстом.
fn number(text: &str) -> Option<Number> {
    let mut rest = text.trim();
    let mut money = "";
    for sign in MONEY {
        if let Some(cut) = rest.strip_suffix(sign).or_else(|| rest.strip_prefix(sign)) {
            rest = cut.trim();
            money = sign;
            break;
        }
    }
    let (minus, body) = match rest.strip_prefix(['-', '−']) {
        Some(body) => ("-", body.trim()),
        None => ("", rest),
    };
    let body: String = body
        .chars()
        .map(|c| {
            if matches!(c, '\u{a0}' | '\u{202f}') {
                ' '
            } else {
                c
            }
        })
        .collect();
    let ends = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
    if !ends(body.chars().next()) || !ends(body.chars().last()) {
        return None;
    }
    let point = body.rfind(['.', ',']).filter(|&at| {
        let sign = &body[at..=at];
        let tail = body.len() - at - 1;
        let once = body.matches(sign).count() == 1;
        // Три цифры после единственного знака: дробь или тысячи, по самому числу не видно.
        once && (tail != 3 || body[..at].contains(['.', ',', ' ']))
    });
    let (whole, part) = match point {
        Some(at) => (&body[..at], &body[at + 1..]),
        None => (body.as_str(), ""),
    };
    if point.is_none() && money.is_empty() {
        // Без знака денег «1.234» остаётся как написано.
        let one = whole.matches(['.', ',']).count() == 1 && !whole.contains(' ');
        if one {
            return None;
        }
    }
    let groups: Vec<&str> = whole.split(['.', ',', ' ']).collect();
    let mut signs: Vec<char> = whole.chars().filter(|c| !c.is_ascii_digit()).collect();
    signs.dedup();
    let even = groups.len() == 1
        || (1..=3).contains(&groups[0].len()) && groups[1..].iter().all(|g| g.len() == 3);
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if signs.len() > 1 || !even || !digits(part) || !groups.iter().all(|g| digits(g)) {
        return None;
    }
    let whole = groups.concat();
    // Ноль впереди бывает у телефона, индекса и номера, а не у количества.
    if whole.len() > 1 && whole.starts_with('0') || whole.len() + part.len() > MAX_DIGITS {
        return None;
    }
    let dot = if part.is_empty() { "" } else { "." };
    Some(Number {
        digits: format!("{minus}{whole}{dot}{part}"),
        money,
    })
}

fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c if c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}') => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

fn text_cell(out: &mut String, text: &str, style: usize) {
    let text = escaped(text);
    let _ = write!(
        out,
        "<c s=\"{style}\" t=\"inlineStr\"><is><t xml:space=\"preserve\">{text}</t></is></c>"
    );
}

fn sheet(header: &[String], rows: &[Vec<String>]) -> String {
    let mut out = format!(
        "{HEAD}<worksheet xmlns=\"{MAIN}\"><sheetViews><sheetView workbookViewId=\"0\">\
         <pane ySplit=\"1\" topLeftCell=\"A2\" activePane=\"bottomLeft\" state=\"frozen\"/>\
         </sheetView></sheetViews><cols>"
    );
    for (at, name) in header.iter().enumerate() {
        let cells = rows.iter().filter_map(|r| r.get(at)).chain([name]);
        let width = cells.map(|c| c.chars().count()).max().unwrap_or(0);
        let (n, width) = (at + 1, width.clamp(8, 60) + 2);
        let _ = write!(
            out,
            "<col min=\"{n}\" max=\"{n}\" width=\"{width}\" customWidth=\"1\"/>"
        );
    }
    out.push_str("</cols><sheetData><row>");
    for name in header {
        text_cell(&mut out, name, 1);
    }
    out.push_str("</row>");
    for row in rows {
        out.push_str("<row>");
        for (at, value) in row.iter().enumerate() {
            // Первый столбец это имена файлов: «2024» там не количество.
            match number(value).filter(|_| at > 0) {
                Some(n) => {
                    let money = MONEY.iter().position(|m| *m == n.money);
                    let style = money.map_or(0, |at| FIRST_MONEY + at);
                    let _ = write!(out, "<c s=\"{style}\"><v>{}</v></c>", n.digits);
                }
                None => text_cell(&mut out, value, 0),
            }
        }
        out.push_str("</row>");
    }
    out.push_str("</sheetData></worksheet>");
    out
}

fn styles() -> String {
    let (mut formats, mut cells) = (String::new(), String::new());
    for (at, sign) in MONEY.iter().enumerate() {
        let id = 164 + at;
        let _ = write!(
            formats,
            "<numFmt numFmtId=\"{id}\" formatCode=\"#,##0.00&quot; {sign}&quot;\"/>"
        );
        let _ = write!(
            cells,
            "<xf numFmtId=\"{id}\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\" \
             applyNumberFormat=\"1\"/>"
        );
    }
    format!(
        "{HEAD}<styleSheet xmlns=\"{MAIN}\"><numFmts count=\"{n}\">{formats}</numFmts>\
         <fonts count=\"2\"><font><sz val=\"11\"/><name val=\"Calibri\"/></font>\
         <font><b/><sz val=\"11\"/><name val=\"Calibri\"/></font></fonts>\
         <fills count=\"2\"><fill><patternFill patternType=\"none\"/></fill>\
         <fill><patternFill patternType=\"gray125\"/></fill></fills>\
         <borders count=\"1\"><border/></borders>\
         <cellStyleXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/>\
         </cellStyleXfs><cellXfs count=\"{all}\">\
         <xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\"/>\
         <xf numFmtId=\"0\" fontId=\"1\" fillId=\"0\" borderId=\"0\" xfId=\"0\" applyFont=\"1\"/>\
         {cells}</cellXfs></styleSheet>",
        n = MONEY.len(),
        all = MONEY.len() + FIRST_MONEY,
    )
}

/// Собрать книгу. `None`: не вышло упаковать.
#[must_use]
pub fn table(header: &[String], rows: &[Vec<String>]) -> Option<Vec<u8>> {
    let types = format!(
        "{HEAD}<Types xmlns=\"{PACK}/content-types\">\
         <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
         <Default Extension=\"xml\" ContentType=\"application/xml\"/>\
         <Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/>\
         <Override PartName=\"/xl/worksheets/sheet1.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>\
         <Override PartName=\"/xl/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml\"/>\
         </Types>"
    );
    let top = format!(
        "{HEAD}<Relationships xmlns=\"{PACK}/relationships\"><Relationship Id=\"rId1\" \
         Type=\"{RELS}/officeDocument\" Target=\"xl/workbook.xml\"/></Relationships>"
    );
    let book = format!(
        "{HEAD}<workbook xmlns=\"{MAIN}\" xmlns:r=\"{RELS}\"><sheets>\
         <sheet name=\"Таблица\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>"
    );
    let links = format!(
        "{HEAD}<Relationships xmlns=\"{PACK}/relationships\"><Relationship Id=\"rId1\" \
         Type=\"{RELS}/worksheet\" Target=\"worksheets/sheet1.xml\"/><Relationship Id=\"rId2\" \
         Type=\"{RELS}/styles\" Target=\"styles.xml\"/></Relationships>"
    );
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, text) in [
        ("[Content_Types].xml", types),
        ("_rels/.rels", top),
        ("xl/workbook.xml", book),
        ("xl/_rels/workbook.xml.rels", links),
        ("xl/worksheets/sheet1.xml", sheet(header, rows)),
        ("xl/styles.xml", styles()),
    ] {
        zip.start_file(name, SimpleFileOptions::default()).ok()?;
        zip.write_all(text.as_bytes()).ok()?;
    }
    Some(zip.finish().ok()?.into_inner())
}

#[cfg(test)]
mod tests {
    use super::number;

    #[test]
    fn only_a_clear_number_becomes_a_number() {
        let read = |t: &str| number(t).map(|n| format!("{}{}", n.digits, n.money));
        for (text, want) in [
            ("1.234,56 €", "1234.56€"),
            ("1 234,5", "1234.5"),
            ("$1,234,567.89", "1234567.89$"),
            ("1.234 €", "1234€"),
            ("-12,50 руб.", "-12.50руб."),
            ("42", "42"),
            ("0,5", "0.5"),
            ("1.234.567", "1234567"),
        ] {
            assert_eq!(read(text).as_deref(), Some(want), "{text}");
        }
        for text in [
            "1.234",
            "24.12.2026",
            "0151 234567",
            "007",
            "12 34",
            "DE89 3704",
            "=1+1",
            "",
            "1234567890123456",
            "19 %",
            "5,",
        ] {
            assert_eq!(read(text), None, "{text}");
        }
    }
}
