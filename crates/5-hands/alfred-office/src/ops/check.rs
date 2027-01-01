//! Разбор ответа мозга и проверка пределов, ссылок и формул.

use super::{App, HashSet, MAX_NAME_CHARS, MAX_OPS, MAX_REPLY_BYTES, Op, ParaLook, Spec};

mod formula;
mod op;
mod state;
pub(super) use formula::range_ref;
pub(crate) use formula::{
    OPEN_SHEET, address, cell_ref, on_sheets, safe_across_sheets, safe_answer, safe_formula,
    sheets_named,
};
use formula::{chart_range, sheet_name};

/// Почему задание не принято. Текст годится мозгу для повторной попытки.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum OpsError {
    /// Не JSON нужной формы.
    #[error("not a valid job: {0}")]
    Parse(String),
    /// Нарушен предел или ссылка.
    #[error("op {op}: {why}")]
    Invalid {
        /// Номер операции с нуля.
        op: usize,
        /// Что не так.
        why: &'static str,
    },
    /// Всё задание целиком.
    #[error("{0}")]
    Job(&'static str),
}

/// Вынуть JSON из ответа мозга и проверить его для программы `app`.
pub fn parse_reply(app: App, reply: &str) -> Result<Spec, OpsError> {
    if reply.len() > MAX_REPLY_BYTES {
        return Err(OpsError::Job("reply too large"));
    }
    let (Some(from), Some(to)) = (reply.find('{'), reply.rfind('}')) else {
        return Err(OpsError::Job("no JSON object"));
    };
    let json = reply
        .get(from..=to)
        .ok_or(OpsError::Job("no JSON object"))?;
    let mut value: serde_json::Value = serde_json::from_str(json)
        .or_else(|e| serde_json::from_str(&without_loose_commas(json)).map_err(|_| e))
        .map_err(|e| OpsError::Parse(e.to_string()))?;
    if let Some(ops) = value.get_mut("ops").and_then(|v| v.as_array_mut()) {
        for op in ops {
            *op = flat(op.take());
        }
    }
    // Ответ на вопрос рядом с операциями читает [`crate::answer_text`], просьбу сохранить
    // [`crate::save_request`].
    if let Some(reply) = value.as_object_mut() {
        reply.remove("answer");
        for name in crate::pdf::SAVE_FIELDS {
            reply.remove(name);
        }
    }
    let parse = |e: serde_json::Error| OpsError::Parse(e.to_string());
    // Презентацию мозг задаёт макетами, остальное и точечные правки — операциями.
    let mut spec: Spec = if app == App::PowerPoint && value.get("slides").is_some() {
        crate::layouts::expand_value(value)?
    } else {
        serde_json::from_value(value).map_err(parse)?
    };
    check(app, &spec)?;
    if app == App::PowerPoint {
        spec.ops.iter_mut().for_each(keep_on_slide);
    }
    Ok(spec)
}

/// `{"edit":{"slide":2}}` и `{"type":"move_slide","slide":2}` значат то же, что операция с `op`:
/// мозг путает эти записи. Чужое имя в `type` операцией не станет: разбор его не узнает.
fn flat(value: serde_json::Value) -> serde_json::Value {
    use serde_json::Value;
    match value {
        Value::Object(outer) if outer.len() == 1 && !outer.contains_key("op") => {
            match outer.into_iter().next() {
                Some((name, Value::Object(mut fields))) => {
                    fields.insert("op".to_owned(), Value::String(name));
                    Value::Object(fields)
                }
                Some(pair) => Value::Object([pair].into_iter().collect()),
                None => Value::Null,
            }
        }
        Value::Object(mut fields) if !fields.contains_key("op") => {
            if let Some(name) = fields.remove("type") {
                fields.insert("op".to_owned(), name);
            }
            Value::Object(fields)
        }
        other => other,
    }
}

/// Запятая перед закрывающей скобкой: обмолвка мозга, а не другой смысл. Строки не трогаются.
fn without_loose_commas(json: &str) -> String {
    let mut out = String::with_capacity(json.len());
    let (mut quoted, mut escaped) = (false, false);
    for (at, c) in json.char_indices() {
        if quoted {
            quoted = escaped || c != '"';
            escaped = !escaped && c == '\\';
        } else if c == '"' {
            quoted = true;
        } else if c == ',' && json[at + 1..].trim_start().starts_with([']', '}']) {
            continue;
        }
        out.push(c);
    }
    out
}

