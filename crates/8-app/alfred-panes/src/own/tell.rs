//! Окно словами его описания: таким его видит мозг, когда хозяин просит в нём что-то поменять. Здесь
//! то, что на экране сейчас, вместе с дописанным и отмеченным хозяином.

use serde_json::{Map, Value, json};

use super::plan::{Block, Run};

/// Столько строк списка или таблицы видит мозг. Остальные его правка не трогает.
const ROWS: usize = 40;
/// Столько букв одной записи. Дальше то же самое: чего мозг не видел, того он не сменит.
const LETTERS: usize = 1_500;

/// Поля с их именами; пустое не пишется.
fn fields<const N: usize>(all: [(&str, Value); N]) -> Value {
    let filled = all
        .into_iter()
        .filter(|(_, value)| !value.is_null() && value != "");
    let named = filled.map(|(name, value)| (name.to_owned(), value));
    Value::Object(named.collect::<Map<_, _>>())
}

/// Число без «.0» на конце.
fn number(number: f64) -> Value {
    if number.fract() == 0.0 && number.abs() < 1e15 {
        json!(number as i64)
    } else {
        json!(number)
    }
}

/// Сколько на часах и идут ли они.
fn state(run: Run) -> [Value; 2] {
    run.map_or([Value::Null, Value::Null], |(secs, on)| {
        [number(secs), json!(on)]
    })
}

impl Block {
    /// Та же часть в том виде, в каком её присылает мозг.
    pub(super) fn told(&self) -> Value {
        match self {
            Self::Head(text) => json!({ "head": text }),
            Self::Text(text) => json!({ "text": text }),
            Self::Note { name, text } => {
                let text: String = text.chars().take(LETTERS).collect();
                // Пустой лист это тоже лист: без имени и без слов часть потерялась бы.
                let mut note = json!({ "note": text });
                if !name.is_empty() {
                    note["name"] = json!(name);
                }
                note
            }
            Self::List { name, items } => {
                let row = |item: &super::plan::Item| match item.done {
                    Some(done) => json!({ "name": item.text, "done": done }),
                    None => json!(item.text),
                };
                let rows: Vec<_> = items.iter().take(ROWS).map(row).collect();
                fields([("list", json!(rows)), ("name", json!(name))])
            }
            Self::Timer {
                name, secs, run, ..
            } => {
                let [left, on] = state(*run);
                json!({ "timer": fields([
                    ("secs", number(*secs)), ("name", json!(name)), ("left", left), ("on", on),
                ]) })
            }
            Self::Watch { name, run, .. } => {
                let [passed, on] = state(*run);
                let watch = fields([("name", json!(name)), ("passed", passed), ("on", on)]);
                let is_bare = watch.as_object().is_some_and(Map::is_empty);
                json!({ "watch": if is_bare { json!(true) } else { watch } })
            }
            Self::Clock { utc: None, .. } => json!({ "clock": true }),
            Self::Clock { name, utc } => {
                json!({ "clock": fields([("name", json!(name)), ("utc", utc.map_or(Value::Null, number))]) })
            }
            Self::Count { name, at, goal } => {
                json!({ "count": fields([("name", json!(name)), ("at", json!(at)), ("goal", json!(goal))]) })
            }
            Self::Number { name, at, note } => {
                json!({ "number": fields([("name", json!(name)), ("at", json!(at)), ("note", json!(note))]) })
            }
            Self::Bars { name, of } => {
                let of: Vec<_> = of
                    .iter()
                    .map(|(name, at)| json!([name, number(*at)]))
                    .collect();
                fields([("bars", json!(of)), ("name", json!(name))])
            }
            Self::Table { head, rows } => {
                let rows: Vec<_> = rows.iter().take(ROWS).collect();
                json!({ "table": { "head": head, "rows": rows } })
            }
            Self::Buttons(of) => {
                let of = of
                    .iter()
                    .map(|press| json!({ "name": press.name, "say": press.say }));
                json!({ "buttons": of.collect::<Vec<_>>() })
            }
            Self::Slider {
                name,
                span: [low, high],
                at,
                step,
                say,
            } => json!({ "slider": fields([
                ("name", json!(name)),
                ("low", number(*low)),
                ("high", number(*high)),
                ("at", number(*at)),
                ("step", step.map_or(Value::Null, number)),
                ("say", json!(say)),
            ]) }),
            Self::Choice { name, of, at, say } => json!({ "choice": fields([
                ("name", json!(name)),
                ("of", json!(of)),
                ("at", json!(of.get(*at))),
                ("say", json!(say)),
            ]) }),
            Self::Picture(rows) => json!({ "picture": rows }),
            Self::Row(parts) => json!({ "row": parts.iter().map(Self::told).collect::<Vec<_>>() }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::Plan;
    use super::*;

    #[test]
    fn a_told_part_is_read_back_as_the_same_part() {
        let blocks = json!([
            {"head": "Чай"}, {"text": "Абзац"}, {"note": ""}, {"note": "лист", "name": "Мысли"},
            {"list": ["хлеб", {"name": "сыр", "done": true}], "name": "Утро"}, {"list": []},
            {"timer": {"secs": 600, "name": "Чай"}}, {"watch": "Бег"}, {"watch": true}, {"clock": true},
            {"timer": {"secs": 600, "left": 42, "on": true}}, {"watch": {"passed": 7, "on": false}},
            {"clock": {"name": "Токио", "utc": 9}}, {"count": {"name": "Подходы", "at": 2, "goal": 5}},
            {"number": {"name": "Шаги", "at": "8 432", "note": "из 10 000"}},
            {"bars": [["Пн", 3], ["Вт", 5.5]]}, {"table": {"head": ["Имя"], "rows": [["Анна"]]}},
            {"buttons": [{"name": "Пауза", "say": "поставь на паузу"}]},
            {"slider": {"name": "Громкость", "low": 0, "high": 1, "at": 0.4, "say": "громкость {}"}},
            {"choice": {"name": "Размер", "of": ["S", "M"], "at": "M", "say": "размер {}"}},
            {"picture": ["##", "#r"]}, {"row": [{"timer": 60}, {"clock": true}]}
        ]);
        let was = Plan::of("Всё".to_owned(), blocks);
        assert!(was.bad.is_empty(), "{:?}", was.bad);
        let told: Value = was.blocks.iter().map(Block::told).collect();
        assert_eq!(Plan::of("Всё".to_owned(), told).blocks, was.blocks);
    }
}
