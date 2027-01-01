//! Конец фразы по энергии: кадры по 20 мс, гистерезис, плавающий порог шума.
//!
//! Только целочисленный разбор кадров и `f32`; на кадр ничего не выделяется.

use crate::floor::Quietest;

/// Отсчётов в кадре: 20 мс при 16 кГц.
pub const FRAME: usize = 320;
/// Длина кадра, мс.
pub const FRAME_MS: u32 = 20;
const FRAME_F: f32 = 320.0;

/// Параметры детектора.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VadConfig {
    /// Сколько громких кадров подряд — начало речи.
    pub start_frames: u8,
    /// Сколько тишины подряд — конец речи, мс.
    pub end_silence_ms: u32,
    /// Нижняя граница порога: средний квадрат отсчёта (≈ квадрат RMS). 40 000 ≈ RMS 200.
    pub min_energy: f32,
    /// Во сколько раз (по энергии) речь должна превосходить шум.
    pub ratio: f32,
}

impl Default for VadConfig {
    fn default() -> Self {
        Self {
            start_frames: 3,
            end_silence_ms: 600,
            min_energy: 40_000.0,
            ratio: 4.0,
        }
    }
}

/// Событие детектора.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VadEvent {
    /// Речь началась (на последнем из `start_frames` кадров).
    SpeechStarted,
    /// После речи прошла тишина `end_silence_ms`.
    SpeechEnded,
}

#[derive(Debug, Clone, Copy)]
enum State {
    Idle { above: u8 },
    Speech { quiet: u32 },
}

/// Детектор начала и конца фразы.
#[derive(Debug, Clone)]
pub struct EndOfTurn {
    cfg: VadConfig,
    end_frames: u32,
    /// Временный предел тишины для текущей фразы (сбрасывается на начале и конце речи).
    fast_frames: Option<u32>,
    /// Тишина, после которой кончилась последняя фраза, мс (для замеров).
    last_end_ms: u32,
    buf: [i16; FRAME],
    filled: usize,
    /// Плавающая оценка энергии шума; `None` до первого кадра.
    floor: Option<f32>,
    quietest: Quietest,
    state: State,
}

impl EndOfTurn {
    /// Детектор с параметрами по умолчанию (конец через 600 мс тишины).
    pub fn new() -> Self {
        Self::with_config(VadConfig::default())
    }

    /// Детектор с заданными параметрами.
    pub fn with_config(cfg: VadConfig) -> Self {
        Self {
            end_frames: cfg.end_silence_ms.div_ceil(FRAME_MS).max(1),
            fast_frames: None,
            last_end_ms: 0,
            cfg,
            buf: [0; FRAME],
            filled: 0,
            floor: None,
            quietest: Quietest::new(),
            state: State::Idle { above: 0 },
        }
    }

    /// Сократить тишину до конца для текущей фразы (`Some(мс)`) или вернуть обычную (`None`).
    /// Не длиннее обычной; действует до начала или конца фразы.
    pub fn set_fast_end(&mut self, ms: Option<u32>) {
        self.fast_frames = ms.map(|m| m.div_ceil(FRAME_MS).max(1).min(self.end_frames));
    }

    /// Сколько мс тишины ждали перед концом последней фразы.
    pub const fn last_end_ms(&self) -> u32 {
        self.last_end_ms
    }

    /// Сколько мс подряд тихо внутри ещё не законченной фразы.
    pub fn pause_ms(&self) -> u32 {
        match self.state {
            State::Speech { quiet } => quiet * FRAME_MS,
            State::Idle { .. } => 0,
        }
    }

    /// Идёт ли сейчас речь.
    pub fn is_speaking(&self) -> bool {
        matches!(self.state, State::Speech { .. })
    }

    /// Начать заново: шум переоценивается, незавершённый кадр забыт.
    pub fn reset(&mut self) {
        self.filled = 0;
        self.floor = None;
        self.quietest = Quietest::new();
        self.fast_frames = None;
        self.state = State::Idle { above: 0 };
    }

    /// Подать звук любой длины. Первый кадр считается шумом (калибровка порога). События отдаются по ходу, в порядке кадров.
    pub fn push(&mut self, mut pcm: &[i16], mut on: impl FnMut(VadEvent)) {
        while !pcm.is_empty() {
            let take = (FRAME - self.filled).min(pcm.len());
            self.buf[self.filled..self.filled + take].copy_from_slice(&pcm[..take]);
            self.filled += take;
            pcm = &pcm[take..];
            if self.filled == FRAME {
                self.filled = 0;
                let energy = frame_energy(&self.buf);
                if let Some(ev) = self.step(energy) {
                    on(ev);
                }
            }
        }
    }

