//! Адреса ячеек, диапазоны и безопасные формулы.

use super::{Check, ensure};

/// `A1` → (столбец, строка) с единицы.
pub(crate) fn cell_ref(s: &str) -> Option<(u32, u32)> {
    let digits = s.find(|c: char| c.is_ascii_digit())?;
    let (letters, number) = s.split_at(digits);
    if letters.is_empty() || letters.len() > 2 || !letters.bytes().all(|b| b.is_ascii_uppercase()) {
        return None;
    }
    let column = letters
        .bytes()
        .fold(0, |n, b| n * 26 + u32::from(b - b'A') + 1);
    let row: u32 = number.parse().ok()?;
    (1..=10_000).contains(&row).then_some((column, row))
}

/// (столбец, строка) → `A1`.
pub(crate) fn address(mut column: u32, row: u32) -> String {
    let mut letters = Vec::new();
    while column > 0 {
        let rest = u8::try_from((column - 1) % 26).unwrap_or(0);
        letters.push(char::from(b'A' + rest));
        column = (column - 1) / 26;
    }
    let letters: String = letters.iter().rev().collect();
    format!("{letters}{row}")
}

pub(super) fn sheet_name(name: &str) -> Check {
    let fine = !name.trim().is_empty()
        && name.chars().count() <= 31
        && !name.contains(['[', ']', ':', '*', '?', '/', '\\', '|'])
        && !name.starts_with('\'')
        && !name.ends_with('\'');
    ensure(fine, "bad sheet name")
}

/// Данные диаграммы: один диапазон или несколько через запятую («A1:A10,D1:D10»).
pub(super) fn chart_range(range: &str) -> Check {
    ensure(range.split(',').count() <= 6, "too many ranges")?;
    range.split(',').try_for_each(|part| range_ref(part.trim()))
}

pub(in crate::ops) fn range_ref(s: &str) -> Check {
    let ok = match s.split_once(':') {
        Some((a, b)) => cell_ref(a).is_some() && cell_ref(b).is_some(),
        None => cell_ref(s).is_some(),
    };
    ensure(ok, "range must look like A1 or A1:C10")
}

/// Как мозг называет в формуле открытый лист хозяина: имя листа подставляет код.
pub(crate) const OPEN_SHEET: &str = "SRC";

/// Кусок формулы: имя листа перед «!» или всё остальное.
enum Part {
    Sheet(String),
    Rest(String),
}

/// Формула по кускам. `None`: кавычка не закрыта или имя листа не похоже на имя.
fn parts(formula: &str) -> Option<Vec<Part>> {
    let chars: Vec<char> = formula.chars().collect();
    let mut found = Vec::new();
    let mut rest = String::new();
    let mut i = 0;
    let named = |c: char| c.is_alphanumeric() || c == '_';
    while i < chars.len() {
        let c = chars[i];
        let (name, next) = if c == '"' {
            // Слова в кавычках идут как есть; удвоенная кавычка просто открывает их снова.
            let end = i + 1 + chars[i + 1..].iter().position(|c| *c == '"')?;
            rest.extend(&chars[i..=end]);
            i = end + 1;
            continue;
        } else if c == '\'' {
            let mut name = String::new();
            let mut j = i + 1;
            loop {
                match (chars.get(j)?, chars.get(j + 1)) {
                    ('\'', Some('\'')) => {
                        name.push('\'');
                        j += 2;
                    }
                    ('\'', Some('!')) => break,
                    ('\'', _) => return None,
                    (c, _) => {
                        name.push(*c);
                        j += 1;
                    }
                }
            }
            (name, j + 2)
        } else if named(c) {
            let end = i + chars[i..].iter().take_while(|c| named(**c)).count();
            let word: String = chars[i..end].iter().collect();
            if chars.get(end) != Some(&'!') {
                rest.push_str(&word);
                i = end;
                continue;
            }
            (word, end + 1)
        } else {
            rest.push(c);
            i += 1;
            continue;
        };
        sheet_name(&name).ok()?;
        found.push(Part::Rest(std::mem::take(&mut rest)));
        found.push(Part::Sheet(name));
        i = next;
    }
    found.push(Part::Rest(rest));
    Some(found)
}

/// Листы, названные в формуле.
pub(crate) fn sheets_named(formula: &str) -> Vec<String> {
    parts(formula)
        .into_iter()
        .flatten()
        .filter_map(|part| match part {
            Part::Sheet(name) => Some(name),
            Part::Rest(_) => None,
        })
        .collect()
}

/// Та же формула, где каждое имя листа заменено настоящим.
pub(crate) fn on_sheets(formula: &str, real: impl Fn(&str) -> Option<String>) -> Option<String> {
    let mut out = String::new();
    for part in parts(formula)? {
        match part {
            Part::Rest(text) => out.push_str(&text),
            Part::Sheet(name) => {
                let name = real(&name)?.replace('\'', "''");
                out.push('\'');
                out.push_str(&name);
                out.push_str("'!");
            }
        }
    }
    Some(out)
}

/// [`safe_formula`], которой можно читать другие листы той же книги: вне имён листов правила те же,
/// а чужую книгу («[…]») имя листа назвать не может.
pub(crate) fn safe_across_sheets(formula: &str) -> bool {
    parts(formula).is_some_and(|parts| {
        let rest: String = parts
            .iter()
            .map(|part| match part {
                Part::Rest(text) => text.as_str(),
                Part::Sheet(_) => "",
            })
            .collect();
        safe_formula(&rest)
    })
}

/// Только арифметика и несколько безопасных функций: никаких ссылок наружу, строк и DDE.
pub(crate) fn safe_formula(f: &str) -> bool {
    safe_with(f, &[])
}

