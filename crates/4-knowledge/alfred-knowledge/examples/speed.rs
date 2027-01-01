//! Скорость банка: `cargo run --release -p alfred-knowledge --example speed`.
#![allow(clippy::expect_used, clippy::print_stdout)]

use std::fmt::Write as _;
use std::time::{Duration, Instant};

use alfred_knowledge::{Bank, Card, Shelf};

fn main() {
    const APPS: usize = 500;
    const PER_APP: usize = 100;
    let dir = std::env::temp_dir().join(format!("alfred-bank-speed-{}", std::process::id()));
    let names = [
        "заливка",
        "таблица",
        "абзац",
        "формула",
        "слой",
        "диаграмма",
        "шрифт",
        "поля",
    ];
    {
        // Журнал сразу целиком: замер чтения, а не записи.
        std::fs::create_dir_all(&dir).expect("папка");
        let mut text = String::from("{\"bank\":1,\"generation\":1}\n");
        for app in 0..APPS {
            for n in 0..PER_APP {
                let word = names[n % names.len()];
                let _ = writeln!(
                    text,
                    "{{\"s\":\"skills\",\"k\":\"app{app}/{n}\",\"a\":\"app{app}\",\"v\":\"1\",\
                     \"w\":\"{word} кнопка{n} раздел{} app{app}\",\"b\":{{\"way\":\"press {word}\"}}}}",
                    n % 17
                );
            }
        }
        std::fs::write(dir.join("bank.jsonl"), text).expect("файл");
    }
    let began = Instant::now();
    let bank = Bank::at(&dir).expect("банк");
    println!(
        "знаний {}, открыт за {:?}",
        bank.count(Shelf::Skills),
        began.elapsed()
    );
    for (title, text, app) in [
        ("по программе", "сделай таблицу", Some("app77")),
        ("редкое слово", "кнопка42 app77", None),
        ("частое слово везде", "таблица", None),
        ("с опечаткой", "формлуа", Some("app77")),
    ] {
        let mut times: Vec<Duration> = (0..200)
            .map(|_| {
                let t = Instant::now();
                std::hint::black_box(bank.find(text, app, None, 5));
                t.elapsed()
            })
            .collect();
        times.sort_unstable();
        println!("{title}: p50 {:?}, p95 {:?}", times[100], times[190]);
    }
    let t = Instant::now();
    for n in 0..200 {
        std::hint::black_box(bank.get::<serde_json::Value>(Shelf::Skills, &format!("app{n}/5")));
    }
    println!("по ключу: {:?}", t.elapsed() / 200);
    let t = Instant::now();
    bank.put(Shelf::Trails, "app1/x", Card::default(), &1)
        .expect("запись");
    println!("запись: {:?}", t.elapsed());
    let _ = std::fs::remove_dir_all(&dir);
}
