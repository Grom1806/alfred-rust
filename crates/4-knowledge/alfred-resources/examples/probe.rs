#![allow(clippy::print_stdout, clippy::print_stderr)]
//! Пробное чтение: сколько команд и клавиш программа отдаёт из своих ресурсов и за сколько.
//!
//! `cargo run --release -p alfred-resources --example probe -- "C:\Windows\notepad.exe"`
//! Только чтение: файл не запускается и не меняется.

use std::path::Path;
use std::time::Instant;

fn main() {
    let Some(arg) = std::env::args().nth(1) else {
        eprintln!("usage: probe <path to exe or dll>");
        return;
    };
    let began = Instant::now();
    let raw = match alfred_resources::read(Path::new(&arg)) {
        Ok(raw) => raw,
        Err(e) => {
            eprintln!("не прочитано: {e}");
            return;
        }
    };
    let ms = began.elapsed().as_secs_f64() * 1000.0;
    let commands = alfred_resources::join(&raw);
    let with_keys = commands.iter().filter(|c| !c.chords.is_empty()).count();
    let only_keys = commands.iter().filter(|c| c.keys_only()).count();
    println!(
        "{arg}: пунктов меню {}, записей клавиш {}, команд {}, из них с клавишей {with_keys}, только по клавише {only_keys}; {ms:.1} мс",
        raw.menus.len(),
        raw.accels.len(),
        commands.len()
    );
    for c in commands.iter().take(15) {
        let path = if c.path.is_empty() {
            "(без пункта меню)"
        } else {
            &c.path
        };
        println!("  #{} {path} [{}]", c.id, c.chords.join(", "));
    }
}
