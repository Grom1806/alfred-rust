//! Чистая арифметика звука: форматы выборок и передискретизация. Работает на любой ОС.
//!
//! Качество передискретизации: оконный sinc (окно Блэкмана, 48 отводов, 64 фазы по таблице,
//! ближайшая фаза без интерполяции). Частота среза — 92 % от меньшей из двух
//! частот Найквиста, поэтому алиасинг подавлен
//! примерно на 50 дБ; для речи 16 кГц этого хватает с запасом. Потоковая: состояние
//! переносится между пакетами, выделений памяти на пакет нет (буферы переиспользуются).

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use std::f64::consts::PI;

/// Тип выборки одного канала в устройстве.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SampleFormat {
    /// 32-битное с плавающей точкой (обычный формат общего режима WASAPI).
    F32,
    /// 16 бит со знаком.
    I16,
    /// 24 бита со знаком, упакованные по 3 байта.
    I24,
    /// 32 бита со знаком.
    I32,
}

/// `WAVE_FORMAT_PCM`.
const TAG_PCM: u16 = 1;
/// `WAVE_FORMAT_IEEE_FLOAT`.
const TAG_FLOAT: u16 = 3;
/// `WAVE_FORMAT_EXTENSIBLE`.
const TAG_EXTENSIBLE: u16 = 0xFFFE;

impl SampleFormat {
    /// Размер одной выборки в байтах.
    #[must_use]
    pub const fn bytes(self) -> usize {
        match self {
            Self::I16 => 2,
            Self::I24 => 3,
            Self::F32 | Self::I32 => 4,
        }
    }

    /// Разбор полей `WAVEFORMATEX`. `sub_tag` — первое слово `SubFormat` у
    /// `WAVEFORMATEXTENSIBLE` (1 = PCM, 3 = float: GUID отличаются только им).
    #[must_use]
    pub fn from_wave(tag: u16, bits: u16, sub_tag: Option<u32>) -> Option<Self> {
        let real = if tag == TAG_EXTENSIBLE {
            u16::try_from(sub_tag?).ok()?
        } else {
            tag
        };
        match (real, bits) {
            (TAG_FLOAT, 32) => Some(Self::F32),
            (TAG_PCM, 16) => Some(Self::I16),
            (TAG_PCM, 24) => Some(Self::I24),
            (TAG_PCM, 32) => Some(Self::I32),
            _ => None,
        }
    }
}

/// Формат смешивания устройства: тип выборки, число каналов, частота.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeviceFormat {
    /// Тип выборки.
    pub sample: SampleFormat,
    /// Число каналов (≥ 1).
    pub channels: usize,
    /// Частота дискретизации, Гц.
    pub rate: u32,
}

impl DeviceFormat {
    /// Байт на кадр (все каналы).
    #[must_use]
    pub const fn frame_bytes(self) -> usize {
        self.sample.bytes() * self.channels
    }
}

/// `i16` из `f32` с насыщением и округлением.
#[must_use]
pub fn f32_to_i16(x: f32) -> i16 {
    (x * 32768.0).round().clamp(-32768.0, 32767.0) as i16
}

/// Одна выборка из байтов в диапазоне −1…1.
fn read_sample(fmt: SampleFormat, b: &[u8]) -> f32 {
    match fmt {
        SampleFormat::F32 => f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
        SampleFormat::I16 => f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.0,
        SampleFormat::I24 => {
            // Старший байт расширяем знаком через сдвиг в i32.
            let v = i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8;
            v as f32 / 8_388_608.0
        }
        SampleFormat::I32 => i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32 / 2_147_483_648.0,
    }
}

/// Перемежённые кадры (`channels` каналов) → моно `f32` (среднее каналов), дописывается в `out`.
/// Хвост короче кадра отбрасывается.
pub fn to_mono_f32(fmt: SampleFormat, channels: usize, bytes: &[u8], out: &mut Vec<f32>) {
    let ch = channels.max(1);
    let sb = fmt.bytes();
    let inv = 1.0 / ch as f32;
    out.reserve(bytes.len() / (sb * ch));
    for frame in bytes.chunks_exact(sb * ch) {
        let mut acc = 0.0f32;
        for s in frame.chunks_exact(sb) {
            acc += read_sample(fmt, s);
        }
        out.push(acc * inv);
    }
}

