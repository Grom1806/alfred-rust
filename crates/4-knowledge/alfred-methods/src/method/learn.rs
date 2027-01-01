//! Обобщение: откуда в операциях взялось каждое значение.

use serde_json::{Map, Value};

use super::bind::{money, money_of, turned};
use super::{At, Col, Method, Node, Piece, Refuse, Row, Step, Turn};
use crate::formula::{Bit, CellRef, address, bits};
use crate::phrase::{LIMITS, Spot, Word, column, words};
use crate::table::{Table, low};

/// Больше операций в приёме не держим.
const MAX_OPS: usize = 12;
/// Числа формул, которые ничего не говорят о данных: ноль, единица, месяцы, проценты, тысячи.
const PLAIN_NUMBERS: [&str; 6] = ["0", "1", "2", "12", "100", "1000"];
/// Подписи, которые не зависят от содержимого.
const LABELS: [&str; 8] = [
    "итого",
    "всего",
    "total",
    "сумма",
    "среднее",
    "минимум",
    "максимум",
    "количество",
];
/// Удаление и сдвиг строк хозяина выбираются по содержимому, поэтому всегда идут через мозг.
const NEVER: [&str; 6] = [
    "delete_rows",
    "delete_columns",
    "insert_rows",
    "insert_columns",
    "cannot",
    "cannot_see",
];

/// Можно ли повторять эту операцию вслепую.
pub(super) fn allowed(op: &str) -> bool {
    !NEVER.contains(&op)
}

/// Что известно о показанном деле.
struct Shown<'a> {
    table: &'a Table,
    words: Vec<Word>,
    /// Столбцы, названные в просьбе: номер роли это место в списке.
    said: Vec<u32>,
    /// Числа просьбы без повторов.
    numbers: Vec<String>,
    /// Свои слова хозяина: начало и конец в словах просьбы.
    own: Vec<(usize, usize)>,
    used: Vec<bool>,
}

/// Обобщить удачное дело: просьба, таблица до него и ответ мозга (`{"name":…,"ops":[…]}`).
///
/// # Errors
/// [`Refuse`]: хоть одно значение не объяснилось или операцию нельзя повторять вслепую.
pub fn learn(request: &str, table: &Table, reply: &str) -> Result<Method, Refuse> {
    if !table.sound() || table.first == table.last {
        return Err(Refuse::Table);
    }
    let reply: Value = serde_json::from_str(reply).map_err(|_| Refuse::Reply)?;
    let ops = reply
        .get("ops")
        .and_then(Value::as_array)
        .filter(|ops| !ops.is_empty() && ops.len() <= MAX_OPS + table.columns.len())
        .ok_or(Refuse::Reply)?;
    let ops: Vec<&Map<String, Value>> = ops
        .iter()
        .map(|op| op.as_object().ok_or(Refuse::Reply))
        .collect::<Result<_, _>>()?;
    if ops.first().and_then(|op| kind_of(op)) != Some("on_sheet") {
        return Err(Refuse::Operation);
    }
    let words = words(request);
    let mut numbers: Vec<String> = Vec::new();
    for n in words.iter().filter_map(Word::number) {
        if !numbers.iter().any(|x| x == n) {
            numbers.push(n.to_owned());
        }
    }
    let mut shown = Shown {
        table,
        used: vec![false; numbers.len()],
        words,
        said: Vec::new(),
        numbers,
        own: Vec::new(),
    };
    shown.find_own(&ops);
    let spots = shown.spots();
    let mut steps = Vec::new();
    let mut at = 0;
    while at < ops.len() {
        let run = shown.run(&ops[at..]);
        if run > 0 {
            steps.push(shown.step(ops[at], true)?);
            at += run;
        } else {
            steps.push(shown.step(ops[at], false)?);
            at += 1;
        }
    }
    if steps.len() > MAX_OPS || steps.len() < 2 {
        return Err(Refuse::Reply);
    }
    if shown.used.contains(&false) {
        return Err(Refuse::Unused);
    }
    let method = Method {
        money: ops.iter().find_map(|op| {
            let mut formats = ["format", "number_format"]
                .iter()
                .filter_map(|f| op.get(*f)?.as_str());
            formats.find_map(money_of).map(str::to_owned)
        }),
        kinds: shown
            .said
            .iter()
            .enumerate()
            .map(|(n, c)| {
                let matters = steps.iter().any(|s| s.minds(n));
                table.at(*c).map(|c| c.kind).filter(|_| matters)
            })
            .collect(),
        spots,
        steps,
    };
    if !method.ordinary() {
        return Err(Refuse::Word);
    }
    // Приём обязан воспроизвести показанное и понимать собственную просьбу однозначно.
    match method.bind(request, table) {
        Ok(again) if same_ops(&again, &ops) => Ok(method),
        _ => Err(Refuse::Ambiguous),
    }
}

