//! Признаки Whisper для Smart Turn: лог-мел 80×800 из последних 8 с звука.
//!
//! Повторяет `WhisperFeatureExtractor(chunk_length=8)` из transformers: окно Ханна 400, шаг 160,
//! отражение на краях, мел-фильтры Slaney, `log10`, потолок на 8 ниже максимума, `(x+4)/4`.
//! Звук короче 8 с дополняется нулями **в начале**, затем всё окно нормируется по среднему и
//! дисперсии (порядок как в pipecat `local_smart_turn_v3.py`). Чистые вычисления, без `unsafe` и без зависимостей.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::cast_lossless,
    clippy::needless_range_loop
)]

use std::f32::consts::TAU;

/// Отсчётов в окне: 8 с при 16 кГц.
pub(crate) const SAMPLES: usize = 16_000 * 8;
/// Мел-полос.
pub(crate) const MELS: usize = 80;
/// Кадров на выходе (801 минус последний, как в transformers).
pub(crate) const FRAMES: usize = 800;
const N_FFT: usize = 400;
const HOP: usize = 160;
const BINS: usize = N_FFT / 2 + 1;

/// Считает признаки; таблицы строятся один раз, буферы переиспользуются.
#[derive(Debug)]
pub(crate) struct LogMel {
    window: Vec<f32>,
    cos: Vec<f32>,
    sin: Vec<f32>,
    /// MELS строк по BINS, с нормировкой Slaney.
    filters: Vec<f32>,
    signal: Vec<f32>,
    out: Vec<f32>,
}

impl LogMel {
    /// Таблицы окна, ДПФ и мел-фильтров.
    pub(crate) fn new() -> Self {
        let window = (0..N_FFT)
            .map(|n| 0.5 - 0.5 * (TAU * n as f32 / N_FFT as f32).cos())
            .collect();
        let mut cos = Vec::with_capacity(BINS * N_FFT);
        let mut sin = Vec::with_capacity(BINS * N_FFT);
        for k in 0..BINS {
            for n in 0..N_FFT {
                // Угол в f64 и приведение по модулю: точность таблицы не страдает на больших k·n.
                let a = (TAU as f64) * ((k * n) % N_FFT) as f64 / N_FFT as f64;
                cos.push(a.cos() as f32);
                sin.push(a.sin() as f32);
            }
        }
        Self {
            window,
            cos,
            sin,
            filters: mel_filters(),
            signal: vec![0.0; SAMPLES],
            out: vec![0.0; MELS * FRAMES],
        }
    }

    /// Признаки для `pcm` (16 кГц, моно): форма `[MELS][FRAMES]`, строка за строкой.
    /// Берутся последние 8 с; пустой звук даёт признаки тишины.
    pub(crate) fn compute(&mut self, pcm: &[i16]) -> &[f32] {
        let pcm = &pcm[pcm.len().saturating_sub(SAMPLES)..];
        let pad = SAMPLES - pcm.len();
        // Среднее и дисперсия считаются по всему окну вместе с нулями дополнения: так делает
        // эталонный код pipecat (сначала дополнение, потом нормировка).
        let n = SAMPLES as f64;
        let sum: f64 = pcm.iter().map(|&s| f64::from(s) / 32768.0).sum();
        let sq: f64 = pcm.iter().map(|&s| (f64::from(s) / 32768.0).powi(2)).sum();
        let mean = sum / n;
        let inv = 1.0 / (sq / n - mean * mean + 1e-7).sqrt();
        self.signal[..pad].fill((-mean * inv) as f32);
        for (dst, &s) in self.signal[pad..].iter_mut().zip(pcm) {
            *dst = ((f64::from(s) / 32768.0 - mean) * inv) as f32;
        }
        self.spectrogram(pad);
        &self.out
    }

    /// Лог-мел во `out`; кадры целиком в дополнении считаются один раз.
    fn spectrogram(&mut self, pad: usize) {
        let mut frame = [0.0f32; N_FFT];
        let mut power = [0.0f32; BINS];
        let mut max = f32::MIN;
        for t in 0..FRAMES {
            let start = t as isize * HOP as isize - (N_FFT / 2) as isize;
            let silent = start + (N_FFT as isize) <= pad as isize;
            if silent && t > 0 {
                // Дополнение после нормировки постоянно: все такие кадры равны первому.
                for m in 0..MELS {
                    self.out[m * FRAMES + t] = self.out[m * FRAMES];
                }
                continue;
            }
            for (n, f) in frame.iter_mut().enumerate() {
                *f = self.window[n] * reflect(&self.signal, start + n as isize);
            }
            for (k, p) in power.iter_mut().enumerate() {
                let c = &self.cos[k * N_FFT..(k + 1) * N_FFT];
                let s = &self.sin[k * N_FFT..(k + 1) * N_FFT];
                let (mut re, mut im) = (0.0f32, 0.0f32);
                for n in 0..N_FFT {
                    re += frame[n] * c[n];
                    im += frame[n] * s[n];
                }
                *p = re * re + im * im;
            }
            for m in 0..MELS {
                let row = &self.filters[m * BINS..(m + 1) * BINS];
                let mel: f32 = row.iter().zip(&power).map(|(a, b)| a * b).sum();
                let v = mel.max(1e-10).log10();
                self.out[m * FRAMES + t] = v;
                max = max.max(v);
            }
        }
        let floor = max - 8.0;
        for v in &mut self.out {
            *v = (v.max(floor) + 4.0) / 4.0;
        }
    }
}

impl Default for LogMel {
    fn default() -> Self {
        Self::new()
    }
}

/// Отсчёт с отражением от краёв (как `np.pad(mode="reflect")`).
fn reflect(x: &[f32], i: isize) -> f32 {
    let n = x.len() as isize;
    let j = if i < 0 {
        -i
    } else if i >= n {
        2 * (n - 1) - i
    } else {
        i
    };
    x[j.clamp(0, n - 1) as usize]
}

fn hz_to_mel(f: f64) -> f64 {
    let logstep = 27.0 / 6.4f64.ln();
    if f >= 1000.0 {
        15.0 + (f / 1000.0).ln() * logstep
    } else {
        3.0 * f / 200.0
    }
}

fn mel_to_hz(m: f64) -> f64 {
    let logstep = 6.4f64.ln() / 27.0;
    if m >= 15.0 {
        1000.0 * ((m - 15.0) * logstep).exp()
    } else {
        200.0 * m / 3.0
    }
}

/// Фильтры Slaney: 80 треугольников от 0 до 8 кГц с нормировкой по площади.
fn mel_filters() -> Vec<f32> {
    let (lo, hi) = (hz_to_mel(0.0), hz_to_mel(8000.0));
    let edges: Vec<f64> = (0..MELS + 2)
        .map(|i| mel_to_hz(lo + (hi - lo) * i as f64 / (MELS + 1) as f64))
        .collect();
    let mut out = vec![0.0f32; MELS * BINS];
    for m in 0..MELS {
        let (l, c, r) = (edges[m], edges[m + 1], edges[m + 2]);
        let norm = 2.0 / (r - l);
        for k in 0..BINS {
            let f = 8000.0 * k as f64 / (BINS - 1) as f64;
            let down = (f - l) / (c - l);
            let up = (r - f) / (r - c);
            out[m * BINS + k] = (down.min(up).max(0.0) * norm) as f32;
        }
    }
    out
}

#[cfg(test)]
mod tests;
