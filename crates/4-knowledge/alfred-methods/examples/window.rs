//! Перенос приёмов окна: учимся на первой просьбе пары, повторяем на второй, потом ловушки.
//! `cargo run -p alfred-methods --example window -- scene.json reply.json traps.json`
#![allow(clippy::print_stdout, clippy::unwrap_used, missing_docs)]

use alfred_methods::{Label, Scene, Ways};
use serde_json::Value;

fn load(path: &str) -> Value {
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (program, replies, traps) = (load(&args[0]), load(&args[1]), load(&args[2]));
    let mut scene = Scene::default();
    for (group, names) in (0..).zip(program["groups"].as_array().unwrap()) {
        for name in names.as_array().unwrap() {
            let name = name.as_str().unwrap().to_owned();
            scene.labels.push(Label {
                name,
                group,
                toggles: false,
            });
        }
    }
    let lines = |v: &Value| -> Vec<String> {
        let list = v["lines"].as_array().unwrap();
        list.iter()
            .map(|l| l.as_str().unwrap().to_owned())
            .collect()
    };
    let pairs = program["pairs"].as_array().unwrap();
    let mut book = Ways::default();
    for (pair, reply) in pairs.iter().zip(replies.as_array().unwrap()) {
        let shown = lines(&reply[0]);
        let shown: Vec<&str> = shown.iter().map(String::as_str).collect();
        let ask = pair[0].as_str().unwrap();
        if let Err(why) = book.learn(ask, &scene, &shown, reply[0]["check"].as_str()) {
            println!("НЕ ВЫУЧЕНО {ask}: {why:?} {shown:?}");
        }
    }
    for (pair, reply) in pairs.iter().zip(replies.as_array().unwrap()) {
        let ask = pair[1].as_str().unwrap();
        let brain = lines(&reply[1]);
        match book.recall(ask, &scene) {
            None => println!("К МОЗГУ {ask}"),
            Some(d) if d.lines == brain => println!("КАК МОЗГ {ask}: {:?}", d.check),
            Some(d) => println!("ИНАЧЕ {ask}: {:?}, мозг {brain:?}", d.lines),
        }
    }
    for ask in traps.as_array().unwrap() {
        let ask = ask.as_str().unwrap();
        if let Some(d) = book.recall(ask, &scene) {
            println!("ЛОВУШКА {ask}: {:?}", d.lines);
        }
    }
}
