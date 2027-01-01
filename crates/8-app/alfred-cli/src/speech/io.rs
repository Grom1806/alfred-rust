//! Вывод голосового режима: речь текстом без ключа и печать событий цикла.
//! Чистая логика без устройств, проверяется на любой ОС.

use std::io::{self, Write};

use alfred_domain::TurnEvent;
use alfred_journal::EventLog;
use alfred_run::LoopEvent;
use alfred_voice::{Tts, VoiceError};

use crate::lessons::learn::Beat;
use crate::setup::timing::format_timing;
use crate::setup::tokens::SessionTokens;
use crate::speech::latency::Latency;

/// Синтезатор без звука: печатает текст реплики, чтобы цепь работала и без ключа.
#[derive(Debug, Default)]
pub(crate) struct TextTts;

impl Tts for TextTts {
    fn begin(&mut self) -> Result<(), VoiceError> {
        Ok(())
    }

    fn speak_chunk(&mut self, text: &str) -> Result<(), VoiceError> {
        // Закрытый stdout не должен ронять цикл.
        let _ = writeln!(io::stdout().lock(), "речь: {}", text.trim());
        Ok(())
    }

    fn end(&mut self) -> Result<(), VoiceError> {
        Ok(())
    }

    fn stop(&mut self) {}

    fn sound_probe(&self) -> Option<alfred_voice::SoundProbe> {
        Some(Box::new(|| Some(false)))
    }
}

/// Что событие цикла значит для фонового обучения карт: проснулся, идёт ход или ход закончен.
/// Пока событий нет, цикл спит и обучение не просыпается: таймеров нет.
pub(crate) const fn beat_of(event: &LoopEvent) -> Beat {
    match event {
        LoopEvent::SpeechStarted | LoopEvent::Turn(TurnEvent::Started { .. }) => Beat::Wake,
        LoopEvent::Turn(TurnEvent::Finished { .. }) | LoopEvent::Stopped => Beat::Done,
        _ => Beat::Activity,
    }
}

/// Печатает события цикла, сворачивает отметки хода в строку таймингов, пишет журнал.
pub(crate) struct LoopPrinter {
    show_events: bool,
    marks: Vec<TurnEvent>,
    journal: Option<EventLog>,
    tally: SessionTokens,
    latency: Latency,
}

impl LoopPrinter {
    pub(crate) fn new(show_events: bool, journal: Option<EventLog>) -> Self {
        Self {
            show_events,
            marks: Vec::new(),
            journal,
            tally: SessionTokens::default(),
            latency: Latency::default(),
        }
    }

    /// Итог сессии для вывода при выходе.
    #[cfg(windows)]
    pub(crate) fn summary(&self) -> Option<String> {
        match (self.tally.summary(), self.latency.summary()) {
            (Some(a), Some(b)) => Some(format!("{a}\n{b}")),
            (a, b) => a.or(b),
        }
    }

    /// Замеры последней фразы в журнал: первый звук приходит уже после конца хода.
    fn save_phrase(&mut self) {
        if let (Some(j), Some(times)) = (self.journal.as_mut(), self.latency.phrase()) {
            j.record_voice(&times);
        }
    }

    /// Одно событие: в журнал (если есть) и на экран (при `--events`).
    pub(crate) fn handle(&mut self, out: &mut impl Write, event: &LoopEvent) -> io::Result<()> {
        if matches!(event, LoopEvent::SpeechEnded) {
            self.save_phrase();
        }
        if let Some(line) = self.latency.observe(event, std::time::Instant::now())
            && self.show_events
        {
            writeln!(out, "  {line}")?;
        }
        if let LoopEvent::Turn(turn) = event {
            if let Some(j) = self.journal.as_mut() {
                j.record(turn);
            }
            self.tally.observe(turn);
            if matches!(
                turn,
                TurnEvent::Mark { .. } | TurnEvent::Round { .. } | TurnEvent::Tokens { .. }
            ) {
                self.marks.push(turn.clone());
                if matches!(
                    turn,
                    TurnEvent::Mark {
                        stage: alfred_domain::Stage::Finished,
                        ..
                    }
                ) {
                    let line = format_timing(&self.marks);
                    self.marks.clear();
                    if let (true, Some(line)) = (self.show_events, line) {
                        writeln!(out, "  {line}")?;
                    }
                }
                return out.flush();
            }
        }
        if self.show_events {
            writeln!(out, "  {event:?}")?;
        }
        out.flush()
    }
}

