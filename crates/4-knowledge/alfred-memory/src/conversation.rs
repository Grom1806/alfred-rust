//! Журнал бесед: реплики 30 суток и дневные сводки (текст сводки приносит мозг, крейт только хранит).

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::clock::DAY;
use crate::error::MemoryError;
use crate::jsonl;
use crate::memory::Memory;
use crate::talk::Exchange;
use crate::text::Doc;

/// Один обмен репликами.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Turn {
    /// Когда (секунды Unix).
    pub at: u64,
    /// Что сказал хозяин.
    pub owner: String,
    /// Что ответил Альфред.
    pub alfred: String,
    /// Коды выполненных действий.
    pub actions: Vec<String>,
}

/// Реплика с секретом: сама она на диск не пишется.
const HIDDEN: &str = "[секретное скрыто]";

impl Turn {
    /// Скрыта ли просьба: вспоминать в ней нечего.
    pub(crate) fn is_hidden(&self) -> bool {
        self.owner == HIDDEN
    }
}

impl fmt::Debug for Turn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Turn@{}{:?}", self.at, self.actions)
    }
}

/// Сводка за сутки.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct DaySummary {
    /// Номер суток от начала эпохи Unix.
    pub day: u64,
    /// Текст сводки.
    pub text: String,
}

impl fmt::Debug for DaySummary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "DaySummary#{}", self.day)
    }
}

pub(crate) struct ConvEntry {
    pub(crate) turn: Turn,
    pub(crate) doc: Doc,
}

pub(crate) struct SummaryEntry {
    pub(crate) summary: DaySummary,
    pub(crate) doc: Doc,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum ConvIn {
    Turn {
        at: u64,
        owner: String,
        alfred: String,
        #[serde(default)]
        actions: Vec<String>,
    },
    Summary {
        day: u64,
        text: String,
    },
}

#[derive(Serialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum ConvOut<'a> {
    Turn {
        at: u64,
        owner: &'a str,
        alfred: &'a str,
        actions: &'a [String],
    },
    Summary {
        day: u64,
        text: &'a str,
    },
}

impl<'a> ConvOut<'a> {
    fn turn(t: &'a Turn) -> Self {
        Self::Turn {
            at: t.at,
            owner: &t.owner,
            alfred: &t.alfred,
            actions: &t.actions,
        }
    }
}

impl Memory {
    pub(crate) fn load_conversation(&mut self) -> Result<(), MemoryError> {
        let path = self.dir.join("conversation.jsonl");
        let loaded = jsonl::load::<ConvIn>(&path)?;
        self.conv_log = jsonl::Appender::new(path, loaded.clean_end);
        for rec in loaded.records {
            match rec {
                ConvIn::Turn {
                    at,
                    owner,
                    alfred,
                    actions,
                } => self.push_turn(Turn {
                    at,
                    owner,
                    alfred,
                    actions,
                }),
                ConvIn::Summary { day, text } => self.put_summary(DaySummary { day, text }),
            }
        }
        self.conv_lines = loaded.lines;
        self.prune_in_memory();
        // Лишние строки (негодные, замещённые сводки, устаревшие реплики) - повод переписать файл.
        if loaded.lines != self.turns.len() + self.summaries.len() {
            self.rewrite_conversation()?;
        }
        Ok(())
    }

    fn push_turn(&mut self, turn: Turn) {
        let doc = Doc::new(&format!("{} {}", turn.owner, turn.alfred));
        self.turns.push(ConvEntry { turn, doc });
    }

    fn put_summary(&mut self, summary: DaySummary) {
        let doc = Doc::new(&summary.text);
        match self
            .summaries
            .iter_mut()
            .find(|s| s.summary.day == summary.day)
        {
            Some(slot) => *slot = SummaryEntry { summary, doc },
            None => self.summaries.push(SummaryEntry { summary, doc }),
        }
        self.summaries.sort_unstable_by_key(|s| s.summary.day);
    }

