//! Прогон одного файла через настоящую цепь `VoiceLoop` и разбор её событий в стадии.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use alfred_domain::TurnEvent;
use alfred_ear::{CleanConfig, Cleaner, Ear, FRAME, Recognizer};
use alfred_run::{AudioFrame, LoopEvent, VoiceLoop};
use alfred_turn::{FinalMode, MemoryIntentLog, SystemClock, TurnConfig, TurnEngine};
use alfred_voice::PhraseCache;

use super::Opts;
use super::fakes::{BenchTts, CacheStats};
use crate::hands::Kit;
use crate::setup::desktop::CliDesktop;
use crate::setup::engine::{CliEngine, pick_settings};
use crate::setup::log::CliLog;
use crate::speech::latency::Latency;

/// Тишина после файла, мс: с запасом на самое длинное ожидание конца фразы.
const TAIL_MS: usize = 1500;

/// Часы замера: время звука плюс настоящее время вычислений. С настоящим слухом (`live`) звук
/// подаётся в темпе микрофона и часы настоящие: иначе гипотезы приходят уже после конца фразы,
/// а ожидание финала не попадает в цифры.
struct SimClock {
    base: Instant,
    audio_us: AtomicU64,
    live: bool,
}

impl SimClock {
    fn now(&self) -> Instant {
        if self.live {
            return Instant::now();
        }
        self.base
            + Duration::from_micros(self.audio_us.load(Ordering::Relaxed))
            + self.base.elapsed()
    }
}

/// Итог одного файла: стадии в мс от настоящего конца речи.
#[allow(clippy::struct_excessive_bools)]
#[derive(Default)]
pub(super) struct Row {
    pub(super) name: String,
    pub(super) vad_end: Option<i64>,
    pub(super) text: Option<i64>,
    pub(super) action: Option<i64>,
    pub(super) reply: Option<i64>,
    pub(super) turn_done: Option<i64>,
    /// Первый ответ взят из кэша звука.
    pub(super) cached: bool,
    /// Действие выполнено до конца речи.
    pub(super) early: bool,
    pub(super) how: &'static str,
    pub(super) speculated: bool,
    pub(super) reused: bool,
    /// Настоящее время цикла на один кадр звука, мкс: медиана и худший кадр файла.
    pub(super) frame_p50_us: u32,
    pub(super) frame_max_us: u32,
}

type Loop<R> = VoiceLoop<R, BenchTts, CliDesktop, SystemClock, CliLog>;

/// Установленные программы из индекса на диске (как в живом голосе): нужны замеру слуха,
/// чтобы словарь и разбор знали настоящие названия. Включается `ALFRED_BENCH_APPS=1`.
#[cfg(windows)]
fn installed_apps() -> &'static [alfred_turn::AppListing] {
    static APPS: std::sync::OnceLock<Vec<alfred_turn::AppListing>> = std::sync::OnceLock::new();
    APPS.get_or_init(|| {
        if std::env::var_os("ALFRED_BENCH_APPS").is_none() {
            return Vec::new();
        }
        alfred_windows::AppIndex::spawn()
            .recv_timeout(Duration::from_secs(10))
            .map_or_default(|index| alfred_windows::AppTable::from_index(&index).listings())
    })
}

fn make_engine(kit: &Kit) -> CliEngine {
    let engine = TurnEngine::new(
        CliDesktop::fake(),
        SystemClock::new(),
        CliLog::Memory(MemoryIntentLog::new()),
        // Как в живом голосе: цепочки «открой блокнот и закрой хром» исполняются целиком.
        TurnConfig {
            final_mode: FinalMode::AllClauses,
            ..TurnConfig::default()
        },
    )
    .with_settings(pick_settings(false));
    #[cfg(windows)]
    let engine = {
        let mut engine = engine;
        engine.extend_apps(installed_apps().iter().cloned());
        engine
    };
    kit.attach(engine)
}

fn ms(from: Instant, to: Instant) -> i64 {
    match to.checked_duration_since(from) {
        Some(d) => i64::try_from(d.as_millis()).unwrap_or(i64::MAX),
        None => -i64::try_from(from.duration_since(to).as_millis()).unwrap_or(i64::MAX),
    }
}