/// Одна операция ответа.
pub(super) fn one_op(json: &str) -> Result<Op, serde_json::Error> {
    exact_op(json).or_else(|e| exact_op(&without_loose_commas(json)).map_err(|_| e))
}

fn exact_op(json: &str) -> Result<Op, serde_json::Error> {
    serde_json::from_str(json).or_else(|e| {
        let value: serde_json::Value = serde_json::from_str(json)?;
        let named = value.get("op").is_some();
        // Мозгу возвращается причина по существу, а не «нет поля op» от другой записи.
        serde_json::from_value(flat(value)).map_err(|inner| if named { e } else { inner })
    })
}

/// Всё, что читают, стоит на слайде целиком. Украшения без текста могут выходить за край.
pub(super) fn keep_on_slide(op: &mut Op) {
    let fit = |start: &mut f64, size: &mut f64, limit: f64| {
        *size = size.min(limit);
        *start = start.clamp(0.0, limit - *size);
    };
    let (x, y, w, h) = match op {
        Op::Textbox(t) => (&mut t.x, &mut t.y, &mut t.w, &mut t.h),
        Op::Shape(s) if s.text.is_some() => (&mut s.x, &mut s.y, &mut s.w, &mut s.h),
        Op::Table(t) => match (&mut t.x, &mut t.y, &mut t.w, &mut t.h) {
            (Some(x), Some(y), Some(w), Some(h)) => (x, y, w, h),
            _ => return,
        },
        Op::Chart(c) => match (&mut c.x, &mut c.y, &mut c.w, &mut c.h) {
            (Some(x), Some(y), Some(w), Some(h)) => (x, y, w, h),
            _ => return,
        },
        _ => return,
    };
    fit(x, w, 960.0);
    fit(y, h, 540.0);
}

/// Приговор мозга после сверки «было — стало».
#[derive(Debug, Clone, PartialEq)]
pub struct Verdict {
    /// Просьба выполнена.
    pub ok: bool,
    /// Чего не хватает, словами для хозяина.
    pub why: String,
    /// Чем это исправить; пусто — нечем или предложенное не прошло проверку.
    pub ops: Vec<Op>,
}

/// Разобрать приговор: `{"ok":true}` или `{"ok":false,"why":"…","ops":[…]}`. `None` — не приговор.
#[must_use]
pub fn parse_verdict(reply: &str) -> Option<Verdict> {
    let (from, to) = (reply.find('{')?, reply.rfind('}')?);
    let value: serde_json::Value = serde_json::from_str(reply.get(from..=to)?).ok()?;
    let ok = value.get("ok")?.as_bool()?;
    let why: String = value
        .get("why")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .chars()
        .take(200)
        .collect();
    let ops = value
        .get("ops")
        .filter(|_| !ok)
        .and_then(|ops| serde_json::from_value::<Vec<Op>>(ops.clone()).ok())
        .filter(|ops| !ops.is_empty() && ops.len() <= MAX_OPS)
        .and_then(|ops| {
            let spec = Spec {
                name: String::new(),
                ops,
            };
            check(App::PowerPoint, &spec).ok()?;
            Some(spec.ops)
        })
        .unwrap_or_default();
    Some(Verdict { ok, why, ops })
}

fn slide_number(n: u16) -> Check {
    ensure((1..=500).contains(&n), "bad slide number")
}

pub(super) type Check = Result<(), &'static str>;

pub(super) fn ensure(ok: bool, why: &'static str) -> Check {
    if ok { Ok(()) } else { Err(why) }
}

