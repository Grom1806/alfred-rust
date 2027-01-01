//! Чтение опытных таблиц.

use alfred_methods::{Column, Kind, Table};
use serde_json::Value;

pub(crate) fn load(path: &str) -> Value {
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

pub(crate) fn table(task: &Value) -> Table {
    let num = |v: &Value| u32::try_from(v.as_u64().unwrap()).unwrap();
    let (left, top) = (num(&task["left"]), num(&task["top"]));
    let rows = u32::try_from(task["rows"].as_array().unwrap().len()).unwrap();
    Table {
        head: top,
        first: top + 1,
        last: top + rows,
        end: top + rows,
        columns: (left..)
            .zip(task["cols"].as_array().unwrap())
            .map(|(index, c)| Column {
                index,
                name: c[0].as_str().unwrap().to_owned(),
                kind: if c[1] == "number" {
                    Kind::Number
                } else {
                    Kind::Text
                },
            })
            .collect(),
    }
}
