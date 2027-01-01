//! Счёт формул таблицы на столе: ровно те, которыми мозг макета считает столбцы и итоги.
//!
//! Настоящий Excel показывает мозгу числа, а не записанные формулы. Чего здесь нет, честно не
//! считается, и в карте остаётся сама формула: выдуманное число подвело бы и мозг, и судью.

use std::cell::Cell;
use std::fmt::Write as _;

/// Глубже ссылки не идут: дальше это круг. Нарастающий остаток ссылается на строку выше, поэтому
/// таблица в сотню строк обязана помещаться.
const DEPTH: u16 = 200;
/// Столько ячеек читается ради одной: ссылки, расходящиеся надвое, иначе считались бы вечно.
const READS: u32 = 20_000;

/// Значение ячейки или части формулы.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Value {
    Number(f64),
    /// День по счёту Excel. Отдельно от чисел: стоять по порядку он обязан, а показан быть датой.
    Day(i64),
    Text(String),
    Is(bool),
    Empty,
}

impl Value {
    /// Записанное в ячейке, как его понял бы Excel.
    pub(super) fn of(text: &str) -> Self {
        let text = text.trim();
        if text.is_empty() {
            return Self::Empty;
        }
        if let Some(day) = day(text) {
            return Self::Day(day);
        }
        if let Some(Self::Number(n)) = text.strip_suffix('%').map(Self::of) {
            return Self::Number(n / 100.0);
        }
        let plain = text
            .replace([' ', '\u{a0}', '\u{202f}'], "")
            .replace(',', ".");
        let is_number = plain.starts_with(|c: char| c.is_ascii_digit() || c == '-');
        let number = plain.parse::<f64>().ok().filter(|_| is_number);
        number.map_or_else(|| Self::Text(text.to_owned()), Self::Number)
    }

    pub(super) fn number(&self) -> Option<f64> {
        match self {
            Self::Number(n) => Some(*n),
            #[allow(clippy::cast_precision_loss)] // дней до 9999 года меньше трёх миллионов
            Self::Day(day) => Some(*day as f64),
            Self::Is(yes) => Some(f64::from(u8::from(*yes))),
            Self::Empty => Some(0.0),
            Self::Text(_) => None,
        }
    }

    fn is_true(&self) -> Option<bool> {
        self.number().map(|n| n != 0.0)
    }

    pub(super) fn text(&self) -> String {
        match self {
            // До четырёх знаков: хвост двоичной дроби ни к чему.
            Self::Number(n) => {
                let text = format!("{n:.4}");
                let text = text.trim_end_matches('0').trim_end_matches('.');
                if text == "-0" { "0" } else { text }.to_owned()
            }
            Self::Day(day) => {
                let (d, m, y) = date(*day);
                format!("{d:02}.{m:02}.{y}")
            }
            Self::Text(text) => text.clone(),
            Self::Is(true) => "ИСТИНА".to_owned(),
            Self::Is(false) => "ЛОЖЬ".to_owned(),
            Self::Empty => String::new(),
        }
    }

    /// Порядок, в котором Excel сравнивает: числа раньше слов, слова без учёта регистра.
    pub(super) fn order(&self, other: &Self) -> std::cmp::Ordering {
        match (self, other) {
            (Self::Text(a), Self::Text(b)) => a.to_lowercase().cmp(&b.to_lowercase()),
            (Self::Text(a), Self::Empty) | (Self::Empty, Self::Text(a)) if a.is_empty() => {
                std::cmp::Ordering::Equal
            }
            (Self::Text(_), _) => std::cmp::Ordering::Greater,
            (_, Self::Text(_)) => std::cmp::Ordering::Less,
            (a, b) => a
                .number()
                .unwrap_or(0.0)
                .total_cmp(&b.number().unwrap_or(0.0)),
        }
    }
}

/// Первый день нашего счёта у Excel: 30.12.1899 это ноль.
const EPOCH: i64 = days(30, 12, 1899);

/// Дней от начала эры до этой даты; март первый месяц, чтобы високосный день был последним.
const fn days(d: i64, m: i64, y: i64) -> i64 {
    let (m, y) = if m > 2 { (m - 3, y) } else { (m + 9, y - 1) };
    365 * y + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + d - 1
}