    fn step(&mut self, energy: f32) -> Option<VadEvent> {
        let floor = self.quietest.lift(energy, self.floor.unwrap_or(energy));
        self.floor = Some(floor);
        let threshold = (floor * self.cfg.ratio).max(self.cfg.min_energy);
        match self.state {
            State::Idle { above } => {
                if energy > threshold {
                    let above = above + 1;
                    if above >= self.cfg.start_frames {
                        self.state = State::Speech { quiet: 0 };
                        self.fast_frames = None;
                        return Some(VadEvent::SpeechStarted);
                    }
                    self.state = State::Idle { above };
                } else {
                    // Шум падает быстро, растёт медленно: короткий всплеск порог не поднимет.
                    let k = if energy < floor { 0.25 } else { 0.02 };
                    self.floor = Some(floor + (energy - floor) * k);
                    self.state = State::Idle { above: 0 };
                }
                None
            }
            State::Speech { quiet } => {
                // Гистерезис: чтобы остаться в речи, хватает половины порога начала.
                if energy > threshold * 0.5 {
                    self.state = State::Speech { quiet: 0 };
                    return None;
                }
                let quiet = quiet + 1;
                if quiet >= self.fast_frames.unwrap_or(self.end_frames) {
                    self.last_end_ms = quiet * FRAME_MS;
                    self.fast_frames = None;
                    self.state = State::Idle { above: 0 };
                    return Some(VadEvent::SpeechEnded);
                }
                self.state = State::Speech { quiet };
                None
            }
        }
    }
}

impl Default for EndOfTurn {
    fn default() -> Self {
        Self::new()
    }
}

/// Средний квадрат отсчёта в кадре.
fn frame_energy(frame: &[i16; FRAME]) -> f32 {
    let sum: f32 = frame
        .iter()
        .map(|&s| {
            let v = f32::from(s);
            v * v
        })
        .sum();
    sum / FRAME_F
}

#[cfg(test)]
mod tests {
    use super::*;

    fn silence(frames: usize) -> Vec<i16> {
        vec![0; frames * FRAME]
    }

    /// Синус 440 Гц, амплитуда 8000.
    fn sine(frames: usize) -> Vec<i16> {
        (0..frames * FRAME)
            .map(|i| {
                let t = f32::from(u16::try_from(i % 16_000).unwrap()) / 16_000.0;
                #[allow(clippy::cast_possible_truncation)]
                let s = (8000.0 * (t * 440.0 * std::f32::consts::TAU).sin()) as i16;
                s
            })
            .collect()
    }

    /// Детерминированный шум с амплитудой `amp`.
    fn noise(frames: usize, amp: i16) -> Vec<i16> {
        let mut x: u32 = 12_345;
        (0..frames * FRAME)
            .map(|_| {
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let r = i32::try_from(x >> 16).unwrap() % (2 * i32::from(amp) + 1) - i32::from(amp);
                i16::try_from(r).unwrap()
            })
            .collect()
    }

    /// Подать по кадру, вернуть (номер кадра с нуля, событие).
    fn run(vad: &mut EndOfTurn, pcm: &[i16]) -> Vec<(usize, VadEvent)> {
        let mut got = Vec::new();
        for (i, f) in pcm.chunks(FRAME).enumerate() {
            vad.push(f, |e| got.push((i, e)));
        }
        got
    }

    #[test]
    fn start_after_three_frames_end_after_600ms() {
        let mut pcm = silence(10);
        pcm.extend(sine(20));
        pcm.extend(silence(40));
        let got = run(&mut EndOfTurn::new(), &pcm);
        // речь с кадра 10: третий громкий кадр — индекс 12; тишина с кадра 30: 30-й тихий — 59.
        assert_eq!(
            got,
            vec![(12, VadEvent::SpeechStarted), (59, VadEvent::SpeechEnded)]
        );
    }

