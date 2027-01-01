#![allow(
    clippy::print_stdout,
    clippy::cast_precision_loss,
    clippy::type_complexity,
    clippy::many_single_char_names
)]
//! Проба: сколько узлов приходится читать при типичных переменах окна.
//! Запуск: `cargo run --release -p alfred-live --example bench`.
//!
//! Числа двух родов. Измерено здесь: прочитанные узлы и время самой логики зеркала.
//! Предположение: цена чтения узла у настоящей программы (4,5–26 мкс на узел получено из замера
//! хозяина «холодный снимок 9–52 мс» при пределе 2000 узлов); межпроцессных вызовов проба не делает.

use std::time::Instant;

use alfred_live::sim::{SimApp, SimReader};
use alfred_live::{ChangeFeed, ChangeKind, Mirror};

fn main() {
    let base = SimApp::tree(14, 3);
    let n = base.len();
    println!("окно: {n} узлов; сегодня любое событие = чтение всех {n}");
    let scenarios: [(&str, fn(&mut SimApp, &ChangeFeed)); 6] = [
        (
            "меняется текст одного узла",
            |a, f| {
                let k = a.keys()[1500];
                a.rename(k, "другой текст");
                f.push(1, k, ChangeKind::Property);
            },
        ),
        (
            "открылся диалог (40 новых узлов под одним)",
            |a, f| {
                let host = a.children(a.root())[3];
                let d = a.add(Some(host), "диалог");
                for i in 0..39 {
                    a.add(Some(d), &format!("кнопка {i}"));
                }
                f.push(1, host, ChangeKind::Children);
            },
        ),
        (
            "тот же диалог, но событие пришло от самого нового узла",
            |a, f| {
                let host = a.children(a.root())[3];
                let d = a.add(Some(host), "диалог");
                for i in 0..39 {
                    a.add(Some(d), &format!("кнопка {i}"));
                }
                f.push(1, d, ChangeKind::Property);
            },
        ),
        (
            "50 строк списка сменили значение",
            |a, f| {
                let list = a.children(a.root())[5];
                for (i, k) in a.children(list).into_iter().take(14).enumerate() {
                    a.rename(k, &format!("строка {i}'"));
                    f.push(1, k, ChangeKind::Property);
                }
                for k in a.children(a.children(list)[0]) {
                    a.rename(k, "x");
                    f.push(1, k, ChangeKind::Property);
                }
            },
        ),
        (
            "один узел и его 3 события подряд (слияние)",
            |a, f| {
                let k = a.keys()[900];
                a.rename(k, "быстро меняется");
                for _ in 0..3 {
                    f.push(1, k, ChangeKind::Property);
                }
            },
        ),
        (
            "шторм: 500 узлов сразу (пересборка вкладки)",
            |a, f| {
                for k in a.keys().into_iter().skip(100).take(500) {
                    a.rename(k, "шторм");
                    f.push(1, k, ChangeKind::Property);
                }
            },
        ),
    ];
    println!(
        "{:<48} {:>8} {:>9} {:>11} {:>11}",
        "перемена", "читать", "логика", "мс при 4,5", "мс при 26"
    );
    for (name, change) in scenarios {
        let mut app = base.clone();
        let feed = ChangeFeed::new(256);
        feed.watch(1);
        let mut m = Mirror::new();
        let _ = m.refresh(feed.drain(1), &mut SimReader::new(&app));
        change(&mut app, &feed);
        let t = Instant::now();
        let mut r = SimReader::new(&app);
        let d = m.refresh(feed.drain(1), &mut r).unwrap_or_default();
        let us = t.elapsed().as_secs_f64() * 1e6;
        let read = d.nodes_read;
        println!(
            "{name:<48} {read:>8} {us:>7.0}µs {:>11.2} {:>11.2}{}",
            read as f64 * 0.0045,
            read as f64 * 0.026,
            if d.full { "  (целиком)" } else { "" }
        );
    }
    println!(
        "{:<48} {n:>8} {:>9} {:>11.2} {:>11.2}",
        "для сравнения: полное чтение",
        "-",
        n as f64 * 0.0045,
        n as f64 * 0.026
    );

    load();
}

/// Нагрузка на очередь: события из нескольких потоков (в жизни их шлёт система в поток событий).
fn load() {
    use std::sync::Arc;
    for threads in [1_usize, 4] {
        let feed = Arc::new(ChangeFeed::new(256));
        feed.watch(1);
        let _ = feed.drain(1);
        let per = 500_000_usize;
        let t = Instant::now();
        let hs: Vec<_> = (0..threads)
            .map(|th| {
                let f = Arc::clone(&feed);
                std::thread::spawn(move || {
                    for i in 0..per {
                        f.push(
                            1,
                            alfred_live::NodeKey(((i + th) % 200) as u64),
                            ChangeKind::Property,
                        );
                    }
                })
            })
            .collect();
        for h in hs {
            let _ = h.join();
        }
        let ns = t.elapsed().as_secs_f64() * 1e9 / (per * threads) as f64;
        println!(
            "очередь, {threads} поток(а), {} событий на 200 узлов: {ns:.0} нс на событие",
            per * threads
        );
    }
}
