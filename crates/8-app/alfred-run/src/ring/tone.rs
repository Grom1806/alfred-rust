//! Тон звонка и фильтр, который убирает его из микрофона. Тон одной высоты, мелодии нет.

use std::f32::consts::TAU;

/// Отсчётов в секунду у динамика и у слуха.
const RATE: f32 = 16_000.0;
/// Высота тона, Гц.
const PITCH: f32 = 1_480.0;
/// Основной тон, вторая и третья гармоники: чистый синус на маленьких колонках почти не слышен.
const PARTS: [f32; 3] = [0.80, 0.14, 0.06];
/// Удар: три импульса по 140 мс через 90 мс, края по 25 мс, чтобы не щёлкало.
const PULSES: usize = 3;
const PULSE: usize = 2_240;
const GAP: usize = 1_440;
const EDGE: usize = 400;

/// Ширина одного вырезающего фильтра, Гц. Они стоят по два на частоту: вместе это около 300 Гц, а
/// края импульсов проходят вчетверо тише, чем через один такой же ширины.
const WIDTH: f32 = 200.0;
/// Кусок, по которому решают, один ли это тон: 10 мс.
const BLOCK: usize = 160;
/// Осталась такая доля энергии: в куске был только тон. Усилитель слуха поднял бы и этот остаток,
/// поэтому вместо него кладётся ровный шум комнаты. Голос рядом с тоном оставляет в десятки раз
/// больше.
const ONLY_TONE: f32 = 0.004;
/// Оценка шума комнаты растёт на столько за кусок, а падает сразу: паузы между словами её держат.
const FLOOR_UP: f32 = 1.02;

/// Один удар звонка с размахом `level` (1 это предел 16 бит).
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
pub(super) fn strike(level: f32) -> Vec<i16> {
    let top = level.clamp(0.0, 1.0) * f32::from(i16::MAX);
    let mut pcm = Vec::with_capacity(PULSES * (PULSE + GAP));
    for _ in 0..PULSES {
        for i in 0..PULSE {
            let near = i.min(PULSE - 1 - i).min(EDGE) as f32 / EDGE as f32;
            let soft = 0.5 - 0.5 * (near * TAU / 2.0).cos();
            let at = TAU * PITCH * i as f32 / RATE;
            let wave: f32 = (1_u8..)
                .zip(PARTS)
                .map(|(n, part)| part * (at * f32::from(n)).sin())
                .sum();
            pcm.push((top * soft * wave) as i16);
        }
        pcm.resize(pcm.len() + GAP, 0);
    }
    pcm
}

