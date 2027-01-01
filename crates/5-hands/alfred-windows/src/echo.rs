//! Звук динамиков в микрофоне: видео, игра и голос самого Альфреда вычитаются до слуха.
//!
//! Windows отдаёт копию того, что уходит в динамики. По ней эхоподавитель WebRTC (AEC3 из
//! `sonora`, чистый Rust) убирает из микрофона то же самое, пришедшее через комнату. Голос хозяина
//! поверх видео остаётся. Динамики молчат: микрофон идёт как есть и ничего не считается.

// Копию звука даёт только Windows; на других ОС вычитание проверяют тесты.
#![cfg_attr(not(windows), allow(dead_code))]

use std::collections::VecDeque;

use sonora::config::{EchoCanceller, TransparentModeType};
use sonora::{AudioProcessing, Config, StreamConfig};

use crate::audio::MIC_RATE;
use crate::resample::{DeviceFormat, Resampler, f32_to_i16, to_mono_f32};

/// Эхоподавитель работает кусками по 10 мс.
const STEP: usize = 160;
/// Столько звука динамиков может скопиться; больше значит, что часы устройств разошлись.
const MAX_AHEAD: usize = STEP * 10;
/// Эхо в комнате живёт дольше самого звука, а паузы в речи с экрана короче этого: шагов по 10 мс.
const TAIL: u32 = 300;
/// Тише этого динамики молчат (около -70 дБ).
const SILENT: i16 = 10;

/// Сколько шагов сравнивается, чтобы заметить эхо: 2 с.
const WINDOW: usize = 200;
/// Насколько эхо может отстать от динамиков, шагов.
const LAGS: usize = 25;
/// Как часто сравнивать, шагов.
const LOOK_EVERY: usize = 25;
/// Такое сходство громкостей значит, что микрофон слышит динамики. Чужая речь столько не набирает.
const ALIKE: f32 = 0.9;
/// Тише этого громкость не различается, дБ.
const FLOOR_DB: f32 = -60.0;

/// Слышит ли микрофон динамики вообще. В наушниках эха нет, а подавитель в первые секунды глушил бы
/// голос хозяина.
#[derive(Default)]
struct Trace {
    far: VecDeque<f32>,
    mic: VecDeque<f32>,
    since: usize,
    found: bool,
}

impl Trace {
    fn heard(&mut self, far: &[i16], mic: &[i16]) -> bool {
        if self.found {
            return true;
        }
        self.far.push_back(loudness(far));
        self.mic.push_back(loudness(mic));
        if self.far.len() > WINDOW + LAGS {
            self.far.pop_front();
            self.mic.pop_front();
        }
        self.since += 1;
        if self.since >= LOOK_EVERY && self.far.len() == WINDOW + LAGS {
            self.since = 0;
            let mic = &self.mic.make_contiguous()[LAGS..];
            let far = self.far.make_contiguous();
            self.found = (0..LAGS).any(|lag| alike(&far[LAGS - lag..][..WINDOW], mic) >= ALIKE);
            if self.found {
                (self.far, self.mic) = Default::default();
            }
        }
        self.found
    }
}

/// Громкость куска, дБ от полной шкалы.
fn loudness(pcm: &[i16]) -> f32 {
    let sum: f32 = pcm.iter().map(|&s| (f32::from(s) / 32768.0).powi(2)).sum();
    #[allow(clippy::cast_precision_loss)]
    let mean = sum / pcm.len().max(1) as f32;
    (10.0 * mean.max(1e-10).log10()).max(FLOOR_DB)
}

/// Насколько две громкости меняются вместе, до 1.0. Ровный звук ни на что не похож.
fn alike(a: &[f32], b: &[f32]) -> f32 {
    #[allow(clippy::cast_precision_loss)]
    let n = a.len().max(1) as f32;
    let (ma, mb) = (a.iter().sum::<f32>() / n, b.iter().sum::<f32>() / n);
    let (mut ab, mut aa, mut bb) = (0.0, 0.0, 0.0);
    for (one, two) in a.iter().zip(b) {
        let (one, two) = (one - ma, two - mb);
        ab += one * two;
        aa += one * one;
        bb += two * two;
    }
    // Размах меньше 3 дБ это шум, а не речь.
    if aa.min(bb) < 9.0 * n {
        return 0.0;
    }
    ab / (aa * bb).sqrt()
}

/// Вычитатель звука динамиков.
pub(crate) struct Echo {
    apm: AudioProcessing,
    fmt: DeviceFormat,
    rs: Resampler,
    mono: Vec<f32>,
    res: Vec<f32>,
    /// Сыграно динамиками и ещё не сопоставлено с микрофоном.
    played: VecDeque<i16>,
    /// Звук динамиков идёт без разрывов.
    flowing: bool,
    /// Сколько шагов ещё вычитать.
    left: u32,
    trace: Trace,
}

