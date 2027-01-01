//! Чистка звука микрофона для детектора речи.
//!
//! Тихий голос детектор не замечает, поэтому звук подтягивается заранее:
//! 1. убирается постоянная составляющая (сдвиг нуля у дешёвых микрофонов);
//! 2. медленная автоматическая регулировка усиления ведёт уровень речи к целевому RMS
//!    (подъём не больше +24 дБ, спад быстрый, чтобы громкое не рвало звук);
//! 3. ограничитель по пику не даёт превысить предел 16 бит;
//! 4. шумовой вентиль без спектра: кадры около уровня шума приглушаются, но плавно, и
//!    уровень шума берётся из той же оценки, что и у детектора речи (падает быстро, растёт
//!    медленно).
//!
//! Чистый Rust, никаких выделений памяти на кадр: звук правится на месте.

use crate::FRAME;
use crate::floor::Quietest;

/// Во сколько раз по энергии кадр должен превосходить шум, чтобы считаться речью.
const SPEECH_RATIO: f32 = 4.0;
/// Постоянная составляющая: шаг следящей средней на отсчёт (~30 мс при 16 кГц).
const DC_ALPHA: f32 = 1.0 / 512.0;
/// Шаг сглаживания шума вниз и вверх (как у детектора речи).
const FLOOR_DOWN: f32 = 0.25;
const FLOOR_UP: f32 = 0.02;
/// Усиление: быстрый спад, рост помедленнее, медленный возврат к единице в тишине (за кадр).
/// Рост не дольше полсекунды: столько звука слух помнит до начала речи (`PREROLL`), а при
/// медленном росте тихая фраза теряла начало.
const GAIN_ATTACK: f32 = 0.3;
const GAIN_RELEASE: f32 = 0.1;
const GAIN_IDLE: f32 = 0.002;
/// Вентиль: шаг сглаживания вниз (в шум) и вверх (в речь).
const GATE_CLOSE: f32 = 0.15;
const GATE_OPEN: f32 = 0.6;

/// Параметры чистки.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CleanConfig {
    /// Целевой RMS речи, отсчётов `i16`.
    pub target_rms: f32,
    /// Наибольший подъём, дБ.
    pub max_gain_db: f32,
    /// Предел пика, отсчётов.
    pub peak_limit: f32,
    /// Во сколько раз приглушаются кадры шума (≤ 1; 1 — вентиль выключен).
    pub gate_floor: f32,
    /// Не считать речью кадры тише этой энергии (средний квадрат отсчёта). Голос с другого конца
    /// комнаты бывает тише RMS 20, а поднятый на +24 дБ RMS 13 детектор уже слышит.
    pub min_speech_energy: f32,
}

impl Default for CleanConfig {
    fn default() -> Self {
        Self {
            target_rms: 3_000.0,
            max_gain_db: 24.0,
            peak_limit: 30_000.0,
            gate_floor: 0.35,
            min_speech_energy: 30.0,
        }
    }
}

/// Чистка звука; состояние между кадрами.
#[derive(Debug, Clone)]
pub struct Cleaner {
    cfg: CleanConfig,
    max_gain: f32,
    dc: f32,
    gain: f32,
    gate: f32,
    floor: Option<f32>,
    quietest: Quietest,
    /// Усиление, с которым закончился предыдущий кадр (для плавного перехода).
    last_applied: f32,
    /// В последнем поданном куске что-то звучало громче шума.
    sounded: bool,
}

impl Cleaner {
    /// Чистка с заданными параметрами.
    #[must_use]
    pub fn new(cfg: CleanConfig) -> Self {
        Self {
            max_gain: 10.0_f32.powf(cfg.max_gain_db / 20.0),
            cfg,
            dc: 0.0,
            gain: 1.0,
            gate: 1.0,
            floor: None,
            quietest: Quietest::new(),
            last_applied: 1.0,
            sounded: false,
        }
    }

    /// Сбросить состояние (смена устройства, начало сессии).
    pub fn reset(&mut self) {
        *self = Self::new(self.cfg);
    }

    /// Текущее усиление регулировки (для проверок и журнала), раз.
    #[must_use]
    pub const fn gain(&self) -> f32 {
        self.gain
    }