/// `05.02.2026` днём по счёту Excel. Несуществующая дата остаётся словом.
fn day(text: &str) -> Option<i64> {
    let mut parts = text.split('.').map(|part| {
        let is_number = part.bytes().all(|b| b.is_ascii_digit());
        part.parse::<i64>().ok().filter(|_| is_number)
    });
    let (d, m, y) = (parts.next()??, parts.next()??, parts.next()??);
    let is_whole = parts.next().is_none() && (1900..=9999).contains(&y);
    let is_real = is_whole && (1..=12).contains(&m) && (1..=31).contains(&d);
    let day = is_real.then(|| days(d, m, y) - EPOCH)?;
    (date(day) == (d, m, y)).then_some(day)
}

fn date(day: i64) -> (i64, i64, i64) {
    let day = day + EPOCH;
    // Год с запасом, дальше шаг назад или вперёд к верному.
    let mut y = day * 400 / 146_097;
    while days(1, 3, y + 1) <= day {
        y += 1;
    }
    while days(1, 3, y) > day {
        y -= 1;
    }
    let left = day - days(1, 3, y);
    let m = (5 * left + 2) / 153;
    let d = left - (153 * m + 2) / 5 + 1;
    if m < 10 {
        (d, m + 3, y)
    } else {
        (d, m - 9, y + 1)
    }
}

/// Столбец и строка, с единицы.
pub(super) type At = (u32, u32);

/// `$B$12`; возвращает место и сколько знаков прочитано.
pub(super) fn address(text: &str) -> Option<(At, usize)> {
    let bytes = text.as_bytes();
    let mut i = usize::from(bytes.first() == Some(&b'$'));
    let (mut col, start) = (0_u32, i);
    while let Some(c) = bytes.get(i).filter(|c| c.is_ascii_alphabetic()) {
        col = col
            .checked_mul(26)?
            .checked_add(u32::from(c.to_ascii_uppercase() - b'A') + 1)?;
        i += 1;
    }
    if i == start || i - start > 3 {
        return None;
    }
    i += usize::from(bytes.get(i) == Some(&b'$'));
    let digits = bytes[i..].iter().take_while(|c| c.is_ascii_digit()).count();
    let row = text.get(i..i + digits)?.parse().ok().filter(|r| *r > 0)?;
    Some(((col, row), i + digits))
}

/// `B2:D9` или одна ячейка.
pub(super) fn range(text: &str) -> Option<(At, At)> {
    let text = text.trim();
    let (a, read) = address(text)?;
    let Some(rest) = text[read..].strip_prefix(':') else {
        return (read == text.len()).then_some((a, a));
    };
    let (b, more) = address(rest)?;
    let corners = ((a.0.min(b.0), a.1.min(b.1)), (a.0.max(b.0), a.1.max(b.1)));
    (more == rest.len()).then_some(corners)
}

/// Та же формула, перенесённая на `cols` столбцов и `rows` строк: ссылки без `$` сдвигаются.
pub(super) fn shifted(formula: &str, cols: u32, rows: u32) -> String {
    let mut out = String::new();
    let mut rest = formula;
    let mut before = ' ';
    while let Some(c) = rest.chars().next() {
        if c == '"' {
            let end = rest[1..].find('"').map_or(rest.len(), |e| e + 2);
            out.push_str(&rest[..end]);
            rest = &rest[end..];
            before = '"';
            continue;
        }
        let found = address(rest).filter(|(_, read)| {
            let next = rest[*read..].chars().next();
            !before.is_alphanumeric() && !next.is_some_and(|c| c.is_alphanumeric() || c == '(')
        });
        if let Some(((col, row), read)) = found {
            let own = &rest[..read];
            let is_fixed_col = own.starts_with('$');
            let is_fixed_row = own[1..].contains('$');
            let col = if is_fixed_col { col } else { col + cols };
            let row = if is_fixed_row { row } else { row + rows };
            let (c, r) = (
                if is_fixed_col { "$" } else { "" },
                if is_fixed_row { "$" } else { "" },
            );
            let _ = write!(out, "{c}{}{r}{row}", letters(col));
            before = '0';
            rest = &rest[read..];
            continue;
        }
        out.push(c);
        before = c;
        rest = &rest[c.len_utf8()..];
    }
    out
}

pub(super) fn letters(mut col: u32) -> String {
    let mut out = Vec::new();
    while col > 0 {
        col -= 1;
        out.push(char::from(b'A' + u8::try_from(col % 26).unwrap_or(0)));
        col /= 26;
    }
    out.iter().rev().collect()
}

/// Посчитать ячейку. `None`: такой формулы стол не знает.
pub(super) fn count(raw: &dyn Fn(At) -> String, at: At) -> Option<Value> {
    cell(raw, at, 0, &Cell::new(READS))
}

