//! Признаки `GigaAM`: логарифм мел-спектра, 64 полосы, окно 20 мс, шаг 10 мс, без дополнения.
//!
//! Повторяет `gigaam.preprocess.FeatureExtractor` (torchaudio: шкала HTK без нормировки).

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_lossless
)]

use std::f64::consts::TAU;

/// Мел-полос.
pub(super) const MELS: usize = 64;
const N: usize = 320;
const HOP: usize = 160;
const BINS: usize = N / 2 + 1;

/// Таблицы считаются один раз.
pub(super) struct LogMel {
    window: Vec<f32>,
    /// По строке на частоту, половина периода: вторая половина окна симметрична.
    cos: Vec<f32>,
    sin: Vec<f32>,
    /// Полоса: первая частота и веса треугольника.
    bands: Vec<(usize, Vec<f32>)>,
}

impl LogMel {
    pub(super) fn new() -> Self {
        let table = |f: fn(f64) -> f64| {
            (0..BINS)
                .flat_map(|k| {
                    (0..=N / 2).map(move |n| f(TAU * ((k * n) % N) as f64 / N as f64) as f32)
                })
                .collect()
        };
        Self {
            window: (0..N)
                .map(|n| (0.5 - 0.5 * (TAU * n as f64 / N as f64).cos()) as f32)
                .collect(),
            cos: table(f64::cos),
            sin: table(f64::sin),
            bands: bands(),
        }
    }

    /// Признаки `[MELS][кадры]` строка за строкой и число кадров.
    pub(super) fn compute(&self, pcm: &[i16]) -> (Vec<f32>, usize) {
        const HALF: usize = N / 2;
        let frames = if pcm.len() < N {
            0
        } else {
            (pcm.len() - N) / HOP + 1
        };
        let mut out = vec![0.0; MELS * frames];
        let (mut even, mut odd) = ([0.0_f32; HALF + 1], [0.0_f32; HALF + 1]);
        let mut power = [0.0_f32; BINS];
        for t in 0..frames {
            let x = |n: usize| self.window[n] * f32::from(pcm[t * HOP + n]) / 32768.0;
            // Косинус чётный, синус нечётный: достаточно суммы и разности половин.
            (even[0], odd[0]) = (x(0), 0.0);
            (even[HALF], odd[HALF]) = (x(HALF), 0.0);
            for n in 1..HALF {
                (even[n], odd[n]) = (x(n) + x(N - n), x(n) - x(N - n));
            }
            for (k, p) in power.iter_mut().enumerate() {
                let row = k * (HALF + 1)..(k + 1) * (HALF + 1);
                let re = dot(&self.cos[row.clone()], &even);
                let im = dot(&self.sin[row], &odd);
                *p = re.mul_add(re, im * im);
            }
            for (m, (from, weights)) in self.bands.iter().enumerate() {
                out[m * frames + t] = dot(weights, &power[*from..]).clamp(1e-9, 1e9).ln();
            }
        }
        (out, frames)
    }
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

/// Треугольники от 0 до 8 кГц, равные шаги по шкале HTK.
fn bands() -> Vec<(usize, Vec<f32>)> {
    let top = 2595.0 * (1.0_f64 + 8000.0 / 700.0).log10();
    let edge =
        |i: usize| 700.0 * (10.0_f64.powf(top * i as f64 / (MELS + 1) as f64 / 2595.0) - 1.0);
    (0..MELS)
        .map(|m| {
            let (l, c, r) = (edge(m), edge(m + 1), edge(m + 2));
            let weight = |k: usize| {
                let f = 8000.0 * k as f64 / (BINS - 1) as f64;
                ((f - l) / (c - l)).min((r - f) / (r - c)).max(0.0) as f32
            };
            let from = (0..BINS).find(|&k| weight(k) > 0.0).unwrap_or(0);
            let weights = (from..BINS).map(weight).take_while(|w| *w > 0.0).collect();
            (from, weights)
        })
        .collect()
}