/// То же для ответа словами: там список считается целиком. В ячейке такая формула молча
/// показала бы только первое значение, поэтому на лист эти функции не пишутся.
pub(crate) fn safe_answer(f: &str) -> bool {
    safe_with(f, &["UNIQUE", "FILTER", "SORT"])
}

/// Длиннее формула одной ячейки не нужна.
const MAX_FORMULA: usize = 500;

fn safe_with(f: &str, more: &[&str]) -> bool {
    const FUNCTIONS: &[&str] = &[
        "SUM",
        "AVERAGE",
        "MIN",
        "MAX",
        "COUNT",
        "ROUND",
        "IF",
        "MEDIAN",
        "IFERROR",
        "ABS",
        "COUNTIF",
        "COUNTIFS",
        "SUMIF",
        "SUMIFS",
        "AVERAGEIF",
        "LARGE",
        "SMALL",
        "RANK",
        "DATE",
        "YEAR",
        "MONTH",
        "DAY",
        "TODAY",
        "AND",
        "OR",
        "NOT",
        "COUNTA",
        "COUNTBLANK",
        "AVERAGEIFS",
        "MAXIFS",
        "MINIFS",
        "SUMPRODUCT",
        "PRODUCT",
        "VLOOKUP",
        "HLOOKUP",
        "XLOOKUP",
        "ROW",
        "COLUMN",
        "INDEX",
        "MATCH",
        "CHOOSE",
        "LEFT",
        "RIGHT",
        "MID",
        "LEN",
        "TRIM",
        "UPPER",
        "LOWER",
        "PROPER",
        "CONCATENATE",
        "TEXTJOIN",
        "FIND",
        "SEARCH",
        "SUBSTITUTE",
        "TEXT",
        "VALUE",
        "ISNUMBER",
        "ISBLANK",
        "IFS",
        "ROUNDUP",
        "ROUNDDOWN",
        "INT",
        "MOD",
        "CEILING",
        "FLOOR",
        "POWER",
        "SQRT",
        "WEEKDAY",
        "EOMONTH",
        "EDATE",
        "DATEDIF",
        "NETWORKDAYS",
        "PMT",
        "IPMT",
        "PPMT",
        "PV",
        "FV",
        "NPV",
        "NPER",
        "RATE",
        "IRR",
        "WORKDAY",
        "WORKDAY.INTL",
        "NETWORKDAYS.INTL",
        "WEEKNUM",
        "ISOWEEKNUM",
        "DAYS",
        "DAYS360",
        "YEARFRAC",
        "TIME",
        "HOUR",
        "MINUTE",
        "SECOND",
        "NOW",
        "DATEVALUE",
        "TIMEVALUE",
        "NUMBERVALUE",
        "SIGN",
        "EVEN",
        "ODD",
        "MROUND",
        "QUOTIENT",
        "TRUNC",
        "EXP",
        "LN",
        "LOG",
        "LOG10",
        "PI",
        "SUMSQ",
        "ROWS",
        "COLUMNS",
        "LOOKUP",
        "XMATCH",
        "SUBTOTAL",
        "AGGREGATE",
        "STDEV",
        "STDEV.S",
        "STDEV.P",
        "VAR",
        "VAR.S",
        "VAR.P",
        "PERCENTILE",
        "PERCENTILE.INC",
        "PERCENTRANK",
        "PERCENTRANK.INC",
        "QUARTILE",
        "QUARTILE.INC",
        "RANK.EQ",
        "RANK.AVG",
        "MODE",
        "GEOMEAN",
        "CORREL",
        "SLOPE",
        "INTERCEPT",
        "FORECAST",
        "ISTEXT",
        "ISERROR",
        "ISERR",
        "ISNA",
        "ISEVEN",
        "ISODD",
        "IFNA",
        "SWITCH",
        "XOR",
        "N",
        "NA",
        "CLEAN",
        "EXACT",
        "REPT",
        "REPLACE",
        "CHAR",
        "CODE",
        "CONCAT",
        "FIXED",
        "CEILING.MATH",
        "FLOOR.MATH",
        "CUMIPMT",
        "CUMPRINC",
        "SLN",
        "DB",
        "DDB",
        "XIRR",
        "XNPV",
        "MIRR",
        "EFFECT",
        "NOMINAL",
    ];
    let Some(body) = f.strip_prefix('=') else {
        return false;
    };
    // Слова в кавычках — просто текст («дорого»): проверяется всё вокруг них.
    if body.chars().count() > MAX_FORMULA || body.matches('"').count() % 2 != 0 {
        return false;
    }
    let body: String = body.split('"').step_by(2).collect::<Vec<_>>().join("0");
    let allowed =
        // {"январь","февраль"} это готовый список значений внутри формулы.
        |c: char| c.is_ascii_uppercase() || c.is_ascii_digit() || "$:+-*/(),.%<>=&^{} ".contains(c);
    if body.is_empty() || !body.chars().all(allowed) {
        return false;
    }
    // Каждое слово перед «(» — функция из списка, прочие слова — адреса ячеек.
    let mut rest = body.as_str();
    while let Some(start) = rest.find(|c: char| c.is_ascii_uppercase()) {
        let tail = &rest[start..];
        let end = tail
            .find(|c: char| !(c.is_ascii_uppercase() || c.is_ascii_digit() || "$.".contains(c)))
            .unwrap_or(tail.len());
        let word = &tail[..end];
        let ok = if tail[end..].starts_with('(') {
            FUNCTIONS.contains(&word) || more.contains(&word)
        } else {
            matches!(word, "TRUE" | "FALSE") || cell_ref(&word.replace('$', "")).is_some()
        };
        if !ok {
            return false;
        }
        rest = &tail[end..];
    }
    true
}
