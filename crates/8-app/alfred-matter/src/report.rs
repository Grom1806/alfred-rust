//! Замеры показа. Цели названы ведущим, здесь только то, что случилось на самом деле.

use std::time::Duration;

use serde::Serialize;

use crate::sys::Load;

/// Итог показа: читается и человеком, и программой.
#[derive(Debug, Default, Serialize)]
pub struct Report {
    video_card: String,
    dots: usize,
    screen: [u32; 2],
    scale: f32,
    /// От запуска до готовности рисовать.
    start_ms: f32,
    frames: usize,
    /// Сколько прошло между соседними кадрами.
    between_frames_ms: Spread,
    /// Сколько кадр занимал процессор.
    processor_ms: Spread,
    /// Сколько кадр занимал видеокарту.
    video_card_ms: Spread,
    rest: Rest,
    /// Сколько раз показ уходил с экрана, потому что хозяин был занят во весь экран.
    pub(crate) hushed: usize,
    /// Показ закончен раньше: за игру Windows приняла саму материю.
    pub(crate) taken_for_game: bool,
    /// Сколько раз нажали на материю.
    pub(crate) presses: usize,
    memory_at_start_mb: Memory,
    memory_at_end_mb: Memory,
    video_memory_mb: Option<f64>,
    #[serde(skip)]
    raw: [Vec<f32>; 3],
}

/// Разброс замеров.
#[derive(Debug, Default, Serialize)]
struct Spread {
    middle: f32,
    /// Хуже этого только 5 кадров из 100.
    p95: f32,
    /// Хуже этого только 1 кадр из 100.
    p99: f32,
    worst: f32,
}

/// Покой: на экране всё стоит или пусто, и впрок ничего не готовится.
#[derive(Debug, Default, Serialize)]
struct Rest {
    seconds: f64,
    /// Сколько раз поток просыпался.
    wakes: usize,
    /// Время процессора всей программы за этот покой.
    processor_ms: f64,
    /// Сколько памяти занято, когда экран пуст: столько Альфред держал бы весь день.
    memory_on_empty_screen_mb: Memory,
    video_memory_on_empty_screen_mb: Option<f64>,
}

#[derive(Debug, Default, Serialize)]
struct Memory {
    working: f64,
    private: f64,
}

impl From<Load> for Memory {
    fn from(load: Load) -> Self {
        Self {
            working: megabytes(load.working),
            private: megabytes(load.private),
        }
    }
}

fn megabytes(bytes: u64) -> f64 {
    (bytes as f64 / 1_048_576.0 * 10.0).round() / 10.0
}

impl Spread {
    fn of(raw: &mut [f32]) -> Self {
        raw.sort_unstable_by(f32::total_cmp);
        let at = |share: f32| {
            let place = (raw.len() as f32 * share) as usize;
            raw.get(place.min(raw.len().saturating_sub(1)))
                .copied()
                .unwrap_or(0.0)
        };
        Self {
            middle: at(0.5),
            p95: at(0.95),
            p99: at(0.99),
            worst: at(1.0),
        }
    }
}

impl Report {
    pub(crate) fn new(video_card: String, dots: usize, screen: [u32; 2], scale: f32) -> Self {
        Self {
            video_card,
            dots,
            screen,
            scale,
            ..Self::default()
        }
    }

    pub(crate) fn started(&mut self, took: Duration, load: Load) {
        self.start_ms = ms(took);
        self.memory_at_start_mb = load.into();
    }

    pub(crate) fn frames(&self) -> usize {
        self.frames
    }

    /// Кадр: сколько прошло с прошлого, сколько он занял процессор и видеокарту.
    pub(crate) fn frame(&mut self, since: Option<Duration>, work: Duration, video: Option<f32>) {
        self.frames += 1;
        // После покоя промежуток ни о чём не говорит, и его здесь нет.
        self.raw[0].extend(since.map(ms));
        self.raw[1].push(ms(work));
        self.raw[2].extend(video);
    }

    pub(crate) fn rest(&mut self, slept: Duration, before: Load, after: Load) {
        self.rest.seconds += slept.as_secs_f64();
        self.rest.wakes += 1;
        self.rest.processor_ms += after.busy_ms - before.busy_ms;
    }

    /// Экран пуст, вся память для него отпущена.
    pub(crate) fn emptied(&mut self, load: Load, video_memory: Option<u64>) {
        self.rest.memory_on_empty_screen_mb = load.into();
        self.rest.video_memory_on_empty_screen_mb = video_memory.map(megabytes);
    }

    pub(crate) fn ended(&mut self, load: Load, video_memory: Option<u64>) {
        let [between, processor, video] = &mut self.raw;
        self.between_frames_ms = Spread::of(between);
        self.processor_ms = Spread::of(processor);
        self.video_card_ms = Spread::of(video);
        self.memory_at_end_mb = load.into();
        self.video_memory_mb = video_memory.map(megabytes);
    }
}

fn ms(time: Duration) -> f32 {
    time.as_secs_f32() * 1000.0
}