    /// Звучало ли в последнем поданном куске что-нибудь громче шума, пусть и тише порога речи. Слово
    /// вполголоса сразу после громкого усиление поднять не успевает, и детектор речи его не слышит.
    #[must_use]
    pub const fn sounded(&self) -> bool {
        self.sounded
    }

    /// Почистить звук на месте. Любая длина; внутри идёт кадрами по 20 мс.
    pub fn process(&mut self, pcm: &mut [i16]) {
        self.sounded = false;
        for chunk in pcm.chunks_mut(FRAME) {
            self.frame(chunk);
        }
    }

    fn frame(&mut self, f: &mut [i16]) {
        // 1. Постоянная составляющая; заодно энергия и пик кадра без нуля.
        let mut energy = 0.0_f32;
        let mut peak = 0.0_f32;
        for s in f.iter_mut() {
            let x = f32::from(*s);
            self.dc += (x - self.dc) * DC_ALPHA;
            let y = x - self.dc;
            energy += y * y;
            peak = peak.max(y.abs());
            *s = to_i16(y);
        }
        #[allow(clippy::cast_precision_loss)]
        let energy = energy / f.len().max(1) as f32;

        // 2. Шум и речь. Первый кадр калибрует шум, как в детекторе речи.
        let floor = self.quietest.lift(energy, self.floor.unwrap_or(energy));
        self.floor = Some(floor);
        let threshold = (floor * SPEECH_RATIO).max(self.cfg.min_speech_energy);
        let speech = energy > threshold;
        self.sounded |= energy > threshold * 0.5;
        if speech {
            let want = (self.cfg.target_rms / energy.sqrt()).clamp(0.05, self.max_gain);
            let k = if want < self.gain {
                GAIN_ATTACK
            } else {
                GAIN_RELEASE
            };
            self.gain += (want - self.gain) * k;
            self.gate += (1.0 - self.gate) * GATE_OPEN;
        } else {
            let k = if energy < floor { FLOOR_DOWN } else { FLOOR_UP };
            self.floor = Some(floor + (energy - floor) * k);
            self.gain += (1.0 - self.gain) * GAIN_IDLE;
            self.gate += (self.cfg.gate_floor.min(1.0) - self.gate) * GATE_CLOSE;
        }

        // 3. Усиление кадра: в речи регулировка, в шуме не выше единицы; плюс вентиль.
        let base = if speech {
            self.gain
        } else {
            self.gain.min(1.0)
        };
        let mut applied = base * self.gate;
        // 4. Ограничитель по пику кадра.
        if peak * applied > self.cfg.peak_limit {
            applied = self.cfg.peak_limit / peak;
        }
        #[allow(clippy::cast_precision_loss)]
        let n = f.len().max(1) as f32;
        let from = self.last_applied;
        for (i, s) in f.iter_mut().enumerate() {
            #[allow(clippy::cast_precision_loss)]
            let t = (i + 1) as f32 / n;
            let g = from + (applied - from) * t;
            *s = to_i16(f32::from(*s) * g);
        }
        self.last_applied = applied;
    }
}