/// Вырезающий фильтр второго порядка.
#[derive(Debug, Clone, Copy)]
struct Notch {
    b0: f32,
    /// Он же и второй коэффициент обратной связи: у вырезающего фильтра они равны.
    b1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Notch {
    fn new(freq: f32) -> Self {
        let w = TAU * freq / RATE;
        let alpha = w.sin() * WIDTH / (2.0 * freq);
        let a0 = 1.0 + alpha;
        Self {
            b0: 1.0 / a0,
            b1: -2.0 * w.cos() / a0,
            a2: (1.0 - alpha) / a0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    fn step(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * (x - y) + self.z2;
        self.z2 = self.b0 * x - self.a2 * y;
        y
    }
}

/// Микрофон без тона звонка.
#[derive(Debug, Clone)]
pub(super) struct Notches {
    /// По два на каждую высоту. В самом тоне их три, а четвёртую и пятую добавляют дешёвые колонки:
    /// без них сильно искажённый звонок слух принимал за речь.
    bands: [Notch; 10],
    /// Шум комнаты: средний квадрат отсчёта. Полная тишина вместо тона сбила бы слуху его меру
    /// шума, и после удара он принял бы за речь сам шум.
    floor: Option<f32>,
    /// Состояние генератора шума.
    seed: u32,
}

impl Notches {
    pub(super) fn new() -> Self {
        let mut nth = 0_u8;
        let bands = std::array::from_fn(|_| {
            nth += 1;
            Notch::new(PITCH * f32::from(nth.div_ceil(2)))
        });
        Self {
            bands,
            floor: None,
            seed: 1,
        }
    }

    /// Отсчёт шума со средним квадратом `floor`.
    #[allow(clippy::cast_precision_loss)]
    fn hiss(&mut self, floor: f32) -> f32 {
        self.seed = self
            .seed
            .wrapping_mul(1_664_525)
            .wrapping_add(1_013_904_223);
        // Ровный шум от -1 до 1 имеет средний квадрат 1/3.
        let even = (self.seed >> 16) as f32 / 32_768.0 - 1.0;
        even * (floor * 3.0).sqrt()
    }

    /// Дописать в `out` звук `pcm` без тона.
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    pub(super) fn clean(&mut self, pcm: &[i16], out: &mut Vec<i16>) {
        for block in pcm.chunks(BLOCK) {
            let from = out.len();
            let (mut before, mut after) = (0.0_f32, 0.0_f32);
            for &s in block {
                let x = f32::from(s);
                let y = self.bands.iter_mut().fold(x, |x, notch| notch.step(x));
                before += x * x;
                after += y * y;
                out.push(y.round() as i16);
            }
            let floor = self.floor.unwrap_or(0.0);
            if after < before * ONLY_TONE {
                for s in &mut out[from..] {
                    *s = self.hiss(floor).round() as i16;
                }
            } else {
                let now = after / block.len() as f32;
                // Один тихий кусок ещё не шум: сразу вниз, вверх понемногу.
                self.floor = Some(self.floor.map_or(now, |f| now.min(f * FLOOR_UP + 1.0)));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alfred_ear::{CleanConfig, Cleaner, EndOfTurn, FRAME, VadEvent};

    /// Сколько раз слух решил, что заговорили. `cleaner`: с усилителем тихого голоса, как вживую.
    fn starts(pcm: &[i16], cleaner: bool) -> usize {
        let mut vad = EndOfTurn::new();
        let mut agc = Cleaner::new(CleanConfig::default());
        let mut count = 0;
        for frame in pcm.chunks(FRAME) {
            let mut frame = frame.to_vec();
            if cleaner {
                agc.process(&mut frame);
            }
            vad.push(&frame, |e| {
                count += usize::from(e == VadEvent::SpeechStarted);
            });
        }
        count
    }

    fn without_tone(pcm: &[i16]) -> Vec<i16> {
        let mut out = Vec::new();
        Notches::new().clean(pcm, &mut out);
        out
    }

    /// Ровный шум комнаты.
    fn noise(amp: i32) -> impl FnMut() -> f32 {
        let mut x: u32 = 12_345;
        move || {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let r = i32::try_from(x >> 16).unwrap() % (2 * amp + 1) - amp;
            f32::from(i16::try_from(r).unwrap())
        }
    }

    /// Маленькие колонки искажают (квадрат и куб дают высоты, которых в самом тоне нет), а низа ниже
    /// 200 Гц не играют.
    fn through_speakers(pcm: &[i16], peak: f32) -> Vec<f32> {
        const BEND: f32 = 0.35;
        const LOW: f32 = 0.92;
        let mut last = [0.0_f32; 4];
        pcm.iter()
            .map(|&s| {
                let x = f32::from(s) / peak;
                let bent = (x + BEND * x * x + BEND * x * x * x) * peak;
                let once = LOW * (last[1] + bent - last[0]);
                let twice = LOW * (last[3] + once - last[2]);
                last = [bent, once, once, twice];
                twice
            })
            .collect()
    }

    /// Звонок, каким его слышит микрофон: удары каждые две секунды, отражения от стен и шум.
    #[allow(clippy::cast_possible_truncation)]
    fn ring_in_a_room(peak: f32, strikes: usize, hiss: i32) -> Vec<i16> {
        const ECHOES: [(usize, f32); 7] = [
            (0, 1.0),
            (190, 0.55),
            (530, 0.42),
            (1_010, 0.33),
            (1_870, 0.22),
            (3_100, 0.13),
            (5_300, 0.06),
        ];
        let dry = strike(peak / f32::from(i16::MAX));
        let dry = through_speakers(&dry, peak);
        let mut hiss = noise(hiss);
        let mut room: Vec<f32> = (0..32_000 * strikes + 16_000).map(|_| hiss()).collect();
        for n in 0..strikes {
            for (late, part) in ECHOES {
                for (i, s) in dry.iter().enumerate() {
                    room[8_000 + 32_000 * n + late + i] += s * part;
                }
            }
        }
        room.iter()
            .map(|v| v.clamp(-32_768.0, 32_767.0) as i16)
            .collect()
    }

    /// Голос без записи: шум через две форманты, слогами по 180 мс через 60 мс.
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    fn speech(rms: f32, len: usize) -> Vec<i16> {
        let mut breath = noise(1_000);
        let mut state = [[0.0_f32; 2]; 2];
        let raw: Vec<f32> = (0..len)
            .map(|i| {
                let push = breath() + if i % 130 == 0 { 9_000.0 } else { 0.0 };
                let mut sum = 0.0;
                for (s, freq) in state.iter_mut().zip([600.0_f32, 1_250.0]) {
                    let r = 0.97_f32;
                    let y = push + 2.0 * r * (TAU * freq / RATE).cos() * s[0] - r * r * s[1];
                    *s = [y, s[0]];
                    sum += y;
                }
                if i % 3_840 < 2_880 { sum } else { 0.0 }
            })
            .collect();
        let was = (raw.iter().map(|v| v * v).sum::<f32>() / raw.len() as f32).sqrt();
        raw.iter().map(|v| (v * rms / was) as i16).collect()
    }

    /// От еле слышного до громче любого голоса, в тихой комнате и в шумной, через плохие колонки:
    /// слух не принимает звонок за речь ни разу.
    #[test]
    fn the_ring_is_never_taken_for_speech() {
        for (peak, hiss) in [
            (300.0, 12),
            (3_000.0, 3),
            (3_000.0, 80),
            (14_000.0, 12),
            (14_000.0, 200),
        ] {
            let heard = ring_in_a_room(peak, 8, hiss);
            for cleaner in [false, true] {
                let left = starts(&without_tone(&heard), cleaner);
                assert_eq!(left, 0, "размах {peak}, шум {hiss}, усилитель {cleaner}");
            }
            // Без фильтра громкий звонок был бы «речью» на каждом ударе.
            assert!(peak < 1_000.0 || starts(&heard, false) >= 8, "{peak}");
        }
    }

    /// «Стоп» поверх звонка слышен, даже когда голос намного тише него.
    #[test]
    fn a_voice_over_the_ring_is_still_heard() {
        for (peak, rms) in [(3_000.0, 300.0), (8_000.0, 1_000.0), (14_000.0, 600.0)] {
            let mut heard = ring_in_a_room(peak, 3, 40);
            // Слово падает прямо на второй удар.
            for (i, s) in speech(rms, 9_000).into_iter().enumerate() {
                heard[40_000 + i] = heard[40_000 + i].saturating_add(s);
            }
            for cleaner in [false, true] {
                let n = starts(&without_tone(&heard), cleaner);
                assert_eq!(n, 1, "размах {peak}, голос {rms}, усилитель {cleaner}");
            }
        }
    }

    #[test]
    fn a_strike_is_soft_and_no_louder_than_asked() {
        let pcm = strike(0.5);
        assert_eq!(pcm.len(), 3 * (PULSE + GAP));
        assert_eq!((pcm[0], pcm[PULSE - 1]), (0, 0));
        let peak = pcm.iter().map(|s| s.unsigned_abs()).max().unwrap();
        assert!((9_000..=16_384).contains(&peak), "{peak}");
    }
}
