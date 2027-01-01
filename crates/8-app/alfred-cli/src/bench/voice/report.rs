//! Отчёт замера: таблица по файлам, перцентили, цели, кэш звука и спекуляция.

use std::fmt::Write as _;
use std::sync::atomic::Ordering;

use super::chain::Row;
use super::fakes::CacheStats;

/// Цели хозяина, мс от конца речи.
const GOAL_ACTION_MS: i64 = 100;

const GOAL_REPLY_MS: i64 = 500;

/// Ранг в отсортированном ряду (ближайший верхний).
fn rank(sorted: &[i64], pct: usize) -> i64 {
    let i = (sorted.len() * pct).div_ceil(100).saturating_sub(1);
    sorted.get(i).copied().unwrap_or(0)
}

fn cell(v: Option<i64>) -> String {
    v.map_or_else(|| "—".to_owned(), |v| v.to_string())
}

/// Таблица и итоги одного прохода по файлам.
pub(super) fn section(label: &str, rows: &[Row]) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "== {label} ==\nфайл | конец по тишине | финал текста | действие | первый ответ | ход готов | как"
    );
    for r in rows {
        let _ = writeln!(
            out,
            "{} | {} | {} | {} | {}{} | {} | {}",
            r.name,
            cell(r.vad_end),
            cell(r.text),
            cell(r.action),
            cell(r.reply),
            if r.cached { " (кэш)" } else { "" },
            cell(r.turn_done),
            r.how
        );
    }
    let cols: [(&str, Vec<i64>); 5] = [
        (
            "конец по тишине",
            rows.iter().filter_map(|r| r.vad_end).collect(),
        ),
        ("финал текста", rows.iter().filter_map(|r| r.text).collect()),
        ("действие", rows.iter().filter_map(|r| r.action).collect()),
        (
            "первый ответ",
            rows.iter().filter_map(|r| r.reply).collect(),
        ),
        (
            "ход готов",
            rows.iter().filter_map(|r| r.turn_done).collect(),
        ),
    ];
    let _ = writeln!(out, "\nИтого по {} файлам:", rows.len());
    for (label, mut v) in cols {
        if v.is_empty() {
            continue;
        }
        v.sort_unstable();
        let _ = writeln!(
            out,
            "  {label}: p50 {} мс, p90 {} мс (n={})",
            rank(&v, 50),
            rank(&v, 90),
            v.len()
        );
    }
    let ok = |f: fn(&Row) -> Option<i64>, goal: i64| {
        let all: Vec<i64> = rows.iter().filter_map(f).collect();
        (all.iter().filter(|v| **v <= goal).count(), all.len())
    };
    let (a, an) = ok(|r| r.action, GOAL_ACTION_MS);
    let (p, pn) = ok(|r| r.reply, GOAL_REPLY_MS);
    let _ = writeln!(
        out,
        "Цели: действие ≤{GOAL_ACTION_MS} мс — {a} из {an}; первый ответ ≤{GOAL_REPLY_MS} мс — {p} из {pn}."
    );
    let early = rows.iter().filter(|r| r.early).count();
    let _ = writeln!(out, "Исполнено до конца речи: {early} из {}.", rows.len());
    out
}

/// Общие итоги: кэш звука и спекуляция.
pub(super) fn footer(rows: &[Row], stats: &CacheStats) -> String {
    let mut out = String::from(
        "Стадии в мс от настоящего конца речи (минус — до конца речи). Слух поддельный отстаёт от звука на 240 мс.\n",
    );
    let (h, m) = (
        stats.hits.load(Ordering::Relaxed),
        stats.misses.load(Ordering::Relaxed),
    );
    let _ = writeln!(
        out,
        "Кэш звука: попаданий {h}, промахов {m} (промах в живую — запрос к синтезатору, здесь не замеряется)."
    );
    // Кадр приходит каждые 20 мс: цикл обязан укладываться с большим запасом, иначе слух отстаёт.
    let mut p50: Vec<u32> = rows.iter().map(|r| r.frame_p50_us).collect();
    p50.sort_unstable();
    let worst = rows.iter().map(|r| r.frame_max_us).max().unwrap_or(0);
    let _ = writeln!(
        out,
        "Цикл на кадр (20 мс звука): медиана {} мкс, худший кадр {worst} мкс (запас до 20000).",
        p50.get(p50.len() / 2).copied().unwrap_or(0)
    );
    let spec = rows.iter().filter(|r| r.speculated).count();
    let reused = rows.iter().filter(|r| r.reused).count();
    let _ = writeln!(
        out,
        "Спекуляция мозга: начата {spec}, использована {reused}."
    );
    out
}