impl Echo {
    /// `fmt` это формат звука динамиков.
    pub(crate) fn new(fmt: DeviceFormat) -> Self {
        let config = Config {
            // Наушники посреди дела: подавитель сам замечает, что эха больше нет.
            echo_canceller: Some(EchoCanceller {
                transparent_mode: TransparentModeType::Hmm,
                ..EchoCanceller::default()
            }),
            ..Config::default()
        };
        Self {
            apm: AudioProcessing::builder()
                .config(config)
                .capture_config(StreamConfig::new(MIC_RATE, 1))
                .render_config(StreamConfig::new(MIC_RATE, 1))
                .build(),
            fmt,
            rs: Resampler::new(fmt.rate, MIC_RATE),
            mono: Vec::new(),
            res: Vec::new(),
            played: VecDeque::new(),
            flowing: false,
            left: 0,
            trace: Trace::default(),
        }
    }

    /// Звук, ушедший в динамики.
    pub(crate) fn played(&mut self, bytes: &[u8], frames: usize, silent: bool) {
        self.mono.clear();
        if silent {
            self.mono.resize(frames, 0.0);
        } else {
            to_mono_f32(self.fmt.sample, self.fmt.channels, bytes, &mut self.mono);
        }
        self.res.clear();
        self.rs.process(&self.mono, &mut self.res);
        self.played.extend(self.res.iter().map(|&x| f32_to_i16(x)));
        if self.played.len() > MAX_AHEAD {
            self.played.drain(..self.played.len() - STEP);
        }
    }

    /// Очистить микрофон на месте целыми шагами. Возвращает, сколько отсчётов готово.
    pub(crate) fn clean(&mut self, mic: &mut [i16]) -> usize {
        let (steps, _) = mic.as_chunks_mut::<STEP>();
        for step in &mut *steps {
            let far = self.next();
            if far.iter().any(|s| s.unsigned_abs() > SILENT.unsigned_abs()) {
                self.left = TAIL;
            }
            if self.left == 0 {
                continue;
            }
            self.left -= 1;
            // Пока эхо не замечено, наружу идёт сам микрофон, а подавитель уже учится.
            let echo = self.trace.heard(&far, step);
            let mut out = [0; STEP];
            if self.apm.process_render_i16(&far, &mut out).is_ok()
                && self.apm.process_capture_i16(step, &mut out).is_ok()
                && echo
            {
                *step = out;
            }
        }
        steps.len() * STEP
    }

    /// Следующие 10 мс динамиков. Молчащие динамики не присылают ничего: это тишина.
    fn next(&mut self) -> [i16; STEP] {
        let mut far = [0; STEP];
        // Порции приходят неровно: небольшой запас в начале, и дальше разрывов нет.
        let need = if self.flowing { STEP } else { STEP * 2 };
        self.flowing = self.played.len() >= need;
        if self.flowing {
            for (to, from) in far.iter_mut().zip(self.played.drain(..STEP)) {
                *to = from;
            }
        }
        far
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resample::SampleFormat;

    /// Шум с громкостью, меняющейся как в речи.
    fn noise(seed: u32, steps: usize) -> Vec<i16> {
        let mut r = seed;
        (0..steps * STEP)
            .map(|i| {
                r = r.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                let loud = if (i / (1600 + seed as usize * 8)).is_multiple_of(3) {
                    40
                } else {
                    8
                };
                i16::try_from((r >> 16) & 0xff).unwrap_or(0) * loud - 128 * loud
            })
            .collect()
    }

    fn power(x: &[i16]) -> f64 {
        x.iter().map(|&s| f64::from(s).powi(2)).sum::<f64>()
    }

    /// Прогон: в микрофоне эхо динамиков через 40 мс и голос `near`.
    fn run(far: &[i16], near: &[i16], loudspeaker: bool) -> Vec<i16> {
        let mut e = Echo::new(DeviceFormat {
            sample: SampleFormat::I16,
            channels: 1,
            rate: MIC_RATE,
        });
        let mut mic: Vec<i16> = near.to_vec();
        if loudspeaker {
            for (m, f) in mic[640..].iter_mut().zip(far) {
                *m += f / 2;
            }
        }
        for (m, f) in mic.chunks_mut(STEP).zip(far.chunks(STEP)) {
            let bytes: Vec<u8> = f.iter().flat_map(|s| s.to_le_bytes()).collect();
            e.played(&bytes, STEP, false);
            assert_eq!(e.clean(m), STEP);
        }
        mic
    }

    #[test]
    fn the_sound_of_the_speakers_is_taken_out_and_the_voice_stays() {
        let (far, quiet) = (noise(7, 800), vec![0; 800 * STEP]);
        let late = 500 * STEP;
        let echo = run(&far, &quiet, true);
        assert!(power(&echo[late..]) < power(&far[late..]) / 4.0 / 100.0);
        // Хозяин говорит поверх видео.
        let voice = noise(99, 800);
        let both = run(&far, &voice, true);
        assert!(power(&both[late..]) > power(&voice[late..]) / 4.0);
        // Звук ушёл в наушники или динамики молчат: микрофон не тронут.
        assert_eq!(run(&far, &voice, false), voice);
        assert_eq!(run(&quiet, &voice, false), voice);
    }
}
