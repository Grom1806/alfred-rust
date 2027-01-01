//! Окно одной строкой для мозга: что в нём есть и что идёт. Здесь же его часы: ответ окна верен на
//! тот миг, когда оно его дало, а спрашивают о нём позже.

use std::fmt::Write as _;
use std::time::Duration;

use serde_json::{Map, Value, json};

use super::super::face::brief as short;
use super::line::Inside;

/// Длиннее строка об одном окне не нужна.
const MOST: usize = 400;
/// Столько первых строк списка и столько имён в ряду.
const ROWS: usize = 8;
/// Больше строк окно о себе не рассказывает, а в нём их может быть и больше.
const TOLD: usize = 40;
/// Столько знаков листа или абзаца.
const TEXT: usize = 60;
/// Столько знаков имени или строки списка.
const NAME: usize = 40;

type Told = fn(&Part<'_>) -> String;

/// Части окна. Сначала те, которые можно нажать и поменять: в длинном окне остальным может не хватить
/// места.
const PARTS: [(&str, Told); 15] = [
    ("timer", timer),
    ("watch", watch),
    ("count", count),
    ("slider", slider),
    ("choice", choice),
    ("buttons", |part| format!("buttons {}", part.names("name"))),
    ("list", list),
    ("note", note),
    ("table", table),
    ("head", |part| format!("head {:?}", part.said(TEXT))),
    ("text", |part| format!("text {:?}", part.said(TEXT))),
    ("number", |part| {
        let (at, note) = (part.text("at"), part.text("note"));
        format!("{} {at} {note}", part.titled("number"))
    }),
    ("bars", |part| part.titled("bars")),
    ("picture", |_| "picture".to_owned()),
    ("clock", |part| part.titled("clock")),
];

/// Окно одной строкой спустя `passed` после того, как оно о себе рассказало. Части это своё окно, а
/// объект это плеер. По этой же строке мозг судят за поддельным столом.
pub(crate) fn told(said: &Value, passed: Duration) -> Option<String> {
    let inside = Inside::from(said.clone()).later(Some(passed));
    if said.is_object() {
        inside.player()
    } else {
        inside.brief()
    }
}

impl Inside {
    /// То же окно спустя `passed` после ответа. `None`: оно закрыто, и часы в нём стоят.
    pub(super) fn later(&self, passed: Option<Duration>) -> Self {
        later(self.blocks(), passed).into()
    }

    /// Своё окно одной строкой. `None`: о себе оно ещё не говорило.
    pub(super) fn brief(&self) -> Option<String> {
        let mut said = Vec::new();
        for block in self.blocks().as_array()? {
            tell(block, &mut said);
        }
        if said.is_empty() {
            return Some("empty".to_owned());
        }
        let whole = |said: &[(usize, String)]| {
            let parts: Vec<&str> = said.iter().map(|(_, part)| part.trim_end()).collect();
            parts.join("; ")
        };
        let text = whole(&said);
        if text.chars().count() <= MOST {
            return Some(text);
        }
        said.sort_by_key(|(rank, _)| *rank);
        Some(short(&whole(&said), MOST))
    }

    /// Плеер одной строкой. `None`: о себе он ещё не говорил.
    pub(super) fn player(&self) -> Option<String> {
        let told = self.blocks();
        told.as_object()?;
        let text = |name: &str| words(told.get(name), NAME);
        let (title, section) = (text("title"), text("section"));
        let is_on = told.get("on").and_then(Value::as_bool);
        let mut said = match (title.is_empty(), is_on) {
            (true, _) => "nothing is playing".to_owned(),
            (false, Some(true)) => format!("playing {title:?}"),
            (false, _) => format!("paused on {title:?}"),
        };
        if !section.is_empty() {
            let _ = write!(said, "; section {section:?}");
        }
        let rows = rows(told.get("rows"), |row| words(Some(row), NAME));
        if !rows.is_empty() {
            let _ = write!(said, "; rows: {rows}");
        }
        Some(short(&said, MOST))
    }
}

fn later(blocks: &Value, passed: Option<Duration>) -> Value {
    let part = |(name, value): (&String, &Value)| {
        let value = match name.as_str() {
            "row" => later(value, passed),
            "timer" => run(value, "left", passed),
            "watch" => run(value, "passed", passed),
            _ => value.clone(),
        };
        (name.clone(), value)
    };
    match blocks {
        Value::Array(all) => all.iter().map(|part| later(part, passed)).collect(),
        Value::Object(fields) => Value::Object(fields.iter().map(part).collect()),
        other => other.clone(),
    }
}

/// Часы части: у таймера в `shown` сколько осталось, у секундомера сколько натикало.
fn run(clock: &Value, shown: &str, passed: Option<Duration>) -> Value {
    let mut clock = clock.clone();
    let Some(fields) = clock.as_object_mut() else {
        return clock;
    };
    if fields.get("on") != Some(&json!(true)) {
        return clock;
    }
    let was = secs(fields.get(shown));
    let now = match passed {
        Some(passed) if shown == "left" => was.saturating_sub(passed),
        Some(passed) => was.saturating_add(passed),
        None => was,
    };
    // Дошедший до нуля таймер уже прозвенел.
    let is_on = passed.is_some() && (shown != "left" || !now.is_zero());
    fields.insert("on".to_owned(), json!(is_on));
    if passed.is_some() {
        let half = Duration::from_millis(500);
        fields.insert(shown.to_owned(), json!((now + half).as_secs()));
    }
    clock
}

fn secs(value: Option<&Value>) -> Duration {
    let secs = value.and_then(Value::as_f64).unwrap_or_default();
    Duration::try_from_secs_f64(secs).unwrap_or_default()
}

/// Часть окна: главное в ней и поля рядом.
struct Part<'a> {
    main: &'a Value,
    beside: &'a Map<String, Value>,
}

