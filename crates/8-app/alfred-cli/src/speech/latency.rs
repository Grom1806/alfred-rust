//! Сквозные замеры голоса: от конца речи до звука. Только моменты, без слов хозяина.
//!
//! Метки берутся из событий цикла в порядке прихода. Метки хода (`Mark`) приходят пачкой после
//! хода, поэтому они считаются от финала распознавания плюс их собственное время в ходе.

use std::time::Instant;

use alfred_domain::{Stage, TurnEvent, TurnId};
use alfred_journal::VoiceTimes;
use alfred_run::LoopEvent;

/// Стадии пути ответа, в порядке следования; за ними первое дело, которое бывает и раньше конца фразы.
const NAMES: [&str; 10] = [
    "тишина до конца",
    "финал текста",
    "первая просьба мозгу",
    "первая строка плана",
    "проверенный эффект",
    "текст в синтезатор",
    "первый буфер звука",
    "ход целиком",
    "первое дело",
    "первое дело раньше конца фразы на",
];
/// Те же стадии в журнале на диске.
const KEYS: [&str; NAMES.len()] = [
    "silence", "text", "brain", "line", "effect", "speech", "sound", "whole", "deed", "early",
];

/// Накопитель замеров за сессию.
#[derive(Debug, Default)]
pub(crate) struct Latency {
    /// Мс по стадиям, по одному значению на фразу. Последней фразы здесь ещё нет.
    samples: [Vec<u64>; NAMES.len()],
    /// Последняя фраза: мс от события конца речи.
    now: [Option<u64>; NAMES.len()],
    end: Option<Instant>,
    /// Начало идущего круга мозга от начала дела.
    round_ms: u64,
    /// Ход, которым кончилась последняя фраза. Нет его: фраза была не нам.
    turn: Option<TurnId>,
    /// Мозг начал отвечать раньше конца фразы.
    ahead: bool,
}

impl Latency {
    /// Учесть событие цикла; возвращает строку замеров хода, когда ход закончился.
    pub(crate) fn observe(&mut self, event: &LoopEvent, now: Instant) -> Option<String> {
        match event {
            LoopEvent::SpeechEnded => {
                self.close();
                self.end = Some(now);
            }
            LoopEvent::EndSilence { ms } => self.first(0, u64::from(*ms)),
            LoopEvent::Recognized => {
                if let Some(ms) = self.since_end(now) {
                    self.first(1, ms);
                }
            }
            LoopEvent::BrainSent { reused } | LoopEvent::Telling { reused } => {
                if let (None, Some(ms)) = (self.now[2], self.since_end(now)) {
                    self.ahead = *reused;
                    self.first(2, ms);
                }
            }
            LoopEvent::Turn(TurnEvent::Round { at_ms, .. }) => self.round_ms = u64::from(*at_ms),
            LoopEvent::Turn(TurnEvent::Mark { turn, stage, at_us }) => {
                let at = self.now[1]? + self.round_ms + at_us / 1000;
                match stage {
                    Stage::PlanLine => self.first(3, at),
                    Stage::ActionDone => self.first(4, at),
                    Stage::Finished => {
                        // Фразу, которую не понял код, кончает следующий ход, мозга.
                        self.now[7] = Some(at);
                        self.turn = Some(*turn);
                        return self.turn_line();
                    }
                    _ => {}
                }
            }
            LoopEvent::FirstAudioChunk { after_us } => self.first(5, after_us / 1000),
            // От первого куска текста в синтезатор.
            LoopEvent::FirstPcm { after_us } => {
                self.first(6, self.now[5].unwrap_or(0) + after_us / 1000);
            }
            LoopEvent::FirstDeed { early, ms } => {
                self.first(if *early { 9 } else { 8 }, u64::from(*ms));
            }
            _ => {}
        }
        None
    }

    /// Фраза кончилась: её замеры уходят в итог сессии.
    fn close(&mut self) {
        for (all, ms) in self.samples.iter_mut().zip(self.now) {
            all.extend(ms);
        }
        *self = Self {
            samples: std::mem::take(&mut self.samples),
            ..Self::default()
        };
    }