/// Один файл через цепь.
#[allow(clippy::too_many_arguments)]
pub(super) fn run_file<R: Recognizer + 'static>(
    name: &str,
    rec: R,
    pcm: &[i16],
    kit: &Kit,
    cache: &PhraseCache,
    stats: &Arc<CacheStats>,
    opts: &Opts,
    live: bool,
) -> Row {
    let sim = Arc::new(SimClock {
        base: Instant::now(),
        audio_us: AtomicU64::new(0),
        live,
    });
    let (ev_tx, ev_rx) = channel::<LoopEvent>();
    let ear = Ear::new(rec).with_cleaner(Cleaner::new(CleanConfig::default()));
    let clock = Arc::clone(&sim);
    let mut lp: Loop<R> = VoiceLoop::new(
        ear,
        make_engine(kit),
        BenchTts::new(cache.clone(), Arc::clone(stats)),
        Some(ev_tx),
    )
    .with_clock(move || clock.now());
    #[cfg(feature = "brain")]
    if opts.use_brain {
        let order = crate::mind::config::parse_order(&opts.brain_order).unwrap_or_default();
        lp = lp.with_brain(crate::mind::brain::build(
            &order,
            &TurnConfig {
                final_mode: FinalMode::AllClauses,
                ..TurnConfig::default()
            },
            kit.shared_memory.clone(),
        ));
        if std::env::var_os("ALFRED_BENCH_REST").is_none() {
            lp.warm_brain();
        }
    }
    let _ = opts;

    let sim_start = sim.base.elapsed();
    // Кадры по 20 мс: тишина в начале (шум для детектора), файл, тишина в конце.
    let mut samples = vec![0i16; 5 * FRAME];
    samples.extend_from_slice(pcm);
    samples.resize(samples.len() + TAIL_MS * 16, 0);
    let (_keep, mut rx) = channel::<AudioFrame>();
    let mut timeline: Vec<(Instant, LoopEvent)> = Vec::new();
    let drain = |t: &mut Vec<(Instant, LoopEvent)>| {
        while let Ok(e) = ev_rx.try_recv() {
            t.push((sim.now(), e));
        }
    };
    let mut frame = [0i16; FRAME];
    let mut frame_us: Vec<u32> = Vec::with_capacity(samples.len() / FRAME + 1);
    for (i, chunk) in samples.chunks(FRAME).enumerate() {
        frame.fill(0);
        frame[..chunk.len()].copy_from_slice(chunk);
        sim.audio_us
            .store((i as u64 + 1) * 20_000, Ordering::Relaxed);
        if live {
            let due = Duration::from_micros((i as u64 + 1) * 20_000);
            std::thread::sleep(due.saturating_sub(sim.base.elapsed().saturating_sub(sim_start)));
        }
        let t_frame = Instant::now();
        lp.push(&frame);
        drain(&mut timeline);
        lp.pump(&mut rx);
        drain(&mut timeline);
        frame_us.push(u32::try_from(t_frame.elapsed().as_micros()).unwrap_or(u32::MAX));
        if timeline
            .iter()
            .any(|(_, e)| matches!(e, LoopEvent::Recognized))
        {
            break;
        }
    }
    let mut row = analyse(name, &timeline);
    frame_us.sort_unstable();
    row.frame_p50_us = frame_us.get(frame_us.len() / 2).copied().unwrap_or(0);
    row.frame_max_us = frame_us.last().copied().unwrap_or(0);
    row
}

/// Стадии файла из событий цикла.
fn analyse(name: &str, timeline: &[(Instant, LoopEvent)]) -> Row {
    let mut row = Row {
        name: name.to_owned(),
        how: "нет конца речи",
        ..Row::default()
    };
    let at = |f: &dyn Fn(&LoopEvent) -> bool| timeline.iter().find(|(_, e)| f(e)).map(|(t, _)| *t);
    let (Some(spe), Some(silence)) = (
        at(&|e| matches!(e, LoopEvent::SpeechEnded)),
        timeline.iter().find_map(|(_, e)| match e {
            LoopEvent::EndSilence { ms } => Some(*ms),
            _ => None,
        }),
    ) else {
        return row;
    };
    let vad_end = i64::from(silence);
    // От настоящего конца речи: момент события минус тишина, которую ждал детектор.
    let rel = |t: Instant| ms(spe, t) + vad_end;
    row.vad_end = Some(vad_end);
    row.text = at(&|e| matches!(e, LoopEvent::Recognized)).map(rel);

    let mut marks = Latency::default();
    for (t, e) in timeline {
        marks.observe(e, *t);
    }
    let last = marks.last_turn();
    let after_end = |v: Option<u64>| v.and_then(|v| i64::try_from(v).ok()).map(|v| v + vad_end);
    // Действие целиком: самый поздний из итогов по ходу речи и отметки хода после финала.
    let recognized_at = at(&|e| matches!(e, LoopEvent::Recognized));
    let early_done = timeline
        .iter()
        .filter(|(t, e)| {
            recognized_at.is_some_and(|r| *t < r)
                && matches!(
                    e,
                    LoopEvent::Turn(TurnEvent::Outcome { outcome, .. }) if outcome.is_success()
                )
        })
        .map(|(t, _)| rel(*t))
        .max();
    row.early = early_done.is_some();
    row.action = early_done.max(after_end(last[4]));
    row.cached = last[6].is_some();
    row.reply = after_end(last[6].or(last[5]));
    row.turn_done = after_end(last[7]);
    row.speculated = timeline
        .iter()
        .any(|(_, e)| matches!(e, LoopEvent::Speculating));
    row.reused = timeline
        .iter()
        .any(|(_, e)| matches!(e, LoopEvent::BrainSent { reused: true }));
    row.how = if timeline
        .iter()
        .any(|(_, e)| matches!(e, LoopEvent::BrainSent { .. }))
    {
        "мозг"
    } else if timeline
        .iter()
        .any(|(_, e)| matches!(e, LoopEvent::NotUnderstood))
    {
        "не понял"
    } else if row.early && last[4].is_none() {
        "рано"
    } else if row.early {
        "частично рано"
    } else if row.action.is_some() {
        "после финала"
    } else {
        "без действия"
    };
    row
}
