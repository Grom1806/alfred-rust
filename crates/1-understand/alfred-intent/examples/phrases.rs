#![allow(clippy::print_stdout)]
//! Обычные фразы хозяина через разбор: что понято кодом, а что уйдёт мозгу.
use alfred_intent::Parser;
use std::io::BufRead;

fn main() {
    let mut p = Parser::default();
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            if !t.is_empty() {
                println!("\n{t}");
            }
            continue;
        }
        match p.parse(t) {
            Some(r) => println!(
                "OK   | {t} | {:?} tail={:?} c={:.2}",
                r.kind, r.tail, r.confidence
            ),
            None => println!("MISS | {t}"),
        }
    }
}
