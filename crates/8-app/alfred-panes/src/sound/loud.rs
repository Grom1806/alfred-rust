//! Громкость: узор всей записи и уровень этого мига.

use super::Frame;
use crate::face::LOUD;

/// Громкость мига от 0 до 1, как её слышит ухо: по децибелам, а не по размаху волны.
pub fn level(frames: &[Frame]) -> f32 {
    const QUIET: f32 = -46.0;
    const FULL: f32 = -8.0;
    let sum: f32 = frames
        .iter()
        .map(|[a, b]| f32::midpoint(a * a, b * b))
        .sum();
    let power = sum / frames.len().max(1) as f32;
    let decibels = 10.0 * power.max(1e-9).log10();
    ((decibels - QUIET) / (FULL - QUIET))
        .clamp(0.0, 1.0)
        .powf(1.3)
}

/// Громкость записи, разложенная на [`LOUD`] отрезков, пока её читают.
#[derive(Clone, Debug)]
pub struct Loudness {
    /// Сколько мигов в одном отрезке.
    step: f64,
    /// Сколько мигов уже прочитано.
    seen: usize,
    sums: Vec<f32>,
    counts: Vec<u32>,
}

impl Loudness {
    /// Для записи в столько мигов.
    pub fn new(frames: f64) -> Self {
        Self {
            step: (frames / LOUD as f64).max(1.0),
            seen: 0,
            sums: vec![0.0; LOUD],
            counts: vec![0; LOUD],
        }
    }

    /// Прочитано ещё.
    pub fn add(&mut self, frames: &[Frame]) {
        for [a, b] in frames {
            let at = ((self.seen as f64 / self.step) as usize).min(LOUD - 1);
            if let (Some(sum), Some(count)) = (self.sums.get_mut(at), self.counts.get_mut(at)) {
                *sum += f32::midpoint(a * a, b * b);
                *count += 1;
            }
            self.seen += 1;
        }
    }

    /// Узор: самое громкое 255. Непрочитанное ровное и тихое.
    pub fn pattern(&self) -> Vec<u8> {
        const AHEAD: u8 = 26;
        let loud: Vec<Option<f32>> = self
            .sums
            .iter()
            .zip(&self.counts)
            .map(|(sum, count)| (*count > 0).then(|| (sum / *count as f32).sqrt()))
            .collect();
        let mut known: Vec<f32> = loud.iter().flatten().copied().collect();
        known.sort_by(f32::total_cmp);
        // Один хлопок или щелчок не должен сделать всю запись тихой, поэтому меряем не по нему.
        let most = known
            .get(known.len().saturating_sub(1) * 98 / 100)
            .copied()
            .unwrap_or(1.0)
            .max(1e-5);
        loud.into_iter()
            .map(|v| v.map_or(AHEAD, |v| ((v / most).min(1.0).powf(0.7) * 255.0) as u8))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pattern_shows_where_it_was_loud_and_where_nobody_listened_yet() {
        let mut loudness = Loudness::new(48_000.0);
        let part = |v: f32, n: usize| vec![[v, -v]; n];
        loudness.add(&part(0.4, 12_000));
        loudness.add(&part(0.02, 12_000));
        let pattern = loudness.pattern();
        assert_eq!(pattern.len(), LOUD);
        assert!(pattern[300] > 250 && pattern[900] < 60 && pattern[900] > 5);
        assert_eq!(pattern[2_000], 26);
        assert!(level(&part(0.3, 480)) > 0.7 && level(&part(0.001, 480)) < 0.01);
    }
}