/// Моно `f32` → кадры устройства (одно значение во все каналы). Пишет `min` по длине,
/// возвращает число записанных кадров.
pub fn from_mono_f32(fmt: SampleFormat, channels: usize, mono: &[f32], dst: &mut [u8]) -> usize {
    let ch = channels.max(1);
    let sb = fmt.bytes();
    let mut n = 0;
    for (x, frame) in mono.iter().zip(dst.chunks_exact_mut(sb * ch)) {
        let x = x.clamp(-1.0, 1.0);
        for s in frame.chunks_exact_mut(sb) {
            match fmt {
                SampleFormat::F32 => s.copy_from_slice(&x.to_le_bytes()),
                SampleFormat::I16 => s.copy_from_slice(&f32_to_i16(x).to_le_bytes()),
                SampleFormat::I24 => {
                    let v = (x * 8_388_607.0).round() as i32;
                    s.copy_from_slice(&v.to_le_bytes()[..3]);
                }
                SampleFormat::I32 => {
                    let v = (f64::from(x) * 2_147_483_647.0).round() as i32;
                    s.copy_from_slice(&v.to_le_bytes());
                }
            }
        }
        n += 1;
    }
    n
}

/// Отводов по каждую сторону от точки.
const HALF: usize = 24;
/// Число фаз таблицы.
const PHASES: usize = 64;
/// Всего отводов.
const TAPS: usize = 2 * HALF;

/// Потоковый передискретизатор моно `f32`.
#[derive(Debug)]
pub struct Resampler {
    /// Входных выборок на одну выходную.
    step: f64,
    passthrough: bool,
    /// Таблица `PHASES × TAPS`, каждая строка нормирована на единичное усиление.
    table: Box<[f32]>,
    /// Хвост прошлых входных выборок + новые.
    work: Vec<f32>,
    /// Позиция следующей выходной выборки в `work`.
    pos: f64,
}

impl Resampler {
    /// Передискретизатор `from` Гц → `to` Гц.
    #[must_use]
    pub fn new(from: u32, to: u32) -> Self {
        let from = from.max(1);
        let to = to.max(1);
        // Частота среза в циклах на входную выборку.
        let fc = 0.5 * (f64::from(to) / f64::from(from)).min(1.0) * 0.92;
        let mut table = vec![0.0f32; PHASES * TAPS];
        for (ph, row) in table.as_chunks_mut::<TAPS>().0.iter_mut().enumerate() {
            let frac = ph as f64 / PHASES as f64;
            let mut taps = [0.0f64; TAPS];
            let mut sum = 0.0;
            for (k, t) in taps.iter_mut().enumerate() {
                // Выборка n+j, j = k − HALF + 1, лежит на расстоянии j − frac от точки.
                let d = k as f64 - (HALF as f64 - 1.0) - frac;
                let sinc = if d.abs() < 1e-12 {
                    2.0 * fc
                } else {
                    (2.0 * PI * fc * d).sin() / (PI * d)
                };
                let w = {
                    let x = f64::midpoint(d / HALF as f64, 1.0); // 0…1 по окну
                    if (0.0..=1.0).contains(&x) {
                        0.42 - 0.5 * (2.0 * PI * x).cos() + 0.08 * (4.0 * PI * x).cos()
                    } else {
                        0.0
                    }
                };
                *t = sinc * w;
                sum += *t;
            }
            for (dst, t) in row.iter_mut().zip(taps) {
                *dst = (t / sum) as f32;
            }
        }
        let mut r = Self {
            step: f64::from(from) / f64::from(to),
            passthrough: from == to,
            table: table.into_boxed_slice(),
            work: Vec::with_capacity(4096),
            pos: 0.0,
        };
        r.reset();
        r
    }

