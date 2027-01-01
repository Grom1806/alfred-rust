//! Дела из нескольких приёмов. Приёмы выучены по одному на первой таблице, составные просьбы
//! говорят о второй.
//! `cargo run -p alfred-methods --example compose -- task_a.json reply_a.json task_b.json set.json [answers.json]`
//! Без ответов печатает короткие вопросы и итог без мозга, с ответами итог с одним вопросом.
#![allow(clippy::print_stdout, clippy::unwrap_used, missing_docs)]

use std::collections::BTreeMap;

use alfred_methods::{Book, CHOOSE_PARTS_SYSTEM, Plan, Step, Table, Walk};
use serde_json::{Value, json};

#[path = "common/mod.rs"]
mod common;
use common::{load, table};

/// Лист после операций: новый столбец справа, строка итогов, перестановка.
fn done(table: &mut Table, ops: &Value) {
    for op in ops.as_array().unwrap() {
        let name = |key: &str| op[key].as_str().unwrap_or_default().to_owned();
        match op["op"].as_str().unwrap() {
            "range" => {
                let mut last = table.columns.last().unwrap().clone();
                last.index += 1;
                op["values"][0][0]
                    .as_str()
                    .unwrap()
                    .clone_into(&mut last.name);
                last.kind = alfred_methods::Kind::Number;
                table.columns.push(last);
            }
            "total" => table.end = table.last + 1,
            "move_column" => {
                let left = table.columns[0].index;
                let at = |t: &Table, n: &str| t.columns.iter().position(|c| c.name == n).unwrap();
                let from = at(table, &name("column"));
                let moved = table.columns.remove(from);
                let to = at(table, &name("before"));
                table.columns.insert(to, moved);
                for (n, c) in (left..).zip(&mut table.columns) {
                    c.index = n;
                }
            }
            _ => {}
        }
    }
}

fn ops(reply: &str) -> Value {
    serde_json::from_str::<Value>(reply).unwrap()["ops"].clone()
}

/// Что вышло: дела по порядку, `None` там, где решает мозг.
fn walked(book: &Book, plan: Plan, table: &Table) -> Vec<Option<Value>> {
    let (mut walk, mut table, mut out) = (Walk::new(plan), table.clone(), Vec::new());
    loop {
        match walk.next(book, Some(&table)).unwrap() {
            Step::Replay { ops: made, .. } => {
                let made = ops(&made);
                done(&mut table, &made);
                out.push(Some(made));
            }
            Step::Brain { .. } => out.push(None),
            _ => return out,
        }
        walk.checked(true);
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (shown, replies, next, set) = (
        load(&args[0]),
        load(&args[1]),
        load(&args[2]),
        load(&args[3]),
    );
    let (a, b) = (table(&shown), table(&next));
    let mut book = Book::default();
    let said = shown["phrases"].as_array().unwrap();
    for (phrase, reply) in said.iter().zip(replies.as_array().unwrap()) {
        let _ = book.learn(phrase.as_str().unwrap(), &a, &reply.to_string());
    }
    let answers = args.get(4).map(|p| load(p));
    let mut questions = BTreeMap::new();
    let mut count: BTreeMap<(String, &str), u32> = BTreeMap::new();
    for (i, x) in set.as_array().unwrap().iter().enumerate() {
        let (ask, kind) = (x["ask"].as_str().unwrap(), x["kind"].as_str().unwrap());
        let whole = book.recall(ask, &b);
        let mut plan = book.plan(ask, &b);
        if let Some(question) = book.parts_question(ask, &b) {
            if let Some(reply) = answers.as_ref().and_then(|a| a[i.to_string()].as_str()) {
                plan = book.parts_answered(ask, reply, &b);
            }
            questions.insert(i.to_string(), question);
        }
        let made: Vec<Option<Value>> = match (&whole, plan.clone()) {
            (Some(one), _) => vec![Some(ops(one))],
            (None, Some(plan)) => walked(&book, plan, &b),
            (None, None) => Vec::new(),
        };
        // Как надо: дела словами приёмов, по порядку, на том же листе.
        let (mut sheet, mut want) = (b.clone(), Vec::new());
        for deed in x["deeds"].as_array().unwrap() {
            let known = deed["n"].as_u64().is_some();
            let say = deed["say"].as_str().unwrap();
            // «Раскрась столбец штук» показано как «раскрась штук».
            let right = known
                .then(|| {
                    let short = say.replacen("столбец ", "", 1);
                    let made = book.recall(say, &sheet);
                    made.or_else(|| book.recall(&short, &sheet))
                })
                .flatten()
                .map(|r| ops(&r));
            if let Some(right) = &right {
                done(&mut sheet, right);
            }
            want.push(right);
        }
        // Сделанное обязано стоять в «как надо» по порядку.
        let mut rest = want.iter();
        let right = made
            .iter()
            .flatten()
            .all(|m| rest.any(|w| w.as_ref() == Some(m)));
        let by_code = made.iter().flatten().count();
        // Дело знакомого вида, но сверить его здесь не с чем: смотреть глазами.
        let blind = x["deeds"].as_array().unwrap().iter().zip(&want);
        let blind = blind
            .filter(|(d, w)| w.is_none() && d["n"].is_u64())
            .count();
        let result = if by_code == 0 {
            "целиком мозгу"
        } else if !right && blind > 0 {
            "СМОТРЕТЬ"
        } else if !right {
            "НЕВЕРНО"
        } else if by_code == made.len() && blind > 0 {
            "СМОТРЕТЬ"
        } else if by_code == made.len() && made.len() == want.len() {
            "без мозга"
        } else if by_code == made.len() {
            "НЕВЕРНО: не всё сделано"
        } else {
            "часть без мозга"
        };
        *count.entry((kind.to_owned(), result)).or_default() += 1;
        let parts = plan.map(|p| {
            let one = |p: alfred_methods::Part| {
                format!("{}{}", if p.known { "+" } else { "?" }, p.request)
            };
            p.parts.into_iter().map(one).collect::<Vec<_>>()
        });
        println!("{}", json!([i, kind, result, ask, parts]));
    }
    if answers.is_none() {
        let all = json!({"system": CHOOSE_PARTS_SYSTEM, "questions": questions});
        std::fs::write(format!("{}.ask", args[3]), all.to_string()).unwrap();
    }
    for ((kind, result), n) in count {
        println!("{kind}: {result} {n}");
    }
}