fn cell(raw: &dyn Fn(At) -> String, at: At, depth: u16, left: &Cell<u32>) -> Option<Value> {
    left.set(left.get().checked_sub(1)?);
    let text = raw(at);
    let Some(formula) = text.strip_prefix('=') else {
        return Some(Value::of(&text));
    };
    if depth > DEPTH {
        return None;
    }
    let mut read = Reader {
        rest: formula,
        raw,
        depth,
        left,
    };
    let value = read.compared()?;
    read.rest.trim().is_empty().then_some(value)
}

struct Reader<'a> {
    rest: &'a str,
    raw: &'a dyn Fn(At) -> String,
    depth: u16,
    left: &'a Cell<u32>,
}

/// Довод функции: ряд ячеек или одно значение.
enum Given {
    Cells(Vec<Value>),
    One(Value),
}

impl Given {
    fn all(self) -> Vec<Value> {
        match self {
            Self::Cells(all) => all,
            Self::One(one) => vec![one],
        }
    }
}

impl Reader<'_> {
    fn takes(&mut self, mark: &str) -> bool {
        let rest = self.rest.trim_start();
        let after = rest.strip_prefix(mark);
        self.rest = after.unwrap_or(rest);
        after.is_some()
    }

    fn compared(&mut self) -> Option<Value> {
        let left = self.joined()?;
        for mark in ["<=", ">=", "<>", "<", ">", "="] {
            if self.takes(mark) {
                let right = self.joined()?;
                return Some(Value::Is(holds(&left, mark, &right)));
            }
        }
        Some(left)
    }

    fn joined(&mut self) -> Option<Value> {
        let mut left = self.sum()?;
        while self.takes("&") {
            let right = self.sum()?;
            left = Value::Text(left.text() + &right.text());
        }
        Some(left)
    }

    fn sum(&mut self) -> Option<Value> {
        let mut left = self.product()?;
        loop {
            let sign: f64 = if self.takes("+") {
                1.0
            } else if self.takes("-") {
                -1.0
            } else {
                return Some(left);
            };
            let right = self.product()?;
            let sum = sign.mul_add(right.number()?, left.number()?);
            // День и число дают день, а два дня число дней между ними.
            let is_day = matches!(left, Value::Day(_)) != matches!(right, Value::Day(_));
            #[allow(clippy::cast_possible_truncation)] // дней немного
            let new = if is_day {
                Value::Day(sum as i64)
            } else {
                Value::Number(sum)
            };
            left = new;
        }
    }

    fn product(&mut self) -> Option<Value> {
        let mut left = self.power()?;
        loop {
            if self.takes("*") {
                left = Value::Number(left.number()? * self.power()?.number()?);
            } else if self.takes("/") {
                let by = self.power()?.number().filter(|by| *by != 0.0)?;
                left = Value::Number(left.number()? / by);
            } else {
                return Some(left);
            }
        }
    }

    fn power(&mut self) -> Option<Value> {
        let mut left = self.one()?;
        while self.takes("%") {
            left = Value::Number(left.number()? / 100.0);
        }
        if self.takes("^") {
            left = Value::Number(left.number()?.powf(self.power()?.number()?));
        }
        Some(left)
    }

    fn one(&mut self) -> Option<Value> {
        if self.takes("-") {
            return Some(Value::Number(-self.power()?.number()?));
        }
        if self.takes("+") {
            return self.one();
        }
        if self.takes("(") {
            let inside = self.compared()?;
            return self.takes(")").then_some(inside);
        }
        if self.takes("\"") {
            let (text, rest) = self.rest.split_once('"')?;
            self.rest = rest;
            return Some(Value::Text(text.to_owned()));
        }
        let digits = self
            .rest
            .bytes()
            .take_while(|b| b.is_ascii_digit() || *b == b'.');
        let digits = digits.count();
        if digits > 0 {
            let (number, rest) = self.rest.split_at(digits);
            self.rest = rest;
            return number.parse().ok().map(Value::Number);
        }
        if let Some((at, read)) = address(self.rest).filter(|(_, read)| {
            !self.rest[*read..].starts_with(|c: char| c.is_alphanumeric() || c == '(' || c == ':')
        }) {
            self.rest = &self.rest[read..];
            return cell(self.raw, at, self.depth + 1, self.left);
        }
        let name = self
            .rest
            .bytes()
            .take_while(u8::is_ascii_alphabetic)
            .count();
        let (name, rest) = self.rest.split_at(name);
        self.rest = rest;
        match &*name.to_uppercase() {
            "TRUE" => return Some(Value::Is(true)),
            "FALSE" => return Some(Value::Is(false)),
            _ => {}
        }
        if !self.takes("(") {
            return None;
        }
        self.function(&name.to_uppercase())
    }

    /// Функция после открытой скобки.
    fn function(&mut self, name: &str) -> Option<Value> {
        let mut given = Vec::new();
        while !self.takes(")") {
            let is_apart = given.is_empty() || self.takes(",") || self.takes(";");
            if !is_apart {
                return None;
            }
            given.push(self.given()?);
        }
        call(name, given)
    }

    fn given(&mut self) -> Option<Given> {
        let rest = self.rest.trim_start();
        let end = rest.find([',', ';', ')']).unwrap_or(rest.len());
        let Some((from, to)) = range(&rest[..end]).filter(|_| rest[..end].contains(':')) else {
            return self.compared().map(Given::One);
        };
        self.rest = &rest[end..];
        let mut all = Vec::new();
        for row in from.1..=to.1 {
            for col in from.0..=to.0 {
                all.push(cell(self.raw, (col, row), self.depth + 1, self.left)?);
            }
        }
        Some(Given::Cells(all))
    }
}