impl Part<'_> {
    fn get(&self, name: &str) -> Option<&Value> {
        self.main.get(name).or_else(|| self.beside.get(name))
    }

    fn text(&self, name: &str) -> String {
        words(self.get(name), NAME)
    }

    /// Сама часть, если она из одних слов.
    fn said(&self, most: usize) -> String {
        words(Some(self.main), most)
    }

    /// Род части и её имя: по обоим её можно назвать в просьбе.
    fn titled(&self, kind: &str) -> String {
        let name = match self.main {
            Value::String(_) => self.said(NAME),
            _ => self.text("name"),
        };
        if name.is_empty() {
            kind.to_owned()
        } else {
            format!("{kind} {name:?}")
        }
    }

    /// Имена через запятую, каждое в кавычках.
    fn names(&self, field: &str) -> String {
        rows(Some(self.main), |one| {
            format!("{:?}", words(one.get(field), NAME))
        })
    }
}

/// Рассказать о части, а о ряде по частям.
fn tell(block: &Value, said: &mut Vec<(usize, String)>) {
    let Some(beside) = block.as_object() else {
        return;
    };
    for part in beside
        .get("row")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        tell(part, said);
    }
    let known = PARTS.iter().enumerate().find_map(|(rank, (name, told))| {
        let main = beside.get(*name)?;
        Some((rank, told(&Part { main, beside })))
    });
    said.extend(known);
}

/// Слова или число.
fn words(value: Option<&Value>, most: usize) -> String {
    match value {
        Some(Value::String(text)) => short(text, most),
        Some(Value::Number(number)) => number.to_string(),
        _ => String::new(),
    }
}

/// Первые из этих строк.
fn rows(all: Option<&Value>, told: impl Fn(&Value) -> String) -> String {
    let all = all.and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
    let mut rows: Vec<String> = all.iter().take(ROWS).map(told).collect();
    if all.len() > ROWS {
        rows.push("…".to_owned());
    }
    rows.join(", ")
}

