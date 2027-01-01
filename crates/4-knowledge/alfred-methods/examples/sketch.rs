//! Опыт с приёмами рисования. Книга лежит в файле JSON.
//! `learn книга сцена вещь…`, `titles книга`, `expand книга сцена` (на пробе).
#![allow(clippy::print_stdout, clippy::unwrap_used, missing_docs)]

use std::fs::{read_to_string, write};

use alfred_methods::{Sketches, USE_SYSTEM};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut book: Sketches = read_to_string(&args[1]).map_or_else(
        |_| Sketches::default(),
        |t| serde_json::from_str(&t).unwrap(),
    );
    match &*args[0] {
        "learn" => {
            let scene = read_to_string(&args[2]).unwrap();
            for name in &args[3..] {
                println!("{name}: {:?}", book.learn(&scene, name));
            }
            write(&args[1], serde_json::to_string(&book).unwrap()).unwrap();
        }
        "titles" => println!("{USE_SYSTEM}\n{}", book.titles(true, 40).join("\n")),
        _ => {
            let scene = read_to_string(&args[2]).unwrap();
            let done = book.expand(&scene, true, &|_| false);
            eprintln!("приёмы {:?}, к мозгу {:?}", done.used, done.missing);
            println!("{}", done.scene);
        }
    }
}