/// Операции совпали; место диаграммы и её подпись приём пишет по-своему.
fn same_ops(again: &str, ops: &[&Map<String, Value>]) -> bool {
    let Ok(again) = serde_json::from_str::<Value>(again) else {
        return false;
    };
    let plain = |op: &Map<String, Value>| {
        let mut op = op.clone();
        if kind_of(&op) == Some("chart") {
            for free in ["x", "y", "title"] {
                op.remove(free);
            }
        }
        op.into_iter()
            .map(|(k, v)| (k, v.as_f64().map_or(v, Value::from)))
            .collect::<Map<_, _>>()
    };
    again["ops"].as_array().is_some_and(|a| {
        a.len() == ops.len()
            && a.iter()
                .zip(ops)
                .all(|(a, b)| a.as_object().is_some_and(|a| plain(a) == plain(b)))
    })
}

fn kind_of(op: &Map<String, Value>) -> Option<&str> {
    op.get("op").and_then(Value::as_str)
}

/// Все строки операции: подписи и тексты, где могут стоять слова хозяина.
fn texts<'a>(value: &'a Value, out: &mut Vec<&'a str>) {
    match value {
        Value::String(s) if s.starts_with('=') => out.extend(
            bits(s)
                .unwrap_or_default()
                .into_iter()
                .filter_map(|b| match b {
                    Bit::Quoted(q) => Some(q),
                    _ => None,
                }),
        ),
        Value::String(s) => out.push(s),
        Value::Array(list) => list.iter().for_each(|v| texts(v, out)),
        _ => {}
    }
}