pub(super) fn holds(left: &Value, mark: &str, right: &Value) -> bool {
    let order = left.order(right);
    match mark {
        "<=" => order.is_le(),
        ">=" => order.is_ge(),
        "<>" => order.is_ne(),
        "<" => order.is_lt(),
        ">" => order.is_gt(),
        _ => order.is_eq(),
    }
}

/// Числа, как их берут итоги: слова и пустое не в счёт.
/// С датами итог не считается: показать его числом значило бы соврать.
fn numbers(all: Vec<Given>) -> Option<Vec<f64>> {
    let all = all.into_iter().flat_map(Given::all);
    all.filter_map(|v| match v {
        Value::Number(n) => Some(Some(n)),
        Value::Day(_) => Some(None),
        _ => None,
    })
    .collect()
}

#[allow(clippy::cast_precision_loss)] // строк на столе десятки
fn call(name: &str, given: Vec<Given>) -> Option<Value> {
    let number = |n: f64| Some(Value::Number(n));
    match name {
        "SUM" => number(numbers(given)?.iter().sum()),
        "AVERAGE" => {
            let all = numbers(given)?;
            (!all.is_empty()).then(|| Value::Number(all.iter().sum::<f64>() / all.len() as f64))
        }
        "MIN" => number(numbers(given)?.into_iter().reduce(f64::min).unwrap_or(0.0)),
        "MAX" => number(numbers(given)?.into_iter().reduce(f64::max).unwrap_or(0.0)),
        "COUNT" => number(numbers(given)?.len() as f64),
        "COUNTA" => {
            let all = given.into_iter().flat_map(Given::all);
            number(all.filter(|v| *v != Value::Empty).count() as f64)
        }
        "IF" => {
            let mut all = given.into_iter().map(|g| g.all().pop());
            let is_so = all.next()??.is_true()?;
            let (yes, no) = (all.next()?, all.next().unwrap_or(Some(Value::Is(false))));
            if is_so { yes } else { no }
        }
        "AND" | "OR" => {
            let all: Option<Vec<bool>> = given
                .into_iter()
                .flat_map(Given::all)
                .map(|v| v.is_true())
                .collect();
            let all = all?;
            Some(Value::Is(if name == "AND" {
                all.iter().all(|v| *v)
            } else {
                all.contains(&true)
            }))
        }
        "ROUND" | "ABS" | "INT" => {
            let mut all = given.into_iter().flat_map(Given::all);
            let one = all.next()?.number()?;
            match name {
                "ABS" => number(one.abs()),
                "INT" => number(one.floor()),
                _ => {
                    let by = 10_f64.powf(all.next().map_or(Some(0.0), |v| v.number())?);
                    number((one * by).round() / by)
                }
            }
        }
        "SUMIF" | "COUNTIF" => {
            let mut all = given.into_iter().map(Given::all);
            let (tested, wanted) = (all.next()?, all.next()?.pop()?);
            let added = all.next().unwrap_or_else(|| tested.clone());
            let wanted = wanted.text();
            let mark = ["<=", ">=", "<>", "<", ">", "="];
            let mark = mark.into_iter().find(|m| wanted.starts_with(m));
            let right = Value::of(&wanted[mark.map_or(0, str::len)..]);
            let fits = tested.iter().map(|v| holds(v, mark.unwrap_or("="), &right));
            if name == "COUNTIF" {
                return number(fits.filter(|yes| *yes).count() as f64);
            }
            let taken = fits.zip(&added).filter(|(yes, _)| *yes);
            number(taken.filter_map(|(_, v)| v.number()).sum())
        }
        _ => None,
    }
}
