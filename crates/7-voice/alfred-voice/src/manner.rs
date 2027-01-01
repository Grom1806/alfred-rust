//! Как звучит голос: быстрее или медленнее, громче или тише. Ручка общая: хозяин меняет её
//! словами, синтезатор по ней говорит.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

/// Ступени скорости в процентах; сервис голоса берёт от 70 до 120 (сверено 24.12.2026).
const PACES: [u8; 5] = [70, 85, 100, 110, 120];
/// Ступени громкости в процентах размаха. Громче обычного только всей Windows: звук бы хрипел.
const LOUDS: [u8; 4] = [20, 35, 60, 100];
/// Обычная речь.
const USUAL: u8 = 100;

/// О чём попросил хозяин.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MannerStep {
    /// Говорить медленнее.
    Slower,
    /// Говорить быстрее.
    Faster,
    /// Говорить тише.
    Softer,
    /// Говорить громче.
    Louder,
    /// Говорить как обычно.
    Usual,
}

/// Скорость и громкость голоса. Копии меняются вместе, выбор хозяина переживает перезапуск.
#[derive(Debug, Clone)]
pub struct Manner(Arc<Kept>);

#[derive(Debug)]
struct Kept {
    pace: AtomicU8,
    loud: AtomicU8,
    file: Option<PathBuf>,
}

impl Default for Manner {
    fn default() -> Self {
        Self::with(USUAL, USUAL, None)
    }
}

impl Manner {
    fn with(pace: u8, loud: u8, file: Option<PathBuf>) -> Self {
        Self(Arc::new(Kept {
            pace: AtomicU8::new(pace),
            loud: AtomicU8::new(loud),
            file,
        }))
    }

    /// Выбор, записанный в файле. Файла нет или в нём чужое: обычная речь.
    #[must_use]
    pub fn kept_in(file: PathBuf) -> Self {
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        let mut parts = text.split_whitespace();
        let mut next = |steps: &[u8]| {
            let kept = parts.next().and_then(|p| p.parse().ok());
            kept.filter(|k| steps.contains(k)).unwrap_or(USUAL)
        };
        let (pace, loud) = (next(&PACES), next(&LOUDS));
        Self::with(pace, loud, Some(file))
    }

    /// Скорость в процентах от обычной.
    #[must_use]
    pub fn pace(&self) -> u8 {
        self.0.pace.load(Ordering::Relaxed)
    }

    /// Громкость в процентах от обычной.
    #[must_use]
    pub fn loud(&self) -> u8 {
        self.0.loud.load(Ordering::Relaxed)
    }

    /// Сделать шаг. `false`: дальше некуда, всё осталось как было.
    pub fn step(&self, step: MannerStep) -> bool {
        let moved = |now: u8, steps: &[u8], up: bool| {
            let at = steps.iter().position(|&s| s == now)?;
            let next = if up {
                at.checked_add(1)
            } else {
                at.checked_sub(1)
            }?;
            steps.get(next).copied()
        };
        let (pace, loud) = (self.pace(), self.loud());
        let next = match step {
            MannerStep::Slower => moved(pace, &PACES, false).map(|p| (p, loud)),
            MannerStep::Faster => moved(pace, &PACES, true).map(|p| (p, loud)),
            MannerStep::Softer => moved(loud, &LOUDS, false).map(|l| (pace, l)),
            MannerStep::Louder => moved(loud, &LOUDS, true).map(|l| (pace, l)),
            MannerStep::Usual => Some((USUAL, USUAL)),
        };
        let Some((pace, loud)) = next else {
            return false;
        };
        self.0.pace.store(pace, Ordering::Relaxed);
        self.0.loud.store(loud, Ordering::Relaxed);
        if let Some(file) = &self.0.file {
            // Не записалось: до перезапуска голос всё равно такой, как просили.
            let _ = std::fs::write(file, format!("{pace} {loud}"));
        }
        true
    }

    /// Звук с этой громкостью: PCM 16 бит, little-endian. `None`: менять нечего. Сеть режет звук
    /// где попало: половина отсчёта ждёт в `odd` следующей порции, иначе дальше звучал бы шум.
    #[cfg(feature = "stream")]
    pub(crate) fn soften(&self, pcm: &[u8], odd: &mut Option<u8>) -> Option<Vec<u8>> {
        let loud = i32::from(self.loud());
        if loud == i32::from(USUAL) && odd.is_none() && pcm.len().is_multiple_of(2) {
            return None;
        }
        let softer = |s: &[u8; 2]| {
            let sample = i32::from(i16::from_le_bytes(*s)) * loud / i32::from(USUAL);
            i16::try_from(sample).unwrap_or(0).to_le_bytes()
        };
        let whole: Vec<u8> = odd.take().into_iter().chain(pcm.iter().copied()).collect();
        let (samples, rest) = whole.as_chunks::<2>();
        *odd = rest.first().copied();
        Some(samples.iter().flat_map(softer).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::{Manner, MannerStep};

    #[test]
    fn a_choice_moves_by_steps_and_outlives_a_restart() {
        let file = std::env::temp_dir().join(format!("alfred-manner-{}", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let manner = Manner::kept_in(file.clone());
        let same = manner.clone();
        assert!(!manner.step(MannerStep::Louder));
        assert!(manner.step(MannerStep::Slower) && manner.step(MannerStep::Softer));
        assert_eq!((same.pace(), same.loud()), (85, 60));
        let later = Manner::kept_in(file.clone());
        assert_eq!((later.pace(), later.loud()), (85, 60));
        assert!(later.step(MannerStep::Slower) && !later.step(MannerStep::Slower));
        assert!(later.step(MannerStep::Usual));
        assert_eq!((later.pace(), later.loud()), (100, 100));
        std::fs::write(&file, "0 900").unwrap();
        let spoiled = Manner::kept_in(file.clone());
        assert_eq!((spoiled.pace(), spoiled.loud()), (100, 100));
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    #[cfg(feature = "stream")]
    fn a_sample_cut_in_half_does_not_turn_the_rest_into_noise() {
        let file = std::env::temp_dir().join(format!("alfred-odd-{}", std::process::id()));
        let manner = Manner::kept_in(file.clone());
        let pcm: Vec<u8> = (1..=6_i16).flat_map(|n| (n * 100).to_le_bytes()).collect();
        let heard = |manner: &Manner| {
            let mut odd = None;
            let mut all = Vec::new();
            for part in [&pcm[..3], &pcm[3..8], &pcm[8..]] {
                all.extend(
                    manner
                        .soften(part, &mut odd)
                        .unwrap_or_else(|| part.to_vec()),
                );
            }
            all.as_chunks::<2>()
                .0
                .iter()
                .map(|s| i16::from_le_bytes(*s))
                .collect::<Vec<_>>()
        };
        assert_eq!(heard(&manner), [100, 200, 300, 400, 500, 600]);
        assert!(manner.step(MannerStep::Softer));
        assert_eq!(heard(&manner), [60, 120, 180, 240, 300, 360]);
        std::fs::remove_file(file).unwrap();
    }
}