impl Shown<'_> {
    /// Где в операциях стоят собственные слова хозяина: название нового столбца, искомое слово.
    /// Слова, которые есть шапка таблицы, это столбец, а не свои слова.
    fn find_own(&mut self, ops: &[&Map<String, Value>]) {
        let mut found = Vec::new();
        for op in ops {
            for field in [
                "values", "text", "title", "header", "value", "formula", "name",
            ] {
                if let Some(value) = op.get(field) {
                    texts(value, &mut found);
                }
            }
        }
        for text in found {
            if self.table.titled(text).is_some() {
                continue;
            }
            if let Some(span) = self.said_as(text)
                && !self.own.iter().any(|o| o.0 < span.1 && span.0 < o.1)
            {
                self.own.push(span);
            }
        }
        self.own.sort_unstable();
    }

    /// Где эти слова стоят в просьбе подряд; числа своими словами не считаются.
    fn said_as(&self, text: &str) -> Option<(usize, usize)> {
        let text: Vec<String> = words(text).into_iter().map(|w| w.low).collect();
        if text.iter().any(|w| LIMITS.contains(&&**w)) {
            return None;
        }
        if text.is_empty() || (text.len() == 1 && text[0].starts_with(|c: char| c.is_ascii_digit()))
        {
            return None;
        }
        let at = self
            .words
            .windows(text.len())
            .position(|w| w.iter().zip(&text).all(|(a, b)| a.low == *b))?;
        Some((at, at + text.len()))
    }

    /// Просьба как образец; по пути собираются названные столбцы.
    fn spots(&mut self) -> Vec<Spot> {
        let mut spots = Vec::new();
        let mut at = 0;
        while at < self.words.len() {
            if let Some(n) = self.own.iter().position(|o| o.0 == at) {
                let (from, to) = self.own[n];
                spots.push(Spot::Own(n, to - from));
                at = self.own[n].1;
                continue;
            }
            if let Some(n) = self.words[at].number() {
                let n = self.numbers.iter().position(|x| x == n).unwrap_or(0);
                spots.push(Spot::Number(n));
                at += 1;
                continue;
            }
            let stop = self
                .own
                .iter()
                .map(|o| o.0)
                .find(|o| *o > at)
                .unwrap_or(self.words.len());
            let named = (at + 1..=stop.min(at + 4))
                .rev()
                .find_map(|to| Some((to, column(&self.words[at..to], self.table)?)));
            if let Some((to, index)) = named {
                let n = self
                    .said
                    .iter()
                    .position(|c| *c == index)
                    .unwrap_or_else(|| {
                        self.said.push(index);
                        self.said.len() - 1
                    });
                spots.push(Spot::Column(n));
                at = to;
            } else {
                spots.push(Spot::Word(self.words[at].low.clone()));
                at += 1;
            }
        }
        spots
    }

    /// Сколько операций подряд делают одно и то же со всеми числовыми столбцами, если их
    /// несколько и в просьбе они не названы.
    fn run(&self, ops: &[&Map<String, Value>]) -> usize {
        let Some(all) = self.table.numbers() else {
            return 0;
        };
        let all: Vec<&str> = all.iter().map(|c| &*c.name).collect();
        let field = |op: &Map<String, Value>| op.get("column").and_then(Value::as_str).map(low);
        let rest = |op: &Map<String, Value>| {
            let mut op = op.clone();
            op.remove("column");
            op
        };
        let fits = all.len() >= 2
            && ops.len() >= all.len()
            && all.iter().zip(ops).all(|(name, op)| {
                field(op) == Some(low(name)) && rest(op) == rest(ops[0]) && self.unsaid(name)
            });
        if fits { all.len() } else { 0 }
    }

    fn unsaid(&self, title: &str) -> bool {
        self.table
            .titled(title)
            .is_some_and(|c| !self.said.contains(&c.index))
    }

    fn step(&mut self, op: &Map<String, Value>, each: bool) -> Result<Step, Refuse> {
        let kind = kind_of(op).ok_or(Refuse::Reply)?.to_owned();
        if !allowed(&kind) {
            return Err(Refuse::Operation);
        }
        let mut fields = Vec::with_capacity(op.len());
        for (name, value) in op {
            let node = if each && name == "column" {
                Node::Text(vec![Piece::Title(Col::Each)])
            } else {
                self.field(&kind, name, value)?
            };
            fields.push((name.clone(), node));
        }
        Ok(Step { each, fields })
    }

    fn field(&mut self, op: &str, name: &str, value: &Value) -> Result<Node, Refuse> {
        let keep = || Ok(Node::Keep(value.clone()));
        if value.is_null() || value.is_boolean() {
            return keep();
        }
        match (name, value) {
            // Валюта и слова в формате пришли из этой таблицы, если хозяин их не называл.
            ("format" | "number_format", Value::String(s))
                if s.contains('"') && money_of(s).is_none()
                    || money_of(s).is_some_and(|m| money(&self.words) != Some(m)) =>
            {
                Err(Refuse::Unexplained)
            }
            // Вид, правило и оформление: от данных не зависят.
            (
                "op" | "type" | "style" | "rule" | "func" | "align" | "color" | "number_format"
                | "format" | "chart" | "fill",
                Value::String(_),
            )
            | ("w" | "h", Value::Number(_)) => keep(),
            ("x", Value::Number(_)) if op == "chart" => Ok(Node::Beside),
            ("y", Value::Number(_)) if op == "chart" => Ok(Node::Keep(Value::from(20))),
            ("rows", Value::Number(n)) if op == "freeze" => {
                if n.as_u64() == Some(u64::from(self.table.head)) {
                    Ok(Node::Row(Row::Head))
                } else if n.as_u64() == Some(0) {
                    keep()
                } else {
                    Err(Refuse::Unexplained)
                }
            }
            ("cols", Value::Number(n)) if n.as_u64() == Some(0) => keep(),
            ("column" | "by" | "before" | "times", Value::String(s)) => {
                self.title(s).map(|p| Node::Text(vec![p]))
            }
            ("columns", Value::Array(list)) => self.titles(list),
            ("range", Value::String(s)) if op == "chart" => match self.plot(s) {
                Some(n) => Ok(Node::Plot(n)),
                // Столбцы названы, а в диапазоне вся таблица: лишнее мозг добавил сам.
                None => match self.place(name, s)? {
                    Node::Text(p)
                        if !self.said.is_empty()
                            && matches!(p.first(), Some(Piece::Cell(at)) if at.col == Col::First) =>
                    {
                        Err(Refuse::Unexplained)
                    }
                    node => Ok(node),
                },
            },
            ("range" | "at", Value::String(s)) => self.place(name, s),
            // Цвета рядов выбраны на вкус и от данных не зависят.
            ("colors", Value::Array(list)) if list.iter().all(Value::is_string) => keep(),
            ("formula", Value::String(s)) => self.formula(s),
            ("title", Value::String(s)) if op == "chart" => Ok(Node::Text(self.caption(s)?)),
            ("text" | "header" | "title" | "name", Value::String(s)) => {
                Ok(Node::Text(vec![self.label(s)?]))
            }
            ("value", _) => self.sought(value),
            ("values", Value::Array(rows)) => rows
                .iter()
                .map(|row| {
                    row.as_array()
                        .ok_or(Refuse::Reply)?
                        .iter()
                        .map(|cell| match cell {
                            Value::Null => Ok(Node::Keep(Value::Null)),
                            Value::String(s) if s.starts_with('=') => self.formula(s),
                            Value::String(s) => Ok(Node::Text(vec![self.label(s)?])),
                            _ => Err(Refuse::Unexplained),
                        })
                        .collect::<Result<_, _>>()
                        .map(Node::List)
                })
                .collect::<Result<_, _>>()
                .map(Node::List),
            _ => Err(Refuse::Field),
        }
    }

    /// Шапка столбца: названного или только что добавленного.
    fn title(&self, title: &str) -> Result<Piece, Refuse> {
        match self.table.titled(title) {
            Some(c) => self
                .said
                .iter()
                .position(|s| *s == c.index)
                .map(|n| Piece::Title(Col::Said(n)))
                .ok_or(Refuse::Unexplained),
            None => self.own(title).ok_or(Refuse::Unexplained),
        }
    }

    fn titles(&self, list: &[Value]) -> Result<Node, Refuse> {
        let names: Vec<String> = list
            .iter()
            .map(|v| v.as_str().map(low).ok_or(Refuse::Reply))
            .collect::<Result<_, _>>()?;
        let numbers = self.table.numbers().unwrap_or_default();
        let numbers: Vec<String> = numbers.iter().map(|c| low(&c.name)).collect();
        if names.len() >= 2 && names == numbers && names.iter().all(|n| self.unsaid(n)) {
            return Ok(Node::Numbers);
        }
        names
            .iter()
            .map(|n| self.title(n).map(|p| Node::Text(vec![p])))
            .collect::<Result<_, _>>()
            .map(Node::List)
    }

    fn own(&self, text: &str) -> Option<Piece> {
        let span = self.said_as(text)?;
        let n = self.own.iter().position(|o| *o == span)?;
        let big = text.chars().next().is_some_and(char::is_uppercase);
        Some(Piece::Own(n, big))
    }

    /// Подпись: слова хозяина, шапка столбца или слово, не зависящее от данных.
    fn label(&self, text: &str) -> Result<Piece, Refuse> {
        if let Some(own) = self.own(text) {
            return Ok(own);
        }
        if self.table.titled(text).is_some() {
            return self.title(text);
        }
        if LABELS.contains(&&*low(text)) {
            return Ok(Piece::Raw(text.to_owned()));
        }
        Err(Refuse::Unexplained)
    }

    /// Название диаграммы мозг сочиняет: вместо него слова хозяина или названия столбцов.
    fn caption(&self, text: &str) -> Result<Vec<Piece>, Refuse> {
        if let Some(own) = self.own(text) {
            return Ok(vec![own]);
        }
        let mut out = Vec::new();
        for n in (0..self.said.len()).rev() {
            if !out.is_empty() {
                out.push(Piece::Raw(": ".to_owned()));
            }
            out.push(Piece::Title(Col::Said(n)));
        }
        if out.is_empty() {
            return Err(Refuse::Unexplained);
        }
        Ok(out)
    }

    /// С чем сравнивают: число из просьбы или слова хозяина.
    fn sought(&mut self, value: &Value) -> Result<Node, Refuse> {
        match value {
            Value::Number(n) => {
                let (n, turn) = self
                    .number(&n.to_string(), false)?
                    .ok_or(Refuse::Unexplained)?;
                Ok(Node::Number(n, turn))
            }
            Value::String(s) => {
                let plain = s.strip_suffix('%').unwrap_or(s);
                if plain.parse::<f64>().is_ok() {
                    let (n, turn) = self.number(plain, false)?.ok_or(Refuse::Unexplained)?;
                    let mut out = vec![Piece::Number(n, turn)];
                    if plain.len() < s.len() {
                        out.push(Piece::Raw("%".to_owned()));
                    }
                    return Ok(Node::Text(out));
                }
                Ok(Node::Text(vec![self.own(s).ok_or(Refuse::Unexplained)?]))
            }
            _ => Err(Refuse::Unexplained),
        }
    }

    /// Откуда в просьбе это число. `None`: обычное число формулы (`loose`).
    fn number(&mut self, text: &str, loose: bool) -> Result<Option<(usize, Turn)>, Refuse> {
        let value: f64 = text.parse().map_err(|_| Refuse::Reply)?;
        let mut hits = Vec::new();
        for (n, said) in self.numbers.iter().enumerate() {
            for turn in [Turn::Same, Turn::Share, Turn::More, Turn::Less] {
                // Доли только у процентов: «20 процентов», «20%».
                let percent = self.words.windows(2).any(|w| {
                    w[0].number() == Some(said) && w[1].low.starts_with("процент")
                        || w[0].number() == Some(said) && w[1].low.starts_with("percent")
                });
                if (turn == Turn::Same || percent)
                    && turned(said, turn).is_some_and(|x| (x - value).abs() < 1e-9)
                {
                    hits.push((n, turn));
                }
            }
        }
        let plain = loose && PLAIN_NUMBERS.contains(&text);
        match (hits.as_slice(), plain) {
            ([], true) => Ok(None),
            ([hit], false) => {
                self.used[hit.0] = true;
                Ok(Some(*hit))
            }
            ([], false) => Err(Refuse::Unexplained),
            _ => Err(Refuse::Ambiguous),
        }
    }

    fn row(&self, row: u32) -> Option<Row> {
        let t = self.table;
        match row {
            r if r == t.head => Some(Row::Head),
            r if r == t.first => Some(Row::First),
            r if r == t.last => Some(Row::Last),
            r if r > t.end && r <= t.end + 3 => Some(Row::Below(r - t.end)),
            _ => None,
        }
    }

    /// Столбец одиночной ссылки: названный или новый за таблицей. Неназванный столбец таблицы
    /// мозг выбрал по смыслу данных, это не роль.
    fn col(&self, col: u32) -> Option<Col> {
        if let Some(n) = self.said.iter().position(|c| *c == col) {
            return Some(Col::Said(n));
        }
        let right = self.table.right();
        (col > right && col <= right + 5).then(|| Col::Next(col - right))
    }

    fn at(&self, cell: CellRef) -> Option<At> {
        Some(At {
            col: self.col(cell.col)?,
            row: self.row(cell.row)?,
            fixed_col: cell.fixed_col,
            fixed_row: cell.fixed_row,
        })
    }

    /// Диапазон: по всей ширине таблицы или по одному столбцу. Строки целиком: шапка, данные или
    /// всё вместе. Кусок данных выбран по содержимому.
    fn span(&self, from: CellRef, to: CellRef, formula: bool) -> Option<(At, At)> {
        let t = self.table;
        let rows = (self.row(from.row)?, self.row(to.row)?);
        let growing = formula && rows == (Row::First, Row::First) && from.fixed_row != to.fixed_row;
        if !(growing
            || matches!(
                rows,
                (Row::Head, Row::Head | Row::Last) | (Row::First, Row::Last)
            )
            || matches!(rows, (Row::Below(a), Row::Below(b)) if a == b))
        {
            return None;
        }
        let whole = from.col == t.left() && to.col >= t.right() && from.col != to.col;
        // Названы оба края: это они или вся таблица, по одному показу не понять.
        if whole && self.said.contains(&from.col) && self.said.contains(&to.col) {
            return None;
        }
        let cols = if whole {
            let to = if to.col == t.right() {
                Col::Last
            } else {
                self.col(to.col)?
            };
            (Col::First, to)
        } else {
            let pair = (self.col(from.col)?, self.col(to.col)?);
            // Два названных столбца рядом здесь могут стоять врозь в другой таблице; это сверит
            // привязка.
            pair
        };
        let make = |cell: CellRef, col, row| At {
            col,
            row,
            fixed_col: cell.fixed_col,
            fixed_row: cell.fixed_row,
        };
        Some((make(from, cols.0, rows.0), make(to, cols.1, rows.1)))
    }

    /// Роль единственного названного столбца, если диаграмма построена по нему с подписями.
    fn plot(&self, range: &str) -> Option<usize> {
        let [column] = self.said.as_slice() else {
            return None;
        };
        let plain = range.replace(['$', ' '], "");
        (self.table.plotted(*column)? == plain).then_some(0)
    }

    fn place(&self, field: &str, text: &str) -> Result<Node, Refuse> {
        let plain = text.replace('$', "");
        let (from, to) = address(&plain).ok_or(Refuse::Unexplained)?;
        if let Some(to) = to {
            let (a, b) = self.span(from, to, false).ok_or(Refuse::Unexplained)?;
            let colon = Piece::Raw(":".to_owned());
            return Ok(Node::Text(vec![Piece::Cell(a), colon, Piece::Cell(b)]));
        }
        let at = self.at(from).ok_or(Refuse::Unexplained)?;
        // Одна ячейка среди данных выбрана по содержимому; писать можно в шапку нового столбца,
        // в его первую строку и под таблицу.
        let new = matches!(at.col, Col::Next(_)) && at.row != Row::Last;
        let header = field == "range" && at.row == Row::Head;
        if !(new || header || matches!(at.row, Row::Below(_))) {
            return Err(Refuse::Unexplained);
        }
        Ok(Node::Text(vec![Piece::Cell(at)]))
    }

    fn formula(&mut self, text: &str) -> Result<Node, Refuse> {
        let mut out: Vec<Piece> = Vec::new();
        let raw = |out: &mut Vec<Piece>, s: &str| {
            if let Some(Piece::Raw(last)) = out.last_mut() {
                last.push_str(s);
            } else {
                out.push(Piece::Raw(s.to_owned()));
            }
        };
        for bit in bits(text).ok_or(Refuse::Unexplained)? {
            match bit {
                Bit::Raw(s) => raw(&mut out, s),
                Bit::Number(n) => match self.number(n, true)? {
                    Some((n, turn)) => out.push(Piece::Number(n, turn)),
                    None => raw(&mut out, n),
                },
                Bit::Quoted("") => raw(&mut out, "\"\""),
                Bit::Quoted(q) => {
                    raw(&mut out, "\"");
                    out.push(self.own(q).ok_or(Refuse::Unexplained)?);
                    raw(&mut out, "\"");
                }
                Bit::Cell(cell) => {
                    let at = self.at(cell).ok_or(Refuse::Unexplained)?;
                    if at.row != Row::First {
                        return Err(Refuse::Unexplained);
                    }
                    out.push(Piece::Cell(at));
                }
                Bit::Span(from, to) => {
                    let (a, b) = self.span(from, to, true).ok_or(Refuse::Unexplained)?;
                    out.push(Piece::Cell(a));
                    raw(&mut out, ":");
                    out.push(Piece::Cell(b));
                }
            }
        }
        Ok(Node::Text(out))
    }
}
