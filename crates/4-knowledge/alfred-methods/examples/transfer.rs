//! Перенос приёмов: учимся на ответах мозга для одной таблицы, повторяем на другой.
//! `cargo run -p alfred-methods --example transfer -- task_a.json reply_a.json task_b.json`
//! печатает строку JSON на каждую просьбу второй таблицы.
#![allow(clippy::print_stdout, clippy::unwrap_used, missing_docs)]

use alfred_methods::{Book, learn};
use serde_json::{Value, json};

#[path = "common/mod.rs"]
mod common;
use common::{load, table};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (shown, replies, next) = (load(&args[0]), load(&args[1]), load(&args[2]));
    let (a, b) = (table(&shown), table(&next));
    let mut book = Book::default();
    let said = shown["phrases"].as_array().unwrap();
    let mut why = Vec::new();
    for (phrase, reply) in said.iter().zip(replies.as_array().unwrap()) {
        let (phrase, reply) = (phrase.as_str().unwrap(), reply.to_string());
        why.push(learn(phrase, &a, &reply).err());
        let _ = book.learn(phrase, &a, &reply);
    }
    let begun = std::time::Instant::now();
    let mut n = 0u32;
    for (i, phrase) in next["phrases"].as_array().unwrap().iter().enumerate() {
        let phrase = phrase.as_str().unwrap();
        let made = book.recall(phrase, &b);
        n += 1;
        println!(
            "{}",
            json!({"i": i, "phrase": phrase, "refuse": why.get(i).and_then(|w| w.map(|w| format!("{w:?}"))),
                   "ops": made.map(|m| serde_json::from_str::<Value>(&m).unwrap()["ops"].clone())})
        );
    }
    eprintln!(
        "методов {}, {:?} на просьбу",
        book.len(),
        begun.elapsed() / n
    );
}
