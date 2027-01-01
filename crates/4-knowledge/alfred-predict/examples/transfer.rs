//! Перенос: выучено на одной «программе», работает на другой с иными названиями действий.
//! `cargo run --release -p alfred-predict --example transfer`
#![allow(clippy::print_stdout)]

use alfred_predict::sim::{Sheet, Sheet2};
use alfred_predict::{Action, Advisor, Learner, State};

struct Rng(u64);
impl Rng {
    fn next(&mut self, n: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) as usize) % n
    }
}

/// Мозг видит названия действий программы, в которой работает.
struct Brain {
    rename: bool,
}
impl Advisor for Brain {
    fn suggest(&mut self, goal: &State, _: &State) -> Vec<Action> {
        let (cell, val) = goal
            .iter()
            .find_map(|(k, v)| k.strip_prefix("value@").map(|c| (c.to_string(), v.clone())))
            .unwrap_or_default();
        let (cl, en) = if self.rename {
            ("tap:Cell", "press:Return")
        } else {
            ("click:cell", "key:Enter")
        };
        vec![
            Action::new(cl, &cell),
            Action::new("type", &val),
            Action::new(en, ""),
        ]
    }
}

fn start(rng: &mut Rng) -> Sheet {
    let mut s = Sheet {
        sel: rng.next(6),
        ..Sheet::default()
    };
    match rng.next(10) {
        0..=2 => {
            s.editing = true;
            s.buf = "junk".into();
        }
        3 => s.dialog = 1,
        4 => s.dialog = 2,
        5 | 6 => s.ribbon = true,
        _ => {}
    }
    s
}

fn goal(rng: &mut Rng) -> (State, String) {
    let cells = ["A1", "B1", "A2", "B2", "A3", "B3"];
    let vals = ["3", "5", "7", "9"];
    let (c, v) = (cells[rng.next(6)], vals[rng.next(4)]);
    let mut g = State::new();
    g.insert(format!("value@{c}"), v.into());
    (g, v.into())
}

fn main() {
    let seeds = 8u64;
    let (mut warm_b, mut warm_a, mut cold_b, mut cold_a) = (0, 0, 0, 0);
    for seed in 1..=seeds {
        let mut rng = Rng(seed);
        let mut taught = Learner::default();
        for _ in 0..200 {
            let (g, v) = goal(&mut rng);
            let mut w = start(&mut rng);
            taught.achieve(&mut w, &g, &[v], &mut Brain { rename: false }, 40);
        }
        let mut cold = Learner::default();
        let (b0, a0) = (taught.stats.brain, taught.stats.actions);
        let mut rng2 = Rng(seed + 1000);
        for _ in 0..50 {
            let (g, v) = goal(&mut rng2);
            let mut w = Sheet2(start(&mut rng2));
            taught.achieve(
                &mut w,
                &g,
                std::slice::from_ref(&v),
                &mut Brain { rename: true },
                40,
            );
            let mut c = Sheet2(w.0.clone());
            let _ = &mut c;
        }
        warm_b += taught.stats.brain - b0;
        warm_a += taught.stats.actions - a0;
        let mut rng3 = Rng(seed + 1000);
        for _ in 0..50 {
            let (g, v) = goal(&mut rng3);
            let mut w = Sheet2(start(&mut rng3));
            cold.achieve(&mut w, &g, &[v], &mut Brain { rename: true }, 40);
        }
        cold_b += cold.stats.brain;
        cold_a += cold.stats.actions;
    }
    let n = f64::from(u32::try_from(seeds).unwrap_or(1)) * 50.0;
    println!("Вторая программа, первые 50 дел, среднее по {seeds} запускам:");
    println!(
        "с переносом (выучено на первой): просьб мозгу {:.1}, действий на дело {:.2}",
        f64::from(warm_b) / (n / 50.0),
        f64::from(warm_a) / n
    );
    println!(
        "с нуля:                          просьб мозгу {:.1}, действий на дело {:.2}",
        f64::from(cold_b) / (n / 50.0),
        f64::from(cold_a) / n
    );
}