/// Округление с насыщением: вылезти за 16 бит нельзя ни при каком входе.
#[allow(clippy::cast_possible_truncation)]
fn to_i16(x: f32) -> i16 {
    x.round().clamp(-32_768.0, 32_767.0) as i16
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Синус заданной амплитуды (отсчёты), частота ~440 Гц, со сдвигом нуля.
    fn tone(frames: usize, amp: f32, offset: f32) -> Vec<i16> {
        (0..frames * FRAME)
            .map(|i| {
                #[allow(clippy::cast_precision_loss)]
                let t = i as f32 / 16_000.0;
                to_i16(amp * (2.0 * std::f32::consts::PI * 440.0 * t).sin() + offset)
            })
            .collect()
    }

    fn rms(x: &[i16]) -> f32 {
        let s: f32 = x.iter().map(|v| f32::from(*v).powi(2)).sum();
        #[allow(clippy::cast_precision_loss)]
        let n = x.len() as f32;
        (s / n).sqrt()
    }

    /// Шум: детерминированный, малой амплитуды.
    fn noise(frames: usize, amp: i32) -> Vec<i16> {
        let mut state = 12_345_u32;
        (0..frames * FRAME)
            .map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let v = i32::try_from(state >> 16).unwrap_or(0) % (2 * amp + 1) - amp;
                i16::try_from(v).unwrap_or(0)
            })
            .collect()
    }

    fn run(c: &mut Cleaner, mut x: Vec<i16>) -> Vec<i16> {
        c.process(&mut x);
        x
    }

    #[test]
    fn quiet_speech_is_lifted_to_target() {
        let mut c = Cleaner::new(CleanConfig::default());
        // Тишина калибрует шум, затем тихая речь (RMS ≈ 212).
        run(&mut c, noise(10, 4));
        let out = run(&mut c, tone(150, 300.0, 0.0));
        let tail = &out[out.len() - 20 * FRAME..];
        let r = rms(tail);
        assert!((2_000.0..4_500.0).contains(&r), "RMS после регулировки {r}");
    }

    #[test]
    fn gain_never_exceeds_plus_24_db() {
        let mut c = Cleaner::new(CleanConfig::default());
        run(&mut c, noise(10, 1));
        // Очень тихая речь: полный подъём упирается в потолок.
        let src = tone(300, 12.0, 0.0);
        let out = run(&mut c, src.clone());
        assert!(c.gain() <= 15.86, "усиление {}", c.gain());
        let (a, b) = (
            rms(&src[src.len() - 5 * FRAME..]),
            rms(&out[out.len() - 5 * FRAME..]),
        );
        assert!(b / a <= 15.9, "подъём {} раз", b / a);
    }

    #[test]
    fn loud_input_is_limited_not_clipped_hard() {
        let mut c = Cleaner::new(CleanConfig::default());
        run(&mut c, noise(10, 4));
        let out = run(&mut c, tone(60, 32_000.0, 0.0));
        let peak = out.iter().map(|v| i32::from(*v).abs()).max().unwrap_or(0);
        assert!(peak <= 32_767);
        // После схождения регулировки громкое приведено к цели, а не прижато к потолку.
        let r = rms(&out[out.len() - 10 * FRAME..]);
        assert!(r < 6_000.0, "RMS {r}");
    }

    #[test]
    fn dc_offset_is_removed() {
        let mut c = Cleaner::new(CleanConfig::default());
        let out = run(&mut c, tone(100, 200.0, 3_000.0));
        let tail = &out[out.len() - 10 * FRAME..];
        let mean: f32 = tail.iter().map(|v| f32::from(*v)).sum::<f32>() / 3_200.0;
        assert!(mean.abs() < 60.0, "среднее {mean}");
    }

    #[test]
    fn gate_attenuates_noise_but_not_speech_onset() {
        let mut c = Cleaner::new(CleanConfig::default());
        let n = noise(60, 20);
        let out = run(&mut c, n.clone());
        let (before, after) = (rms(&n[40 * FRAME..]), rms(&out[40 * FRAME..]));
        assert!(after < before * 0.6, "шум {before} → {after}");
        // Речь после шума пробивается сразу, вентиль открывается за пару кадров.
        let speech = run(&mut c, tone(6, 4_000.0, 0.0));
        assert!(rms(&speech[2 * FRAME..]) > 1_500.0);
    }

    #[test]
    fn gate_can_be_disabled() {
        let mut c = Cleaner::new(CleanConfig {
            gate_floor: 1.0,
            ..CleanConfig::default()
        });
        let n = noise(60, 20);
        let out = run(&mut c, n.clone());
        let (before, after) = (rms(&n[40 * FRAME..]), rms(&out[40 * FRAME..]));
        assert!(after > before * 0.9, "шум {before} → {after}");
    }

    #[test]
    fn any_slice_length_and_empty_are_fine() {
        let mut c = Cleaner::new(CleanConfig::default());
        c.process(&mut []);
        let mut v = tone(3, 1_000.0, 0.0);
        for part in v.chunks_mut(37) {
            c.process(part);
        }
        c.reset();
        assert!((c.gain() - 1.0).abs() < f32::EPSILON);
    }
}