    /// Забыть накопленное (тишина перед началом).
    pub fn reset(&mut self) {
        self.work.clear();
        self.work.resize(HALF, 0.0);
        self.pos = HALF as f64;
    }

    /// Прогнать порцию; результат дописывается в `out`. Выделений нет, когда ёмкость прогрета.
    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        if self.passthrough {
            out.extend_from_slice(input);
            return;
        }
        self.work.extend_from_slice(input);
        loop {
            let mut n = self.pos as usize;
            let mut ph = ((self.pos - n as f64) * PHASES as f64 + 0.5) as usize;
            if ph >= PHASES {
                n += 1;
                ph = 0;
            }
            if n + HALF >= self.work.len() {
                break;
            }
            let base = n + 1 - HALF;
            let row = &self.table[ph * TAPS..(ph + 1) * TAPS];
            let acc: f32 = self.work[base..base + TAPS]
                .iter()
                .zip(row)
                .map(|(x, h)| x * h)
                .sum();
            out.push(acc);
            self.pos += self.step;
        }
        // Сдвигаем окно: всё левее следующей базы больше не нужно.
        let n = self.pos as usize;
        let drop_to = (n + 1).saturating_sub(HALF).min(self.work.len());
        if drop_to > 0 {
            self.work.drain(..drop_to);
            self.pos -= drop_to as f64;
        }
    }

    /// Вытолкнуть хвост (задержка фильтра ≈ `HALF` входных выборок) дописыванием тишины.
    pub fn flush(&mut self, out: &mut Vec<f32>) {
        if self.passthrough {
            return;
        }
        self.process(&[0.0; HALF], out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(freq: f64, rate: u32, secs: f64, amp: f32) -> Vec<f32> {
        let n = (f64::from(rate) * secs) as usize;
        (0..n)
            .map(|i| amp * (2.0 * PI * freq * i as f64 / f64::from(rate)).sin() as f32)
            .collect()
    }

    fn crossings(x: &[f32]) -> usize {
        x.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count()
    }

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0.0, |m, v| m.max(v.abs()))
    }

    fn run(from: u32, to: u32, freq: f64, chunk: usize) -> Vec<f32> {
        let input = sine(freq, from, 1.0, 0.5);
        let mut r = Resampler::new(from, to);
        let mut out = Vec::new();
        for c in input.chunks(chunk) {
            r.process(c, &mut out);
        }
        out
    }

    fn check(from: u32, to: u32, freq: f64) {
        let out = run(from, to, freq, 480);
        let want = to as usize;
        assert!(
            out.len().abs_diff(want) <= 2 * HALF * (to as usize / from as usize + 1),
            "длина {} вместо ~{want}",
            out.len()
        );
        // Берём середину, чтобы не мерить разгон фильтра.
        let mid = &out[to as usize / 10..out.len() - to as usize / 10];
        let p = peak(mid);
        assert!((p - 0.5).abs() < 0.03, "амплитуда {p}");
        let zc = crossings(mid) as f64;
        let secs = mid.len() as f64 / f64::from(to);
        assert!(
            (zc / secs - freq).abs() < 0.02 * freq + 2.0,
            "частота {}",
            zc / secs
        );
    }

    #[test]
    fn down_48k_to_16k() {
        check(48_000, 16_000, 440.0);
        check(48_000, 16_000, 3000.0);
    }

    #[test]
    fn down_44k1_to_16k() {
        check(44_100, 16_000, 1000.0);
    }

    #[test]
    fn up_16k_to_48k() {
        check(16_000, 48_000, 440.0);
    }

    #[test]
    fn up_24k_to_48k_and_22k05() {
        check(24_000, 48_000, 1000.0);
        check(22_050, 48_000, 1000.0);
    }

    #[test]
    fn chunking_does_not_change_result() {
        let a = run(48_000, 16_000, 700.0, 480);
        let b = run(48_000, 16_000, 700.0, 7);
        assert_eq!(a.len(), b.len());
        for (x, y) in a.iter().zip(&b) {
            assert!((x - y).abs() < 1e-5);
        }
    }

    #[test]
    fn aliasing_is_suppressed() {
        // 12 кГц при 48 → 16 кГц выше новой Найквиста (8 кГц): должно почти исчезнуть.
        let out = run(48_000, 16_000, 12_000.0, 480);
        let mid = &out[2000..out.len() - 2000];
        assert!(peak(mid) < 0.02, "просочилось {}", peak(mid));
    }

    #[test]
    fn equal_rates_pass_through() {
        let x = sine(300.0, 16_000, 0.1, 0.3);
        let mut r = Resampler::new(16_000, 16_000);
        let mut out = Vec::new();
        r.process(&x, &mut out);
        assert_eq!(out, x);
    }

    #[test]
    fn flush_pushes_tail() {
        let mut r = Resampler::new(16_000, 48_000);
        let mut out = Vec::new();
        r.process(&[0.5; 100], &mut out);
        let before = out.len();
        r.flush(&mut out);
        assert!(out.len() > before);
    }

    #[test]
    fn mono_mix_of_formats() {
        // Стерео f32: (0.5, -0.5) → 0; (1.0, 0.0) → 0.5.
        let mut b = Vec::new();
        for v in [0.5f32, -0.5, 1.0, 0.0] {
            b.extend_from_slice(&v.to_le_bytes());
        }
        let mut out = Vec::new();
        to_mono_f32(SampleFormat::F32, 2, &b, &mut out);
        assert_eq!(out, vec![0.0, 0.5]);

        let mut b = Vec::new();
        for v in [16384i16, 16384, -32768, -32768] {
            b.extend_from_slice(&v.to_le_bytes());
        }
        out.clear();
        to_mono_f32(SampleFormat::I16, 2, &b, &mut out);
        assert_eq!(out, vec![0.5, -1.0]);

        out.clear();
        to_mono_f32(
            SampleFormat::I32,
            1,
            &(i32::MIN / 2).to_le_bytes(),
            &mut out,
        );
        assert_eq!(out, vec![-0.5]);

        out.clear();
        let v24 = (-4_194_304i32).to_le_bytes();
        to_mono_f32(SampleFormat::I24, 1, &v24[..3], &mut out);
        assert_eq!(out, vec![-0.5]);
    }

    #[test]
    fn mono_to_device_roundtrip() {
        for fmt in [
            SampleFormat::F32,
            SampleFormat::I16,
            SampleFormat::I24,
            SampleFormat::I32,
        ] {
            let src = [0.25f32, -0.5, 0.0];
            let mut dst = vec![0u8; 3 * 2 * fmt.bytes()];
            assert_eq!(from_mono_f32(fmt, 2, &src, &mut dst), 3);
            let mut back = Vec::new();
            to_mono_f32(fmt, 2, &dst, &mut back);
            for (a, b) in src.iter().zip(&back) {
                assert!((a - b).abs() < 1e-4, "{fmt:?}: {a} vs {b}");
            }
        }
    }

    #[test]
    fn i16_saturates() {
        assert_eq!(f32_to_i16(2.0), i16::MAX);
        assert_eq!(f32_to_i16(-2.0), i16::MIN);
    }

    #[test]
    fn wave_format_parse() {
        assert_eq!(
            SampleFormat::from_wave(3, 32, None),
            Some(SampleFormat::F32)
        );
        assert_eq!(
            SampleFormat::from_wave(1, 16, None),
            Some(SampleFormat::I16)
        );
        assert_eq!(
            SampleFormat::from_wave(0xFFFE, 32, Some(3)),
            Some(SampleFormat::F32)
        );
        assert_eq!(
            SampleFormat::from_wave(0xFFFE, 24, Some(1)),
            Some(SampleFormat::I24)
        );
        assert_eq!(SampleFormat::from_wave(0xFFFE, 32, None), None);
        assert_eq!(SampleFormat::from_wave(2, 4, None), None);
    }
}
