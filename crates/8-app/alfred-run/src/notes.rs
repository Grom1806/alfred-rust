//! Подписи к записям голоса: что считать верной подписью, а что сырьём.
//!
//! Фраза получает подпись, только когда ей можно верить:
//! - код (или выученный навык) исполнил её удачно и хозяин не отменил её 15 с;
//! - либо хозяин поправил слух («нет, я сказал …»), и подпись получает прежняя запись.
//!
//! Всё прочее (мозг, непонятое, отменённое, слова-исправления, ответ на вопрос) уходит в банк
//! как неразмеченное: сырьё, но не учитель. Тексты хозяина в журнал отсюда не попадают.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

use alfred_voice_records::{Bank, Save, Source};

use crate::front::MemoryTurn;

/// Сколько ждать, не отменит ли хозяин только что исполненное.
pub(crate) const CONFIRM: Duration = Duration::from_secs(15);
/// Столько фраз ждут подтверждения одновременно; лишнюю уводим в неразмеченное.
const MAX_WAITING: usize = 8;

/// Что вышло из хода.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Turn {
    /// Кто исполнил фразу удачно; `None` — не исполнена кодом или не удалась.
    pub(crate) executed: Option<Source>,
    /// Звук и текст говорят одно и то же.
    pub(crate) own_words: bool,
    /// Фраза поправляет предыдущую.
    pub(crate) corrects: bool,
    /// Фраза отменяет предыдущую («отмени», «верни как было»).
    pub(crate) undo: bool,
}

#[derive(Debug)]
struct Waiting {
    audio: Box<[i16]>,
    text: Box<str>,
    /// Чем станет запись, если за 15 с её не отменят.
    would_be: Option<Source>,
    at: Instant,
}

/// Очередь фраз, ждущих подтверждения, и ручка к банку.
#[derive(Debug)]
pub(crate) struct Notes {
    bank: Arc<Bank>,
    queue: VecDeque<Waiting>,
}

impl Notes {
    pub(crate) fn new(bank: Arc<Bank>) -> Self {
        Self {
            bank,
            queue: VecDeque::with_capacity(MAX_WAITING),
        }
    }

    pub(crate) fn bank(&self) -> &Bank {
        &self.bank
    }

    fn put(&self, audio: Box<[i16]>, text: &str, source: Source) {
        self.bank.save(Save {
            audio,
            text: text.into(),
            source,
        });
    }

    /// Итог хода. `audio` — звук фразы (если слух его отдал), `text` — что исполнялось.
    pub(crate) fn turn(&mut self, now: Instant, audio: Option<Vec<i16>>, text: &str, how: Turn) {
        self.flush(now, false);
        if let Some(prev) = self.queue.pop_back() {
            if how.corrects {
                // Хозяин назвал верные слова: прежний звук получает их, если они исполнились.
                if how.executed.is_some() {
                    self.put(prev.audio, text, Source::Correction);
                } else {
                    self.put(prev.audio, &prev.text, Source::Unlabeled);
                }
            } else if how.undo {
                self.put(prev.audio, &prev.text, Source::Unlabeled);
            } else {
                self.queue.push_back(prev);
            }
        }
        let Some(audio) = audio else {
            return;
        };
        let audio: Box<[i16]> = audio.into();
        if !how.own_words {
            self.put(audio, text, Source::Unlabeled);
            return;
        }
        if self.queue.len() >= MAX_WAITING
            && let Some(old) = self.queue.pop_front()
        {
            self.put(old.audio, &old.text, Source::Unlabeled);
        }
        self.queue.push_back(Waiting {
            audio,
            text: text.into(),
            would_be: how.executed,
            at: now,
        });
    }

    /// Фраза, на которую не ответили кодом (переспрос и т. п.): только сырьё.
    pub(crate) fn raw(&mut self, now: Instant, audio: Option<Vec<i16>>, text: &str) {
        self.flush(now, false);
        if let Some(a) = audio {
            self.put(a.into(), text, Source::Unlabeled);
        }
    }

    /// Ход о памяти хозяина («запомни», «вспомни», «забудь»): его слова в банк не идут ни звуком,
    /// ни текстом. «Забудь» уносит и то, что ещё ждёт подтверждения.
    pub(crate) fn private(&mut self, now: Instant, corrects: bool, turn: MemoryTurn) {
        if turn == MemoryTurn::Forget {
            self.forget();
            return;
        }
        self.flush(now, false);
        if corrects {
            // Прежний звук это те же слова, расслышанные неверно.
            self.queue.pop_back();
        }
    }

    /// Отдать банку те, чей срок вышел. `all` — конец работы: неподтверждённое станет сырьём.
    pub(crate) fn flush(&mut self, now: Instant, all: bool) {
        while let Some(front) = self.queue.front() {
            let confirmed = now.saturating_duration_since(front.at) >= CONFIRM;
            if !(all || confirmed) {
                break;
            }
            let Some(w) = self.queue.pop_front() else {
                break;
            };
            match w.would_be {
                Some(src) if confirmed => self.put(w.audio, &w.text, src),
                _ => self.put(w.audio, &w.text, Source::Unlabeled),
            }
        }
    }