    /// Замеры последней фразы для журнала. `None`: фразы ещё не было или она не нам.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn phrase(&self) -> Option<VoiceTimes> {
        let times = KEYS.into_iter().zip(self.now);
        Some(VoiceTimes {
            turn: self.turn?,
            ahead: self.ahead,
            times: times.filter_map(|(k, ms)| Some((k, ms?))).collect(),
        })
    }

    /// Значения последней фразы по стадиям (мс от события конца речи), в порядке стадий:
    /// тишина, финал, мозг, строка плана, эффект, текст в синтезатор, звук, ход, первое дело.
    #[cfg_attr(not(feature = "voice"), allow(dead_code))]
    pub(crate) const fn last_turn(&self) -> [Option<u64>; NAMES.len()] {
        self.now
    }

    fn since_end(&self, now: Instant) -> Option<u64> {
        let t = self.end?;
        Some(u64::try_from(now.saturating_duration_since(t).as_millis()).unwrap_or(u64::MAX))
    }

    /// Стадия наступила: повтор за ту же фразу уже не первый.
    fn first(&mut self, stage: usize, ms: u64) {
        self.now[stage].get_or_insert(ms);
    }

    /// Последние значения хода одной строкой.
    fn turn_line(&self) -> Option<String> {
        let parts: Vec<String> = NAMES
            .iter()
            .zip(self.now)
            .filter_map(|(n, ms)| ms.map(|ms| format!("{n} {ms}мс")))
            .collect();
        (!parts.is_empty()).then(|| format!("голос: {}", parts.join(" · ")))
    }

    /// Итог сессии: p50 и p95 по стадиям; `None`, если замеров нет.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn summary(&self) -> Option<String> {
        let rows: Vec<String> = NAMES
            .iter()
            .zip(self.samples.iter().zip(self.now))
            .map(|(n, (all, last))| (n, all.iter().copied().chain(last).collect::<Vec<_>>()))
            .filter(|(_, s)| !s.is_empty())
            .map(|(n, mut s)| {
                s.sort_unstable();
                format!(
                    "  {n}: p50 {}мс, p95 {}мс, ходов {}",
                    rank(&s, 50),
                    rank(&s, 95),
                    s.len()
                )
            })
            .collect();
        (!rows.is_empty()).then(|| format!("замеры голоса:\n{}", rows.join("\n")))
    }
}

/// Ближайший верхний ранг в отсортированном срезе.
fn rank(sorted: &[u64], pct: usize) -> u64 {
    let i = (sorted.len() * pct).div_ceil(100).saturating_sub(1);
    sorted.get(i).copied().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alfred_domain::TurnId;
    use std::time::Duration;

    fn mark(stage: Stage, at_us: u64) -> LoopEvent {
        LoopEvent::Turn(TurnEvent::Mark {
            turn: TurnId::new(1),
            stage,
            at_us,
        })
    }

    #[test]
    fn stages_are_measured_from_the_end_of_speech_and_summarised() {
        let t0 = Instant::now();
        let mut l = Latency::default();
        l.observe(&LoopEvent::SpeechEnded, t0);
        l.observe(&LoopEvent::EndSilence { ms: 460 }, t0);
        l.observe(&LoopEvent::Recognized, t0 + Duration::from_millis(80));
        l.observe(&mark(Stage::ActionDone, 30_000), t0);
        l.observe(&LoopEvent::FirstAudioChunk { after_us: 200_000 }, t0);
        l.observe(&LoopEvent::FirstPcm { after_us: 150_000 }, t0);
        let line = l.observe(&mark(Stage::Finished, 40_000), t0).unwrap();
        assert!(line.contains("финал текста 80мс"), "{line}");
        assert!(line.contains("проверенный эффект 110мс"), "{line}");
        assert!(line.contains("первый буфер звука 350мс"), "{line}");
        let s = l.summary().unwrap();
        assert!(
            s.contains("тишина до конца: p50 460мс, p95 460мс, ходов 1"),
            "{s}"
        );
    }
}
