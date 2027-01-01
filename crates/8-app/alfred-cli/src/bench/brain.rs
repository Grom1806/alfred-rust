//! Замер ожидания мозга: `alfred --bench-brain [--reps N] [--brain] [--brain-order СПИСОК] [--brain-race]`.
//!
//! Каждая готовая фраза проходит весь путь хода: ярус, ворота, строки плана, руки на поддельном
//! столе. Печатаются p50 и p95 стадий: первый токен, первая строка плана, первое действие и ход
//! целиком. Без `--brain` мозги поддельные (сценарий с задержками, сеть и подписки не трогаются).
//! С `--brain` идут настоящие мозги по `--brain-order`; платный ключ Anthropic в замер не входит
//! никогда: он стоит денег за каждый ход, а замер повторяет фразы много раз.
//! Тексты фраз и ответов не печатаются.

use std::fmt::Write as _;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use alfred_brains::fake::{Script, ScriptedBrain, text_script};
use alfred_brains::{Brain as Model, BrainRouter, Tier, TieredBrain, Trust};
use alfred_domain::{Stage, TurnEvent};
use alfred_run::PromptSource;
use alfred_turn::{
    CancelToken, FakeSettings, MemoryIntentLog, SkillBook, SystemClock, TurnConfig, TurnEngine,
};

use crate::bench::ui::{DEFAULT_REPS, percentile};
use crate::mind::brain::{Asked, Brain};
use crate::mind::config::Backend;
use crate::mind::memory_ctx::MemoryPrompt;
use crate::setup::desktop::CliDesktop;
use crate::setup::log::CliLog;

/// Готовые фразы: простые уходят быстрой модели, сложные главной, одна заставляет быструю
/// передать ход (она в сценарии отвечает `escalate`).
const PHRASES: &[&str] = &[
    "открой блокнот",
    "сверни хром",
    "тёмная тема",
    "громкость на тридцать",
    "сделай что-нибудь красивое",
    "открой блокнот и потом сверни хром",
    "открой калькулятор, затем закрой телеграм",
];

/// Параметры замера.
pub(crate) struct Opts {
    pub(crate) reps: usize,
    /// Настоящие мозги вместо поддельных.
    pub(crate) real: bool,
    pub(crate) order: Vec<Backend>,
}

impl Opts {
    pub(crate) const fn default_reps() -> usize {
        DEFAULT_REPS
    }
}

/// Отсчёты одной стадии по всем ходам, мкс.
#[derive(Default)]
struct Series {
    first_token: Vec<u64>,
    first_line: Vec<u64>,
    first_action: Vec<u64>,
    /// Строка `done` дочитана: с этого мига ждать мозга незачем.
    end_line: Vec<u64>,
    total: Vec<u64>,
    /// Ход целиком по часам: от фразы до возврата управления, вместе с отпусканием хвоста.
    turn_done: Vec<u64>,
}