/// Сколько строк: сверх рассказанных могут быть ещё.
fn how_many(all: usize) -> String {
    let more = if all >= TOLD { "+" } else { "" };
    let word = if all == 1 { "row" } else { "rows" };
    format!("{all}{more} {word}")
}

fn list(part: &Part<'_>) -> String {
    let is_ticked = |row: &Value| row.get("done") == Some(&json!(true));
    let all = part.main.as_array().map_or(&[][..], Vec::as_slice);
    let titled = part.titled("list");
    if all.is_empty() {
        return format!("{titled} empty");
    }
    let ticked = match all.iter().filter(|row| is_ticked(row)).count() {
        0 => String::new(),
        ticked => format!(", {ticked} ticked"),
    };
    let rows = rows(Some(part.main), |row| {
        let plus = if is_ticked(row) { "+" } else { "" };
        format!("{plus}{}", words(row.get("name").or(Some(row)), NAME))
    });
    format!("{titled} {}{ticked}: {rows}", how_many(all.len()))
}

fn note(part: &Part<'_>) -> String {
    let name = part.text("name");
    let titled = if name.is_empty() {
        "note".to_owned()
    } else {
        format!("note {name:?}")
    };
    match part.said(TEXT) {
        text if text.is_empty() => format!("{titled} empty"),
        text => format!("{titled}: {text:?}"),
    }
}

fn timer(part: &Part<'_>) -> String {
    let is_on = part.get("on") == Some(&json!(true));
    let all = secs(part.get("secs").or(Some(part.main)));
    let left = part.get("left").map(|left| secs(Some(left)));
    let (titled, all_told) = (part.titled("timer"), clock(all));
    let state = match left {
        Some(left) if is_on => format!("running, {} left of {all_told}", clock(left)),
        Some(Duration::ZERO) => format!("is over, it was {all_told}"),
        Some(left) if left < all => format!("paused, {} left of {all_told}", clock(left)),
        _ => format!("not started, {all_told}"),
    };
    format!("{titled} {state}")
}

fn watch(part: &Part<'_>) -> String {
    let is_on = part.get("on") == Some(&json!(true));
    let titled = part.titled("watch");
    match secs(part.get("passed")) {
        passed if is_on => format!("{titled} running, {}", clock(passed)),
        Duration::ZERO => format!("{titled} not started"),
        passed => format!("{titled} paused at {}", clock(passed)),
    }
}

fn count(part: &Part<'_>) -> String {
    let (at, goal) = (part.text("at"), part.text("goal"));
    let of = if goal.is_empty() { "" } else { " of " };
    let at = if at.is_empty() { "0".to_owned() } else { at };
    format!("{} {at}{of}{goal}", part.titled("count"))
}

fn slider(part: &Part<'_>) -> String {
    let [low, high, at] = ["low", "high", "at"].map(|name| part.text(name));
    format!("{} from {low} to {high}, now {at}", part.titled("slider"))
}

fn choice(part: &Part<'_>) -> String {
    let of = rows(part.get("of"), |one| words(Some(one), NAME));
    format!(
        "{} of {of}, now {:?}",
        part.titled("choice"),
        part.text("at")
    )
}

/// Строку таблицы хозяин зовёт по первому столбцу: «в глубину там тридцать».
fn table(part: &Part<'_>) -> String {
    let all = part.get("rows").and_then(Value::as_array);
    let head = rows(part.get("head"), |one| words(Some(one), NAME));
    let of = if head.is_empty() { "" } else { " of " };
    let keys = rows(part.get("rows"), |row| words(row.get(0), NAME));
    let sign = if keys.is_empty() { "" } else { ": " };
    let many = how_many(all.map_or(0, Vec::len));
    format!("{} {many}{of}{head}{sign}{keys}", part.titled("table"))
}

/// «4:12», а с часами «1:04:12».
fn clock(time: Duration) -> String {
    let all = time.as_secs();
    let (hours, minutes, secs) = (all / 3600, all / 60 % 60, all % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{secs:02}")
    } else {
        format!("{minutes}:{secs:02}")
    }
}
