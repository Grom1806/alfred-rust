//! Короткий вопрос «какой из приёмов». Без ответов печатает вопросы, с ответами итог.
//! `cargo run -p alfred-methods --example choose -- task_a.json reply_a.json task_v.json [answers.json]`
#![allow(clippy::print_stdout, clippy::unwrap_used, missing_docs)]

use alfred_methods::{Book, CHOOSE_SYSTEM};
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
    for (phrase, reply) in said.iter().zip(replies.as_array().unwrap()) {
        let _ = book.learn(phrase.as_str().unwrap(), &a, &reply.to_string());
    }
    let answers = args.get(3).map(|p| load(p));
    if answers.is_none() {
        println!("{CHOOSE_SYSTEM}");
    }
    for (i, phrase) in next["phrases"].as_array().unwrap().iter().enumerate() {
        let phrase = phrase.as_str().unwrap();
        // Узнанное само до вопроса не доходит.
        if book.recall(phrase, &b).is_some() {
            continue;
        }
        let Some(answers) = &answers else {
            println!("--- {i}\n{}", book.question(phrase, &b).unwrap());
            continue;
        };
        let reply = answers[i.to_string()].as_str().unwrap_or("none");
        let chosen = book.answered(phrase, reply, &b);
        let words = chosen
            .as_ref()
            .is_some_and(|c| book.clone().reword(phrase, &c.known, &b));
        println!(
            "{}",
            json!({"i": i, "phrase": phrase, "reply": reply, "known": chosen.as_ref().map(|c| &c.known),
                   "kept": words,
                   "ops": chosen.map(|c| serde_json::from_str::<Value>(&c.ops).unwrap()["ops"].clone())})
        );
    }
}