impl Series {
    fn rows(&self) -> [(&'static str, &Vec<u64>); 6] {
        [
            ("первый токен мозга", &self.first_token),
            ("первая строка плана", &self.first_line),
            ("первое действие", &self.first_action),
            ("end_line (done)", &self.end_line),
            ("ход (маркер)", &self.total),
            ("turn_done (часы)", &self.turn_done),
        ]
    }
}

/// Серии по ярусам и общие.
#[derive(Default)]
struct ByTier {
    fast: Series,
    main: Series,
    all: Series,
}

fn first(events: &[TurnEvent], want: Stage) -> Option<u64> {
    events.iter().find_map(|e| match e {
        TurnEvent::Mark { stage, at_us, .. } if *stage == want => Some(*at_us),
        _ => None,
    })
}

/// Стадии одного хода из событий.
fn record(s: &mut Series, events: &[TurnEvent], wall: Duration) {
    for (v, stage) in [
        (&mut s.first_token, Stage::BrainFirstToken),
        (&mut s.first_line, Stage::PlanLine),
        (&mut s.first_action, Stage::ActionStarted),
        (&mut s.end_line, Stage::EndLine),
        (&mut s.total, Stage::Finished),
    ] {
        if let Some(us) = first(events, stage) {
            v.push(us);
        }
    }
    s.turn_done
        .push(u64::try_from(wall.as_micros()).unwrap_or(u64::MAX));
}

fn pct(v: &[u64], p: usize) -> Duration {
    let mut d: Vec<Duration> = v.iter().map(|us| Duration::from_micros(*us)).collect();
    d.sort_unstable();
    percentile(&d, p)
}

fn row(label: &str, v: &[u64]) -> String {
    format!(
        "{label:<22} | {:>3} | {:>8.1} | {:>8.1}",
        v.len(),
        pct(v, 50).as_secs_f64() * 1000.0,
        pct(v, 95).as_secs_f64() * 1000.0
    )
}

/// Сколько после строки `done` мозг ещё возится со своим итогом (`result`): у настоящего CLI это
/// десятки и сотни миллисекунд; ход, который его ждёт, столько и теряет.
const RESULT_LAG: Duration = Duration::from_millis(300);

/// Сценарий с явной строкой `done` и запоздавшим итогом.
fn plan_script(first: Duration, text: &str, tokens: (u64, u64)) -> Script {
    let mut v = text_script(first, text, tokens);
    if let Some((at, ev)) = v.pop() {
        v.push((at + RESULT_LAG, ev));
    }
    v
}

/// Поддельный мозг: быстрая отвечает за ~120 мс, главная за ~650 мс; на «красивое» быстрая
/// просит передать ход. Задержки заданы, чтобы видеть вклад яруса, а не сети.
fn fake_brain() -> alfred_run::Brain {
    let (fast, _) = ScriptedBrain::with(
        "fake-fast",
        Trust::Subscription,
        Box::new(|req| {
            if req.user.contains("красив") {
                text_script(Duration::from_millis(110), "escalate\n", (400, 2))
            } else {
                plan_script(
                    Duration::from_millis(120),
                    "open notepad\nsay Готово.\ndone\n",
                    (400, 8),
                )
            }
        }),
    );
    let (main, _) = ScriptedBrain::fixed(
        "fake-main",
        Trust::Subscription,
        plan_script(
            Duration::from_millis(650),
            "open notepad\nsay Готово.\ndone\n",
            (400, 12),
        ),
    );
    let router: Box<dyn Model> = Box::new(BrainRouter::new(vec![Box::new(main)]));
    let tiered = TieredBrain::new(Box::new(fast), router);
    let source: Box<dyn PromptSource> = Box::new(MemoryPrompt::new(None, false));
    alfred_run::Brain::new(Box::new(tiered), source, &TurnConfig::default())
}

fn engine() -> crate::mind::brain::Engine {
    TurnEngine::new(
        CliDesktop::fake(),
        SystemClock::new(),
        CliLog::Memory(MemoryIntentLog::new()),
        TurnConfig::default(),
    )
    .with_settings(std::sync::Arc::new(FakeSettings::new()))
    .with_skills(SkillBook::in_memory())
}

/// Прогон: `reps` кругов по готовым фразам. Возвращает серии и число отказов мозга.
fn measure(brain: &mut Brain, reps: usize) -> (ByTier, usize) {
    let mut engine = engine();
    let cancel = CancelToken::new();
    let mut series = ByTier::default();
    let mut failures = 0;
    for _ in 0..reps {
        for phrase in PHRASES {
            let t0 = Instant::now();
            match brain.ask(&mut engine, phrase, &cancel) {
                Asked::Plan(plan, failure) => {
                    let wall = t0.elapsed();
                    let own = match Tier::for_phrase(phrase) {
                        Tier::Fast => &mut series.fast,
                        Tier::Main => &mut series.main,
                    };
                    record(own, &plan.events, wall);
                    record(&mut series.all, &plan.events, wall);
                    failures += usize::from(failure.is_some());
                }
                Asked::Unavailable(_) => failures += 1,
            }
        }
    }
    (series, failures)
}

fn report(series: &ByTier, failures: usize) -> String {
    let mut out = String::new();
    for (tier, s) in [
        ("ярус быстрый", &series.fast),
        ("ярус главный", &series.main),
        ("все ходы", &series.all),
    ] {
        let _ = writeln!(out, "{tier}");
        out.push_str("этап                   |   n |   p50 мс |   p95 мс\n");
        for (label, v) in s.rows() {
            out.push_str(&row(label, v));
            out.push('\n');
        }
    }
    let _ = writeln!(out, "отказов мозга: {failures}");
    out
}

/// Точка входа `--bench-brain`.
pub(crate) fn run(opts: &Opts) -> ExitCode {
    let reps = opts.reps.max(1);
    let (mut brain, note) = if opts.real {
        let mut order: Vec<Backend> = opts.order.clone();
        // Платный ключ в замер не входит: каждый повтор стоил бы денег.
        order.retain(|b| *b != Backend::Anthropic);
        if order.is_empty() {
            return crate::setup::out::print_line(
                "замер: нет подписочных или локальных мозгов в порядке",
            );
        }
        (
            Brain::new(&order, None),
            "настоящие мозги (без платного ключа)",
        )
    } else {
        let inner = fake_brain();
        (
            Brain::from_inner(inner),
            "поддельные мозги с заданными задержками",
        )
    };
    let (series, failures) = measure(&mut brain, reps);
    let text = format!(
        "замер мозга: {note}, фраз {} x {reps}\n{}\n{}",
        PHRASES.len(),
        crate::mind::memory_ctx::sizes_line(),
        report(&series, failures)
    );
    let _ = crate::setup::out::print_line(text.trim_end());
    if failures > 0 && !opts.real {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fake_run_reports_every_stage_and_fast_tier_beats_main() {
        let inner = fake_brain();
        let mut brain = Brain::from_inner(inner);
        let (series, failures) = measure(&mut brain, 1);
        assert_eq!(failures, 0);
        assert_eq!(series.all.turn_done.len(), PHRASES.len());
        assert!(!series.fast.turn_done.is_empty() && !series.main.turn_done.is_empty());
        for s in [&series.fast, &series.main] {
            assert!(!s.first_token.is_empty());
            assert!(!s.first_line.is_empty());
            assert!(!s.first_action.is_empty());
            assert!(
                !s.end_line.is_empty(),
                "строка done должна оставлять отметку"
            );
        }
        // Простая фраза с быстрой моделью заметно быстрее главной (650 мс).
        let fast_wall = Duration::from_micros(series.fast.turn_done[0]);
        let main_wall = Duration::from_micros(series.main.turn_done[0]);
        assert!(fast_wall < main_wall, "{fast_wall:?} {main_wall:?}");
        let text = report(&series, failures);
        assert!(text.contains("первый токен мозга") && text.contains("p95"));
        assert!(text.contains("end_line") && text.contains("turn_done"));
        assert!(text.contains("ярус быстрый") && text.contains("ярус главный"));
    }

    #[test]
    fn turn_does_not_wait_for_the_late_result_after_done() {
        let mut brain = Brain::from_inner(fake_brain());
        let (series, _) = measure(&mut brain, 1);
        // Главная: done на ~0,67 с, итог мозга позже на RESULT_LAG; ход заканчивается без него.
        let main = Duration::from_micros(series.main.turn_done[0]);
        assert!(main < Duration::from_millis(650) + RESULT_LAG, "{main:?}");
    }

    #[test]
    fn percentile_rows_are_formatted() {
        let r = row("x", &[1000, 2000, 3000, 4000]);
        assert!(r.contains("2.0") && r.contains("4.0"), "{r}");
    }
}