    fn prune_in_memory(&mut self) {
        let now = self.clock.now();
        let turn_min = now.saturating_sub(self.opts.turn_days * DAY);
        let day_min = now.saturating_sub(self.opts.summary_days * DAY) / DAY;
        self.turns.retain(|t| t.turn.at >= turn_min);
        self.summaries.retain(|s| s.summary.day >= day_min);
    }

    pub(crate) fn rewrite_conversation(&mut self) -> Result<(), MemoryError> {
        let path = self.dir.join("conversation.jsonl");
        let it = self
            .summaries
            .iter()
            .map(|s| ConvOut::Summary {
                day: s.summary.day,
                text: &s.summary.text,
            })
            .chain(self.turns.iter().map(|t| ConvOut::turn(&t.turn)));
        jsonl::rewrite(&path, it)?;
        self.conv_log.reset();
        self.conv_lines = self.turns.len() + self.summaries.len();
        Ok(())
    }

    /// Записывает обмен репликами; `actions` - короткие коды действий («`open_app`» и т. п.).
    pub fn add_turn(
        &mut self,
        owner: &str,
        alfred: &str,
        actions: &[&str],
    ) -> Result<(), MemoryError> {
        // Пароль, пин или токен, сказанные вслух, на диск не пишутся ни в какой реплике.
        let hide = |t: &str| {
            if crate::is_sensitive(t) {
                HIDDEN.to_owned()
            } else {
                t.to_owned()
            }
        };
        let turn = Turn {
            at: self.clock.now(),
            owner: hide(owner),
            alfred: hide(alfred),
            actions: actions.iter().map(|a| (*a).to_owned()).collect(),
        };
        // Долго не перезапускали: устаревшее уходит и без нового открытия, раз в сутки.
        let limit = (self.opts.turn_days + 1) * DAY;
        if self
            .turns
            .first()
            .is_some_and(|t| turn.at.saturating_sub(t.turn.at) > limit)
        {
            self.prune_conversation()?;
        }
        self.conv_log.append(&ConvOut::turn(&turn), false)?;
        self.conv_lines += 1;
        self.push_turn(turn);
        self.exchange.said();
        Ok(())
    }

    /// Забыть реплики и сводки, где есть все слова запроса: файл переписывается без них.
    pub fn forget_conversation(&mut self, query: &str) -> Result<usize, MemoryError> {
        let q = Doc::new(query);
        let before = self.turns.len() + self.summaries.len();
        self.turns.retain(|t| !t.doc.contains_all(&q));
        self.summaries.retain(|s| !s.doc.contains_all(&q));
        let removed = before - (self.turns.len() + self.summaries.len());
        if removed > 0 {
            self.exchange = Exchange::default();
            self.rewrite_conversation()?;
        }
        Ok(removed)
    }

    /// Сохраняет сводку суток (заменяет прежнюю за тот же день).
    pub fn set_summary(&mut self, day: u64, text: &str) -> Result<(), MemoryError> {
        if crate::is_sensitive(text) {
            return Err(MemoryError::Sensitive);
        }
        if text.trim().is_empty() {
            return Err(MemoryError::Empty);
        }
        self.conv_log
            .append(&ConvOut::Summary { day, text }, false)?;
        self.conv_lines += 1;
        self.put_summary(DaySummary {
            day,
            text: text.to_owned(),
        });
        Ok(())
    }

    /// Убирает устаревшие реплики и сводки и переписывает файл, если что-то убрано.
    pub fn prune_conversation(&mut self) -> Result<usize, MemoryError> {
        let before = self.turns.len() + self.summaries.len();
        self.prune_in_memory();
        let removed = before - (self.turns.len() + self.summaries.len());
        if removed > 0 {
            self.rewrite_conversation()?;
        }
        Ok(removed)
    }

    /// Реплики по порядку записи.
    pub fn turns(&self) -> impl Iterator<Item = &Turn> {
        self.turns.iter().map(|t| &t.turn)
    }

    /// Сводка суток.
    #[must_use]
    pub fn summary(&self, day: u64) -> Option<&DaySummary> {
        self.summaries
            .iter()
            .map(|s| &s.summary)
            .find(|s| s.day == day)
    }
}