    #[test]
    fn fast_end_shortens_one_phrase_and_never_lengthens() {
        let mut pcm = silence(10);
        pcm.extend(sine(20));
        pcm.extend(silence(40));
        let mut vad = EndOfTurn::new();
        vad.set_fast_end(Some(460));
        // Пока фраза не началась, значение действует, но начало речи его сбрасывает.
        let got = run(&mut vad, &pcm);
        assert_eq!(got[1], (59, VadEvent::SpeechEnded));
        let mut vad = EndOfTurn::new();
        let mut first = silence(10);
        first.extend(sine(20));
        let _ = run(&mut vad, &first);
        vad.set_fast_end(Some(460));
        let got = run(&mut vad, &silence(40));
        // 460 мс = 23 кадра тишины.
        assert_eq!(got, vec![(22, VadEvent::SpeechEnded)]);
        let mut vad = EndOfTurn::new();
        vad.set_fast_end(Some(5000));
        assert_eq!(vad.fast_frames, Some(30));
    }

    #[test]
    fn short_blip_is_ignored() {
        let mut pcm = silence(5);
        pcm.extend(sine(2));
        pcm.extend(silence(50));
        assert!(run(&mut EndOfTurn::new(), &pcm).is_empty());
    }

    #[test]
    fn pause_shorter_than_limit_keeps_phrase() {
        let mut pcm = silence(1);
        pcm.extend(sine(10));
        pcm.extend(silence(20)); // 400 мс < 600 мс
        pcm.extend(sine(10));
        pcm.extend(silence(35));
        let got = run(&mut EndOfTurn::new(), &pcm);
        assert_eq!(
            got,
            vec![(3, VadEvent::SpeechStarted), (70, VadEvent::SpeechEnded)]
        );
    }

    #[test]
    fn odd_chunk_sizes_give_same_events() {
        let mut pcm = silence(10);
        pcm.extend(sine(20));
        pcm.extend(silence(40));
        let mut vad = EndOfTurn::new();
        let mut kinds = Vec::new();
        for c in pcm.chunks(7) {
            vad.push(c, |e| kinds.push(e));
        }
        assert_eq!(kinds, vec![VadEvent::SpeechStarted, VadEvent::SpeechEnded]);
    }

    #[test]
    fn steady_noise_is_learned_not_speech() {
        let cfg = VadConfig {
            min_energy: 100.0,
            ..VadConfig::default()
        };
        let mut vad = EndOfTurn::with_config(cfg);
        // Шум ±1000 (энергия ≈ 3,3·10^5) намного выше min_energy, но он постоянный.
        assert!(run(&mut vad, &noise(100, 1000)).is_empty());
        // Голос поверх шума всё же слышен.
        let got = run(&mut vad, &sine(10));
        assert_eq!(got, vec![(2, VadEvent::SpeechStarted)]);
    }

    #[test]
    fn noise_that_starts_after_silence_does_not_hold_the_phrase() {
        for clean in [false, true] {
            let mut pcm = silence(50);
            pcm.extend(noise(500, 1000));
            // Речь с короткими провалами поверх шума: длинная фраза не режется.
            let words = pcm.len() / FRAME;
            for _ in 0..40 {
                pcm.extend(sine(20));
                pcm.extend(noise(5, 1000));
            }
            pcm.extend(noise(50, 1000));
            if clean {
                crate::Cleaner::new(crate::CleanConfig::default()).process(&mut pcm);
            }
            let got = run(&mut EndOfTurn::new(), &pcm);
            let ends: Vec<_> = got
                .iter()
                .filter(|(_, e)| *e == VadEvent::SpeechEnded)
                .collect();
            assert_eq!(ends.len(), 2, "чистка {clean}: {got:?}");
            assert!(ends[0].0 < 50 + 250, "шум кончился за 5 с: {got:?}");
            assert!(ends[1].0 > words + 1000, "фраза цела: {got:?}");
        }
    }

    #[test]
    fn quiet_noise_below_minimum_is_silence() {
        assert!(run(&mut EndOfTurn::new(), &noise(100, 50)).is_empty());
    }

    #[test]
    fn custom_silence_limit() {
        let cfg = VadConfig {
            end_silence_ms: 100,
            ..VadConfig::default()
        };
        let mut pcm = silence(1);
        pcm.extend(sine(5));
        pcm.extend(silence(10));
        let got = run(&mut EndOfTurn::with_config(cfg), &pcm);
        // речь с кадра 1: старт на кадре 3; тишина с кадра 6, пятый тихий кадр — 10.
        assert_eq!(
            got,
            vec![(3, VadEvent::SpeechStarted), (10, VadEvent::SpeechEnded)]
        );
    }

    #[test]
    fn reset_forgets_speech() {
        let mut vad = EndOfTurn::new();
        let mut pcm = silence(1);
        pcm.extend(sine(5));
        run(&mut vad, &pcm);
        assert!(vad.is_speaking());
        vad.reset();
        assert!(!vad.is_speaking());
    }
}
