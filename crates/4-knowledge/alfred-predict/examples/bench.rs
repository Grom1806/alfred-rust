//! Замер: модель программы против «способов» на поддельной таблице.
//! `cargo run --release -p alfred-predict --example bench`
//!
//! Мозг здесь подставной: предлагает обычную цепочку для цели, а перед ней 0–2 случайных
//! «спасательных» нажатия. Он не видит скрытого состояния (набор, вопрос, лента), как и мозг,
//! которому не дали состояния программы.
#![allow(
    clippy::print_stdout,
    clippy::cast_precision_loss,
    clippy::field_reassign_with_default
)]

use alfred_predict::sim::Sheet;
use alfred_predict::{Action, Advisor, Learner, State, World, holds};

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

const RESCUE: [&str; 7] = [
    "key:Escape",
    "key:Escape",
    "click:No",
    "click:No",
    "key:Enter",
    "key:Alt",
    "key:Ctrl+W",
];

#[derive(Clone, Copy)]
struct Task {
    kind: &'static str,
    cell: &'static str,
    val: &'static str,
}

fn canon(t: Task) -> Vec<Action> {
    let c = || Action::new("click:cell", t.cell);
    match t.kind {
        "value" => vec![
            c(),
            Action::new("type", t.val),
            Action::new("key:Enter", ""),
        ],
        "bold" => vec![c(), Action::new("click:bold", "")],
        _ => vec![
            c(),
            Action::new("type", t.val),
            Action::new("key:Enter", ""),
            c(),
            Action::new("click:bold", ""),
        ],
    }
}

struct Brain<'a> {
    rng: &'a mut Rng,
    kind: Task,
}
impl Advisor for Brain<'_> {
    fn suggest(&mut self, _: &State, _: &State) -> Vec<Action> {
        way(self.rng, self.kind)
    }
}
fn way(rng: &mut Rng, kind: Task) -> Vec<Action> {
    let mut w: Vec<Action> = (0..rng.next(3))
        .map(|_| Action::new(RESCUE[rng.next(RESCUE.len())], ""))
        .collect();
    w.extend(canon(kind));
    w
}

/// Книга хранит способ с подстановками, как умение: «ячейка», «значение».
fn abstr(w: &[Action], t: Task) -> Vec<Action> {
    w.iter()
        .map(|a| match (a.verb.as_str(), a.arg.as_str()) {
            ("click:cell", c) if c == t.cell => Action::new("click:cell", "$c"),
            ("type", v) if v == t.val => Action::new("type", "$v"),
            _ => a.clone(),
        })
        .collect()
}

fn fill(w: &[Action], t: Task) -> Vec<Action> {
    w.iter()
        .map(|a| match a.arg.as_str() {
            "$c" => Action::new(&a.verb, t.cell),
            "$v" => Action::new(&a.verb, t.val),
            _ => a.clone(),
        })
        .collect()
}

fn start(rng: &mut Rng) -> Sheet {
    let mut s = Sheet::default();
    s.sel = rng.next(6);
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

fn goal(t: Task) -> State {
    let mut g = State::new();
    if t.kind != "bold" {
        g.insert(format!("value@{}", t.cell), t.val.into());
    }
    if t.kind != "value" {
        g.insert(format!("bold@{}", t.cell), "on".into());
    }
    g
}

fn main() {
    let kinds = ["value", "bold", "both"];
    let n = 600;
    let mut rng = Rng(std::env::args()
        .nth(2)
        .and_then(|a| a.parse().ok())
        .unwrap_or(7));
    let mut learner = Learner::default();
    if let Some(p) = std::env::args().nth(1).and_then(|a| a.parse().ok()) {
        learner.probes = p;
    }
    // Опыт «способов»: книга удачных цепочек, как у нынешнего урока; пробы откатываются бесплатно.
    let mut book: Vec<(String, Vec<Action>)> = Vec::new();
    let (mut b_act, mut b_brain, mut good) = (vec![0u32; 6], vec![0u32; 6], vec![0u32; 6]);
    let (mut m_act, mut m_brain, mut m_ok) = (vec![0u32; 6], vec![0u32; 6], vec![0u32; 6]);
    let (mut chk, mut hit) = (vec![0u32; 6], vec![0u32; 6]);
    for i in 0..n {
        let cells = ["A1", "B1", "A2", "B2", "A3", "B3"];
        let vals = ["3", "5", "7", "9"];
        let kind = Task {
            kind: kinds[rng.next(3)],
            cell: cells[rng.next(6)],
            val: vals[rng.next(4)],
        };
        let init = start(&mut rng);
        let g = goal(kind);
        let blk = (i * 6 / n).min(5);

        // Модель программы.
        let (a0, br0, c0, h0) = (
            learner.stats.actions,
            learner.stats.brain,
            learner.stats.checked,
            learner.stats.hits,
        );
        let mut w = init.clone();
        let mut r2 = Rng(i as u64 + 99);
        let ok = learner.achieve(
            &mut w,
            &g,
            &[kind.val.to_string()],
            &mut Brain { rng: &mut r2, kind },
            40,
        );
        m_act[blk] += learner.stats.actions - a0;
        m_brain[blk] += learner.stats.brain - br0;
        chk[blk] += learner.stats.checked - c0;
        hit[blk] += learner.stats.hits - h0;
        m_ok[blk] += u32::from(ok);

        // Способы.
        let mut r3 = Rng(i as u64 + 99);
        let mut done = false;
        let mut tries: Vec<Vec<Action>> = book
            .iter()
            .filter(|(k, _)| k == kind.kind)
            .map(|(_, w)| fill(w, kind))
            .collect();
        let mut asks = 0;
        for round in 0..8 {
            if tries.is_empty() {
                b_brain[blk] += 1;
                asks += 1;
                tries = (0..3).map(|_| way(&mut r3, kind)).collect();
            }
            let w1 = tries.remove(0);
            let mut s = init.clone();
            for a in &w1 {
                s.act(a);
                b_act[blk] += 1;
            }
            if holds(&s.facts(), &g) {
                done = true;
                let abs = abstr(&w1, kind);
                if !book.iter().any(|(k, w)| k == kind.kind && *w == abs) {
                    book.push((kind.kind.to_string(), abs));
                }
                break;
            }
            let _ = (round, asks);
        }
        good[blk] += u32::from(done);
    }
    let per = n / 6;
    println!(
        "блок эпизодов | СПОСОБЫ: успех, действий/эп, просьб мозгу | МОДЕЛЬ: успех, действий/эп, просьб, верных предсказаний"
    );
    for b in 0..6 {
        let p = per as f64;
        println!(
            "{:>3}-{:<3}       | {:>5.1}% {:>5.1} {:>5} | {:>5.1}% {:>5.1} {:>5} {:>5.1}%",
            b * per,
            (b + 1) * per,
            f64::from(good[b]) * 100.0 / p,
            f64::from(b_act[b]) / p,
            b_brain[b],
            f64::from(m_ok[b]) * 100.0 / p,
            f64::from(m_act[b]) / p,
            m_brain[b],
            f64::from(hit[b]) * 100.0 / f64::from(chk[b].max(1))
        );
    }
}