    /// Забыть всё, что ждёт (хозяин велел удалить записи).
    pub(crate) fn forget(&mut self) {
        self.queue.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alfred_voice_records::Caps;

    fn bank(tag: &str) -> (Arc<Bank>, std::path::PathBuf) {
        let d = std::env::temp_dir().join(format!("alfred-run-notes-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        (Arc::new(Bank::open(&d, Caps::default()).unwrap()), d)
    }

    #[allow(clippy::unnecessary_wraps)]
    fn clip() -> Option<Vec<i16>> {
        Some(vec![10; 16_000])
    }

    const OK: Turn = Turn {
        executed: Some(Source::Code),
        own_words: true,
        corrects: false,
        undo: false,
    };

    fn labels(d: &std::path::Path, file: &str) -> String {
        std::fs::read_to_string(d.join(file)).unwrap_or_default()
    }

    #[test]
    fn executed_phrase_is_labeled_only_after_fifteen_quiet_seconds() {
        let (b, d) = bank("confirm");
        let mut n = Notes::new(Arc::clone(&b));
        let t0 = Instant::now();
        n.turn(t0, clip(), "открой блокнот", OK);
        n.flush(t0 + Duration::from_secs(14), false);
        b.flush();
        assert_eq!(b.stats().total(), 0, "ещё ждём");
        n.flush(t0 + CONFIRM, false);
        b.flush();
        assert_eq!(b.stats().labeled, 1);
        assert!(labels(&d, "labels.jsonl").contains("\"source\":\"code\""));
        drop((n, b));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn undone_phrase_is_raw_not_labeled() {
        let (b, d) = bank("undo");
        let mut n = Notes::new(Arc::clone(&b));
        let t0 = Instant::now();
        n.turn(t0, clip(), "закрой хром", OK);
        let undo = Turn { undo: true, ..OK };
        n.turn(t0 + Duration::from_secs(3), clip(), "отмени", undo);
        n.flush(t0 + Duration::from_secs(60), false);
        b.flush();
        let st = b.stats();
        assert_eq!(
            (st.labeled, st.unlabeled),
            (1, 1),
            "«отмени» верна, «закрой» нет"
        );
        assert!(labels(&d, "labels.jsonl").contains("отмени"));
        assert!(labels(&d, "unlabeled.jsonl").contains("закрой хром"));
        drop((n, b));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn correction_labels_the_earlier_audio_with_the_intended_words() {
        let (b, d) = bank("correct");
        let mut n = Notes::new(Arc::clone(&b));
        let t0 = Instant::now();
        n.turn(
            t0,
            clip(),
            "открой пукнот",
            Turn {
                executed: None,
                ..OK
            },
        );
        let fix = Turn {
            corrects: true,
            own_words: false,
            ..OK
        };
        n.turn(t0 + Duration::from_secs(4), clip(), "открой блокнот", fix);
        n.flush(t0 + Duration::from_secs(60), true);
        b.flush();
        let lab = labels(&d, "labels.jsonl");
        assert_eq!(lab.lines().count(), 1);
        assert!(lab.contains("открой блокнот") && lab.contains("\"source\":\"correction\""));
        // Звук самого «нет, я сказал…» несёт лишние слова: он сырьё.
        assert_eq!(b.stats().unlabeled, 1);
        drop((n, b));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn failed_correction_does_not_label_anything() {
        let (b, d) = bank("badfix");
        let mut n = Notes::new(Arc::clone(&b));
        let t0 = Instant::now();
        n.turn(
            t0,
            clip(),
            "открой пукнот",
            Turn {
                executed: None,
                ..OK
            },
        );
        let fix = Turn {
            corrects: true,
            executed: None,
            ..OK
        };
        n.turn(t0 + Duration::from_secs(2), clip(), "открой блокнот", fix);
        n.flush(t0, true);
        b.flush();
        assert_eq!(b.stats().labeled, 0);
        drop((n, b));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn brain_or_unexecuted_phrases_and_foreign_words_are_raw() {
        let (b, d) = bank("raw");
        let mut n = Notes::new(Arc::clone(&b));
        let t0 = Instant::now();
        n.turn(
            t0,
            clip(),
            "расскажи анекдот",
            Turn {
                executed: None,
                ..OK
            },
        );
        n.turn(
            t0,
            clip(),
            "нет я сказал х",
            Turn {
                own_words: false,
                ..OK
            },
        );
        n.raw(t0, clip(), "блокнот или блог");
        n.flush(t0 + CONFIRM, false);
        b.flush();
        let st = b.stats();
        assert_eq!((st.labeled, st.unlabeled), (0, 3));
        drop((n, b));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn shutdown_does_not_confirm_young_phrases() {
        let (b, d) = bank("shutdown");
        let mut n = Notes::new(Arc::clone(&b));
        let t0 = Instant::now();
        n.turn(t0, clip(), "открой блокнот", OK);
        n.flush(t0 + Duration::from_secs(1), true);
        b.flush();
        assert_eq!((b.stats().labeled, b.stats().unlabeled), (0, 1));
        drop((n, b));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn forget_drops_waiting_audio() {
        let (b, d) = bank("forget");
        let mut n = Notes::new(Arc::clone(&b));
        let t0 = Instant::now();
        n.turn(t0, clip(), "открой блокнот", OK);
        n.forget();
        n.flush(t0 + CONFIRM, true);
        b.flush();
        assert_eq!(b.stats().total(), 0);
        drop((n, b));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn queue_is_bounded() {
        let (b, d) = bank("bound");
        let mut n = Notes::new(Arc::clone(&b));
        let t0 = Instant::now();
        for i in 0..20 {
            n.turn(t0 + Duration::from_millis(i), clip(), "раз", OK);
        }
        assert!(n.queue.len() <= MAX_WAITING);
        drop((n, b));
        std::fs::remove_dir_all(&d).unwrap();
    }
}