pub(super) fn check(app: App, spec: &Spec) -> Result<(), OpsError> {
    if spec.ops.is_empty() || spec.ops.len() > MAX_OPS {
        return Err(OpsError::Job("need 1 to 1500 ops"));
    }
    if spec.name.chars().count() > MAX_NAME_CHARS {
        return Err(OpsError::Job("name too long"));
    }
    // Куда идёт дело, решает первая операция.
    if spec.ops.iter().skip(1).any(|o| matches!(o, Op::OnSheet {})) {
        return Err(OpsError::Job("on_sheet must be the first op"));
    }
    // Правки таблицы хозяина идут по шапке: запись по адресам затёрла бы его данные. На его
    // листе по адресам пишут только после on_sheet: занятые ячейки там под защитой.
    if !matches!(spec.ops.first(), Some(Op::OnSheet {}))
        && spec.ops.iter().any(Op::on_owner_table)
        && !spec
            .ops
            .iter()
            .all(|o| o.on_owner_table() || matches!(o, Op::Autofit { .. }))
    {
        return Err(OpsError::Job(
            "add_column, sort, total, format_column and style_table change the owner's table: no other ops except autofit",
        ));
    }
    if !matches!(spec.ops.first(), Some(Op::OnSheet {})) && spec.ops.iter().any(Op::edits_theirs) {
        return Err(OpsError::Job(
            "change, filter, move_column, delete_columns, delete_rows, rename_sheet, copy_sheet, new_sheet, clean, remove_duplicates, summary, title and page work only after on_sheet",
        ));
    }
    let mut state = State::default();
    spec.ops.iter().enumerate().try_for_each(|(op, o)| {
        state
            .op(app, o)
            .map_err(|why| OpsError::Invalid { op, why })
    })
}

#[derive(Default)]
pub(super) struct State<'a> {
    /// Фигуры текущего слайда.
    ids: HashSet<&'a str>,
    slides: usize,
    /// Работа идёт на новом листе книги хозяина.
    fresh: bool,
    /// Сколько их уже начато.
    sheets: usize,
    /// Выбран готовый слайд открытой презентации.
    on: bool,
    chars: usize,
    cells: usize,
}

pub(super) fn hex(s: &str) -> Check {
    let ok = s
        .strip_prefix('#')
        .is_some_and(|h| h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit()));
    ensure(ok, "color must be #RRGGBB")
}

/// Название столбца из шапки: непустое и короткое.
fn header(name: &str) -> Check {
    ensure(
        !name.trim().is_empty() && name.chars().count() <= 60,
        "column must be a header name",
    )
}

fn number_format(format: &str) -> Check {
    let bare = without_marks(format);
    ensure(
        !format.is_empty()
            && format.chars().count() <= 100
            && bare.chars().count() <= 40
            && !bare.contains(['[', '!', '|', '=']),
        "bad number format",
    )
}

/// Вид без пометок в скобках: валюты и языка («[$€-407]», «[$-FC19]») и цвета («[Red]»). Мозг пишет их
/// в каждой таблице с деньгами, и отказ на этом месте оставлял файл несохранённым (25.12, большие дела).
fn without_marks(format: &str) -> String {
    let mut rest = format;
    let mut out = String::new();
    while let Some((before, mark)) = rest.split_once('[') {
        out.push_str(before);
        let known = |inner: &str| match inner.strip_prefix('$') {
            Some(money) => money.chars().count() <= 16 && !money.contains(['[', '!', '|', '=']),
            None => !inner.is_empty() && inner.bytes().all(|b| b.is_ascii_alphanumeric()),
        };
        match mark.split_once(']') {
            Some((inner, after)) if known(inner) => rest = after,
            _ => {
                out.push('[');
                rest = mark;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Абзацы карты с `n` по `to`.
fn span(n: u32, to: Option<u32>) -> Check {
    ensure(
        n >= 1 && to.is_none_or(|to| to >= n),
        "bad paragraph number",
    )
}

fn para_look(look: &ParaLook) -> Check {
    ensure(*look != ParaLook::default(), "empty look")?;
    font(look.font.as_ref())?;
    opt_within(look.size, 4.0, 200.0)?;
    opt_within(look.spacing, 0.5, 5.0)?;
    opt_within(look.indent_cm, -10.0, 10.0)?;
    opt_hex(look.color.as_ref())
}

pub(super) fn opt_hex(s: Option<&String>) -> Check {
    s.map_or(Ok(()), |s| hex(s))
}

pub(super) fn within(v: f64, min: f64, max: f64) -> Check {
    ensure((min..=max).contains(&v), "number out of range")
}

pub(super) fn opt_within(v: Option<f64>, min: f64, max: f64) -> Check {
    v.map_or(Ok(()), |v| within(v, min, max))
}

pub(super) fn place(x: f64, y: f64, w: f64, h: f64) -> Check {
    within(x, -100.0, 1100.0)?;
    within(y, -100.0, 700.0)?;
    within(w, 0.0, 1200.0)?;
    within(h, 0.0, 800.0)
}

pub(super) fn font(f: Option<&String>) -> Check {
    ensure(
        f.is_none_or(|f| !f.is_empty() && f.chars().count() <= 40),
        "bad font name",
    )
}
