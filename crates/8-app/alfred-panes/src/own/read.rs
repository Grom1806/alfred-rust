//! Чтение частей окна: какое слово какую часть значит и что в ней важно.

use serde_json::{Map, Value};

use super::loose::{Raw, many, number, secs, words, yes};
use super::plan::{Block, Item, Press, Run};

/// Больше строк в одной части не бывает.
const ROWS: usize = 500;
/// Таймер без времени.
const USUAL_SECS: f64 = 300.0;

type Read = fn(Raw<'_>) -> Option<Block>;

/// Части и кто их читает. Если в одном описании их сразу несколько, они встанут в этом порядке.
const PARTS: [(&str, Read); 16] = [
    ("head", head),
    ("text", text),
    ("clock", |raw| Some(clock(raw))),
    ("timer", |raw| Some(timer(raw))),
    ("watch", |raw| Some(watch(raw))),
    ("number", big),
    ("count", |raw| Some(count(raw))),
    ("picture", picture),
    ("bars", bars),
    ("table", table),
    ("list", |raw| Some(list(raw))),
    ("note", |raw| Some(note(raw))),
    ("slider", slider),
    ("choice", choice),
    ("buttons", buttons),
    ("row", |_| None),
];

/// Как эти части называют по привычке.
const HABITS: [(&str, &str); 10] = [
    ("title", "head"),
    ("heading", "head"),
    ("checklist", "list"),
    ("stopwatch", "watch"),
    ("counter", "count"),
    ("chart", "bars"),
    ("button", "buttons"),
    ("select", "choice"),
    ("image", "picture"),
    ("columns", "row"),
];

/// Прочитать часть, а если в ней их несколько, то все.
pub(super) fn block(value: &Value, into: &mut Vec<Block>, bad: &mut Vec<String>) {
    let Value::Object(map) = value else {
        match value {
            Value::Array(all) => all.iter().for_each(|part| block(part, into, bad)),
            // Просто слова среди частей это абзац.
            _ => into.extend(words(value).map(Block::Text)),
        }
        return;
    };
    // `{"type":"timer","secs":600}`: имя части словом, а её поля рядом.
    if let Some(kind) = map.get("type").and_then(Value::as_str) {
        match named(kind) {
            Some((name, read)) => {
                let mut fields = map.clone();
                fields.remove("type");
                one(name, read, &Value::Object(fields), &Map::new(), into, bad);
            }
            None => bad.push(kind.to_owned()),
        }
        return;
    }
    let mut known = false;
    for (name, read) in PARTS {
        let Some(main) = map.get(name).filter(|_| !is_field(name, map)) else {
            continue;
        };
        known = true;
        one(name, read, main, map, into, bad);
    }
    if known {
        return;
    }
    let habit = map.iter().find_map(|(key, main)| Some((named(key)?, main)));
    match habit {
        Some(((name, read), main)) => one(name, read, main, map, into, bad),
        None => bad.extend(map.keys().next().cloned()),
    }
}

/// Поле соседней части, которое зовут так же, как часть: подпись числа, строка с именами столбцов.
fn is_field(name: &str, map: &Map<String, Value>) -> bool {
    match name {
        "note" => map.get("number").is_some_and(|number| !number.is_object()),
        "head" => map.contains_key("table") && map.get("head").is_some_and(Value::is_array),
        _ => false,
    }
}

fn named(kind: &str) -> Option<(&'static str, Read)> {
    let habit = HABITS.iter().find(|(habit, _)| *habit == kind);
    let kind = habit.map_or(kind, |(_, name)| name);
    PARTS.into_iter().find(|(name, _)| *name == kind)
}

fn one(
    name: &str,
    read: Read,
    main: &Value,
    beside: &Map<String, Value>,
    into: &mut Vec<Block>,
    bad: &mut Vec<String>,
) {
    if name == "row" {
        let mut parts = Vec::new();
        let of = Raw { main, beside }.any(&["of", "blocks", "parts", "items"]);
        for part in of.map_or(&[][..], many) {
            block(part, &mut parts, bad);
        }
        // Ряд внутри ряда это тот же ряд.
        let parts = parts.into_iter().flat_map(|part| match part {
            Block::Row(parts) => parts,
            part => vec![part],
        });
        into.push(Block::Row(parts.collect()));
        return;
    }
    match read(Raw { main, beside }) {
        Some(block) => into.push(block),
        None => bad.push(name.to_owned()),
    }
}

fn head(raw: Raw<'_>) -> Option<Block> {
    let text = raw.any(&["text", "name"]).and_then(words)?;
    Some(Block::Head(text.trim_start_matches('#').trim().to_owned()))
}

fn text(raw: Raw<'_>) -> Option<Block> {
    raw.any(&["text", "name"]).and_then(words).map(Block::Text)
}

fn note(raw: Raw<'_>) -> Block {
    let text = raw.any(&["text", "at", "value"]).and_then(words);
    Block::Note {
        name: raw.name(),
        text: text.unwrap_or_default(),
    }
}

fn list(raw: Raw<'_>) -> Block {
    let of = raw.any(&["of", "items", "rows", "list"]);
    // «хлеб, молоко» одной строкой.
    let said = of.and_then(Value::as_str).map(|text| {
        let parts = text.split(['\n', ',', ';']).map(str::trim);
        let parts = parts.filter(|part| !part.is_empty());
        parts.map(Value::from).collect::<Vec<_>>()
    });
    let all = said.as_deref().unwrap_or_else(|| of.map_or(&[], many));
    Block::List {
        name: raw.name(),
        items: all.iter().filter_map(item).take(ROWS).collect(),
    }
}

/// Строка списка: слова, поля или пара «слова и отметка».
fn item(value: &Value) -> Option<Item> {
    let none = Map::new();
    let (text, done) = match value {
        Value::Object(_) => {
            let raw = Raw {
                main: value,
                beside: &none,
            };
            let done = raw.get(&["done", "checked", "on"]).map(yes);
            (raw.words(&["name", "text", "title", "item"])?, done)
        }
        Value::Array(pair) => (words(pair.first()?)?, pair.get(1).map(yes)),
        _ => (words(value)?, None),
    };
    // «[x] хлеб»: отметка, поставленная словами.
    let bare = text.trim_start_matches("- ").trim();
    let marks = [("[x]", true), ("[X]", true), ("[ ]", false)];
    let marked = marks
        .iter()
        .find_map(|(mark, done)| Some((bare.strip_prefix(mark)?.trim(), *done)));
    let (text, done) = match marked {
        Some((text, mark)) => (text, done.or(Some(mark))),
        None => (bare, done),
    };
    (!text.is_empty()).then(|| Item {
        text: text.to_owned(),
        done,
    })
}

fn timer(raw: Raw<'_>) -> Block {
    let minutes = raw
        .number(&["mins", "minutes", "min"])
        .map(|mins| mins * 60.0);
    let asked = raw
        .plain()
        .and_then(secs)
        .or_else(|| raw.get(&["secs", "seconds", "sec", "time"]).and_then(secs));
    let secs = match (asked, minutes) {
        (None, None) => USUAL_SECS,
        (asked, minutes) => asked.unwrap_or(0.0) + minutes.unwrap_or(0.0),
    };
    let (go, run) = run(raw, "left");
    Block::Timer {
        name: raw.name(),
        secs: secs.round().clamp(1.0, 359_999.0),
        go,
        run,
    }
}

/// Пустить ли сразу и с чего. Идущие часы мозг видит с этими полями и переносит с ними же в другое
/// окно: там они идут дальше, а не начинают сначала.
fn run(raw: Raw<'_>, at: &str) -> (bool, Run) {
    let go = raw.get(&["go", "start", "on"]).is_some_and(yes);
    (go, raw.get(&[at]).and_then(secs).map(|at| (at, go)))
}

fn watch(raw: Raw<'_>) -> Block {
    let (go, run) = run(raw, "passed");
    Block::Watch {
        name: raw.plain().and_then(words).unwrap_or_else(|| raw.name()),
        go,
        run,
    }
}

fn clock(raw: Raw<'_>) -> Block {
    let utc = raw.number(&["utc", "zone"]);
    Block::Clock {
        // Имя города без его времени показало бы здешнее время под чужим именем.
        name: if utc.is_some() {
            raw.name()
        } else {
            String::new()
        },
        utc: utc.map(|hours| hours.clamp(-14.0, 14.0)),
    }
}

fn count(raw: Raw<'_>) -> Block {
    let whole = |n: f64| n.round().clamp(0.0, 999_999.0) as u32;
    let plain = raw.plain();
    let at = plain
        .and_then(number)
        .or_else(|| raw.number(&["at", "value", "now"]));
    let name = plain.filter(|value| number(value).is_none());
    Block::Count {
        name: name.and_then(words).unwrap_or_else(|| raw.name()),
        at: whole(at.unwrap_or(0.0)),
        goal: raw
            .number(&["goal", "of", "max", "target"])
            .map(whole)
            .filter(|goal| *goal > 0),
    }
}

fn big(raw: Raw<'_>) -> Option<Block> {
    Some(Block::Number {
        at: raw.any(&["at", "value"]).and_then(words)?,
        name: raw.name(),
        note: raw
            .words(&["note", "unit", "of", "text"])
            .unwrap_or_default(),
    })
}

fn bars(raw: Raw<'_>) -> Option<Block> {
    let of = raw.any(&["of", "rows", "items", "data", "values"])?;
    let none = Map::new();
    let pair = |value: &Value| match value {
        Value::Array(pair) => Some((
            words(pair.first()?).unwrap_or_default(),
            number(pair.get(1)?)?,
        )),
        Value::Object(_) => {
            let raw = Raw {
                main: value,
                beside: &none,
            };
            Some((raw.name(), raw.number(&["at", "value", "count"])?))
        }
        _ => Some((String::new(), number(value)?)),
    };
    let of: Vec<_> = many(of).iter().filter_map(pair).take(120).collect();
    (!of.is_empty()).then(|| Block::Bars {
        name: raw.name(),
        of,
    })
}

fn table(raw: Raw<'_>) -> Option<Block> {
    const COLUMNS: usize = 12;
    let row = |value: &Value| -> Vec<String> {
        let cells = many(value).iter().take(COLUMNS);
        cells.map(|cell| words(cell).unwrap_or_default()).collect()
    };
    let rows = raw.any(&["rows", "of", "items", "data"])?;
    let mut rows: Vec<_> = many(rows).iter().map(row).take(ROWS).collect();
    let head = raw.get(&["head", "columns", "names"]).map(row);
    let head = match head {
        Some(head) => head,
        // Имён столбцов отдельно нет: они в первой строке.
        None if rows.len() > 1 => rows.remove(0),
        None => return None,
    };
    let wide = rows.iter().map(Vec::len).max().unwrap_or(0).max(head.len());
    let full = |mut row: Vec<String>| {
        row.resize(wide, String::new());
        row
    };
    (wide > 0).then(|| Block::Table {
        head: full(head),
        rows: rows.into_iter().map(full).collect(),
    })
}

fn buttons(raw: Raw<'_>) -> Option<Block> {
    let press = |value: &Value| {
        let none = Map::new();
        let (name, say) = match value {
            Value::Object(_) => {
                let raw = Raw {
                    main: value,
                    beside: &none,
                };
                let name = raw.words(&["name", "text", "title", "label"]);
                (name, raw.words(&["say", "ask", "phrase"]))
            }
            Value::Array(pair) => (pair.first().and_then(words), pair.get(1).and_then(words)),
            _ => (words(value), None),
        };
        let say = say.or_else(|| name.clone())?;
        Some(Press {
            name: name.unwrap_or_else(|| say.clone()),
            say,
        })
    };
    let one = raw.main.is_object() && raw.get(&["of", "items"]).is_none();
    let all = if one {
        std::slice::from_ref(raw.main)
    } else {
        raw.any(&["of", "items"]).map_or(&[][..], many)
    };
    // `{"buttons":"Пауза","say":"поставь на паузу"}`: фраза лежит рядом.
    let beside = raw.plain().filter(|main| main.is_string());
    let all: Vec<_> = match beside.zip(raw.words(&["say"])) {
        Some((name, say)) => words(name)
            .map(|name| Press { name, say })
            .into_iter()
            .collect(),
        None => all.iter().filter_map(press).take(24).collect(),
    };
    (!all.is_empty()).then_some(Block::Buttons(all))
}

fn slider(raw: Raw<'_>) -> Option<Block> {
    let low = raw.number(&["low", "min", "from"]).unwrap_or(0.0);
    let high = raw.number(&["high", "max", "to"]).unwrap_or(100.0);
    let (low, high) = (low.min(high), low.max(high));
    let at = raw
        .plain()
        .and_then(number)
        .or_else(|| raw.number(&["at", "value", "now"]));
    let name = raw.plain().filter(|value| number(value).is_none());
    (high > low).then(|| Block::Slider {
        name: name.and_then(words).unwrap_or_else(|| raw.name()),
        span: [low, high],
        at: at.unwrap_or(low).clamp(low, high),
        step: raw.number(&["step"]).filter(|step| *step > 0.0),
        say: raw.words(&["say", "ask"]).unwrap_or_default(),
    })
}

fn choice(raw: Raw<'_>) -> Option<Block> {
    let of = raw.any(&["of", "options", "items", "values"])?;
    let none = Map::new();
    let name = |value: &Value| {
        let raw = Raw {
            main: value,
            beside: &none,
        };
        words(value).or_else(|| raw.words(&["name", "text", "title"]))
    };
    let of: Vec<_> = many(of).iter().filter_map(name).take(24).collect();
    let at = raw.words(&["at", "value", "now"]);
    let at = at.and_then(|at| of.iter().position(|one| *one == at));
    (!of.is_empty()).then(|| Block::Choice {
        name: raw.name(),
        of,
        at: at.unwrap_or(0),
        say: raw.words(&["say", "ask"]).unwrap_or_default(),
    })
}

fn picture(raw: Raw<'_>) -> Option<Block> {
    const SIDE: usize = 96;
    let of = raw.any(&["rows", "of", "dots"])?;
    let rows: Vec<String> = many(of)
        .iter()
        .filter_map(Value::as_str)
        .flat_map(str::lines)
        .map(|row| row.chars().take(SIDE).collect())
        .take(SIDE)
        .collect();
    let drawn = |row: &String| row.contains(['#', 'o', 'r']);
    rows.iter().any(drawn).then_some(Block::Picture(rows))
}

#[cfg(test)]
mod tests {
    use super::super::Plan;
    use super::*;
    use serde_json::json;

    fn read(blocks: Value) -> (Vec<Block>, Vec<String>) {
        let plan = Plan::of("Окно".to_owned(), blocks);
        (plan.blocks, plan.bad)
    }

    #[test]
    fn untidy_parts_mean_the_same_as_tidy_ones() {
        let same = [
            (json!({"timer": 600}), json!({"timer": {"secs": "10 мин"}})),
            (
                json!({"timer": 600}),
                json!({"type": "timer", "minutes": "10"}),
            ),
            (
                json!({"timer": {"secs": 60, "name": "Чай", "go": true}}),
                json!({"timer": "1:00", "name": "Чай", "start": "да"}),
            ),
            (
                json!({"list": ["хлеб", {"name": "молоко", "done": true}]}),
                json!({"checklist": {"items": "хлеб, [x] молоко"}}),
            ),
            (
                json!({"list": [{"name": "хлеб"}, "сыр"]}),
                json!({"list": [{"text": "хлеб"}, null, "", "- сыр"]}),
            ),
            (
                json!({"count": {"name": "Подходы", "at": 0, "goal": 5}}),
                json!({"count": "Подходы", "goal": "5"}),
            ),
            (
                json!({"number": {"at": "8432", "note": "из 10000"}}),
                json!({"number": 8432, "note": "из 10000"}),
            ),
            (
                json!({"bars": [["Пн", 3], ["Вт", 5]]}),
                json!({"chart": {"rows": [{"name": "Пн", "at": "3"}, ["Вт", "5 км"], ["Ср"]]}}),
            ),
        ];
        for (tidy, untidy) in same {
            let (blocks, bad) = read(tidy.clone());
            assert!(bad.is_empty() && !blocks.is_empty(), "{tidy}");
            assert_eq!(read(untidy.clone()).0, blocks, "{untidy}");
        }
    }

    #[test]
    fn untidy_controls_and_rows_mean_the_same_as_tidy_ones() {
        let same = [
            (
                json!({"table": {"head": ["Имя", "Лет"], "rows": [["Анна", "30"]]}}),
                json!({"table": [["Имя", "Лет"], ["Анна", 30]]}),
            ),
            (
                json!({"buttons": [{"name": "Пауза", "say": "пауза"}]}),
                json!({"button": "Пауза", "say": "пауза"}),
            ),
            (
                json!({"slider": {"name": "Громкость", "low": 0, "high": 100, "at": 40}}),
                json!({"slider": {"title": "Громкость", "max": "100%", "value": "40"}}),
            ),
            (
                json!({"choice": {"of": ["1", "2"], "at": "2"}}),
                json!({"choice": {"options": [1, 2], "value": 2}}),
            ),
            (
                json!([{"head": "Чай"}, {"text": "Раз"}]),
                json!([{"title": "# Чай"}, "Раз"]),
            ),
            (
                json!([{"head": "Чай"}, {"timer": 60}]),
                json!({"timer": 60, "head": "Чай"}),
            ),
            (
                json!({"row": [{"timer": 60}, {"clock": true}]}),
                json!({"row": {"of": [{"timer": 60}, {"row": [{"clock": {}}]}]}}),
            ),
        ];
        for (tidy, untidy) in same {
            let (blocks, bad) = read(tidy.clone());
            assert!(bad.is_empty() && !blocks.is_empty(), "{tidy}");
            assert_eq!(read(untidy.clone()).0, blocks, "{untidy}");
        }
    }

    #[test]
    fn an_unknown_part_is_named_and_the_rest_stays() {
        let (blocks, bad) = read(json!([
            {"graph": [1, 2]}, {"type": "map"}, 7, {"bars": "много"}, {}, {"text": "Дальше"}
        ]));
        let words = ["7", "Дальше"].map(|text| Block::Text(text.to_owned()));
        assert_eq!(blocks, words);
        assert_eq!(bad, ["graph", "map", "bars"]);
    }

    #[test]
    fn a_line_is_read_even_if_its_parts_lie_outside_the_list() {
        let plan = |line: Value| serde_json::from_value::<Plan>(line).unwrap();
        let tidy = json!({"name": "Дела", "size": [460, 560], "blocks": [{"list": ["раз"]}]});
        let loose = json!({"name": "Дела", "size": ["460", "560"], "list": ["раз"]});
        let (tidy, loose) = (plan(tidy), plan(loose));
        assert_eq!((&loose.blocks, loose.size), (&tidy.blocks, tidy.size));
        assert_eq!(tidy.size, Some([460.0, 560.0]));
        assert_eq!(plan(json!({"list": ["раз"]})).name, "Список");
        let blank = plan(json!({}));
        assert!(blank.is_empty() && blank.bad.is_empty());
        assert_eq!(blank.name, "Листок");
    }
}