impl Drop for LoopPrinter {
    fn drop(&mut self) {
        self.save_phrase();
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use alfred_domain::{Stage, TurnId};

    fn mark(stage: Stage, at_us: u64) -> LoopEvent {
        LoopEvent::Turn(TurnEvent::Mark {
            turn: TurnId::new(1),
            stage,
            at_us,
        })
    }

    #[test]
    fn loop_events_map_to_wake_activity_done() {
        use alfred_domain::TurnId;
        let t = TurnId::new(1);
        assert_eq!(beat_of(&LoopEvent::SpeechStarted), Beat::Wake);
        assert_eq!(
            beat_of(&LoopEvent::Turn(TurnEvent::Started { turn: t, chars: 3 })),
            Beat::Wake
        );
        assert_eq!(
            beat_of(&LoopEvent::Turn(TurnEvent::Finished { turn: t })),
            Beat::Done
        );
        assert_eq!(beat_of(&LoopEvent::Stopped), Beat::Done);
        assert_eq!(beat_of(&LoopEvent::SpeechEnded), Beat::Activity);
        assert_eq!(beat_of(&mark(Stage::Parsed, 1)), Beat::Activity);
    }

    #[test]
    fn prints_events_and_timing_once_per_turn() {
        let mut p = LoopPrinter::new(true, None);
        let mut out = Vec::new();
        p.handle(&mut out, &LoopEvent::SpeechStarted).unwrap();
        p.handle(&mut out, &mark(Stage::Parsed, 12)).unwrap();
        p.handle(&mut out, &mark(Stage::Finished, 500)).unwrap();
        let s = String::from_utf8(out).unwrap();
        assert!(s.contains("SpeechStarted"));
        assert!(!s.contains("Mark"));
        assert_eq!(s.matches("тайминг:").count(), 1);
        assert_eq!(p.marks.len(), 0);
    }

    #[test]
    fn every_phrase_leaves_its_times_in_the_journal_and_no_words() {
        let path = std::env::temp_dir().join(format!("alf-voice-{}.jsonl", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut p = LoopPrinter::new(false, Some(EventLog::open(&path).unwrap()));
        let mut out = Vec::new();
        let phrase = [
            LoopEvent::SpeechEnded,
            LoopEvent::EndSilence { ms: 460 },
            LoopEvent::Recognized,
            LoopEvent::BrainSent { reused: true },
            mark(Stage::Finished, 500_000),
            // Звук приходит после конца хода.
            LoopEvent::FirstAudioChunk { after_us: 700_000 },
            LoopEvent::FirstPcm { after_us: 90_000 },
        ];
        // Вторая фраза не нам, третья последняя перед выходом.
        for event in (phrase.iter())
            .chain([&LoopEvent::SpeechEnded, &LoopEvent::Ignored])
            .chain(&phrase[..5])
        {
            p.handle(&mut out, event).unwrap();
        }
        drop(p);
        let text = std::fs::read_to_string(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        let voice: Vec<&str> = text.lines().filter(|l| l.contains("voice")).collect();
        assert_eq!(voice.len(), 2, "{text}");
        assert!(
            voice[0].contains(r#""event":"voice","turn":1,"ahead":true"#)
                && voice[0].contains(r#""silence":460"#)
                && voice[0].contains(r#""sound":790"#),
            "{text}"
        );
        assert!(!voice[1].contains("sound"), "{text}");
    }

    #[test]
    fn silent_without_events_flag() {
        let mut p = LoopPrinter::new(false, None);
        let mut out = Vec::new();
        p.handle(&mut out, &LoopEvent::BargeIn).unwrap();
        p.handle(&mut out, &mark(Stage::Finished, 5)).unwrap();
        assert_eq!(out.len(), 0);
    }

    #[test]
    fn text_tts_never_fails() {
        let mut t = TextTts;
        assert!(t.begin().is_ok());
        assert!(t.speak_chunk("привет").is_ok());
        assert!(t.end().is_ok());
        t.stop();
    }
}
