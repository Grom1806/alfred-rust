//! Хранилище фактов: дозапись JSONL, слияние похожих, забывание, исправление, уплотнение.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::about::AboutOwner;
use crate::clock::{Clock, SystemClock};
use crate::conversation::{ConvEntry, SummaryEntry};
use crate::error::MemoryError;
use crate::fact::{Fact, MemoryScope, NewFact, Outcome, Remembered, Source, Subject};
use crate::jsonl::{self, Appender};
use crate::secret::is_sensitive;
use crate::talk::Exchange;
use crate::text::{Doc, extends, negated};

/// Меньше общих слов: это другой факт, даже если один целиком входит в другой.
const MERGE: f32 = 0.6;

/// Настройки хранилища.
#[derive(Debug, Clone, Copy)]
pub struct Options {
    /// Меньше строк в файле фактов не уплотняем.
    pub compact_min_lines: usize,
    /// Доля мусора в процентах, выше которой файл уплотняется.
    pub garbage_percent: usize,
    /// Сколько суток хранить реплики беседы.
    pub turn_days: u64,
    /// Сколько суток хранить дневные сводки.
    pub summary_days: u64,
    /// Местное смещение от UTC в минутах на этот момент: «вчера» начинается в полночь хозяина.
    pub utc_offset: fn(u64) -> i32,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            compact_min_lines: 16,
            garbage_percent: 30,
            turn_days: 30,
            summary_days: 365,
            utc_offset: |_| 0,
        }
    }
}

/// Папка памяти по умолчанию: `%LOCALAPPDATA%\alfred\memory` (вне Windows - в `~/.local/share`).
#[must_use]
pub fn default_dir() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("LOCALAPPDATA") {
        return Some(PathBuf::from(p).join("alfred").join("memory"));
    }
    std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share/alfred/memory"))
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum FactIn {
    Put { fact: Fact },
    Del { id: u64 },
}

#[derive(Serialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum FactOut<'a> {
    Put { fact: &'a Fact },
    Del { id: u64, at: u64 },
}

/// В журнале забывания нет текста: только что, когда и о чём.
#[derive(Serialize)]
struct ForgetLine {
    id: u64,
    subject: String,
    at: u64,
}

pub(crate) struct Entry {
    pub(crate) fact: Fact,
    pub(crate) doc: Doc,
}

fn index_text(subject: &Subject, text: &str) -> String {
    match subject {
        Subject::Person(n) => format!("{n} {text}"),
        _ => text.to_owned(),
    }
}

impl Entry {
    fn new(fact: Fact) -> Self {
        let doc = Doc::new(&index_text(&fact.subject, &fact.text));
        Self { fact, doc }
    }
}

/// Память: факты и беседы одной папки.
pub struct Memory {
    pub(crate) clock: Box<dyn Clock>,
    pub(crate) opts: Options,
    pub(crate) dir: PathBuf,
    pub(crate) facts: Vec<Entry>,
    fact_log: Appender,
    fact_lines: usize,
    next_id: u64,
    forget_log: Appender,
    pub(crate) turns: Vec<ConvEntry>,
    pub(crate) summaries: Vec<SummaryEntry>,
    pub(crate) conv_log: Appender,
    pub(crate) conv_lines: usize,
    /// Что осталось от последнего обмена: его стирает «забудь это».
    pub(crate) exchange: Exchange,
    /// Листок «о хозяине»: хозяин может его выключить.
    pub(crate) about: AboutOwner,
}

impl Memory {
    /// Открывает папку (создаёт при отсутствии) с настоящими часами и настройками по умолчанию.
    pub fn open(dir: impl AsRef<Path>) -> Result<Self, MemoryError> {
        Self::open_with(dir, Options::default(), Box::new(SystemClock))
    }

    /// Открывает с заданными настройками и часами.
    pub fn open_with(
        dir: impl AsRef<Path>,
        opts: Options,
        clock: Box<dyn Clock>,
    ) -> Result<Self, MemoryError> {
        let dir = dir.as_ref().to_path_buf();
        std::fs::create_dir_all(&dir)?;
        let facts_path = dir.join("facts.jsonl");
        let loaded = jsonl::load::<FactIn>(&facts_path)?;
        let mut live: HashMap<u64, Fact> = HashMap::new();
        let mut max_id = 0;
        for rec in loaded.records {
            match rec {
                FactIn::Put { fact } => {
                    max_id = max_id.max(fact.id);
                    live.insert(fact.id, fact);
                }
                FactIn::Del { id } => {
                    max_id = max_id.max(id);
                    live.remove(&id);
                }
            }
        }
        let now = clock.now();
        live.retain(|_, f| f.expires.is_none_or(|e| e > now));
        let mut facts: Vec<Entry> = live.into_values().map(Entry::new).collect();
        facts.sort_unstable_by_key(|e| e.fact.id);
        let mut mem = Self {
            clock,
            opts,
            facts,
            fact_log: Appender::new(facts_path, loaded.clean_end),
            fact_lines: loaded.lines,
            next_id: max_id + 1,
            forget_log: Appender::new(dir.join("forgotten.jsonl"), true),
            turns: Vec::new(),
            summaries: Vec::new(),
            conv_log: Appender::new(dir.join("conversation.jsonl"), true),
            conv_lines: 0,
            exchange: Exchange::default(),
            about: AboutOwner::default(),
            dir,
        };
        mem.load_conversation()?;
        mem.compact_if_needed()?;
        Ok(mem)
    }

    /// Живой ли факт сейчас.
    pub(crate) fn alive(&self, f: &Fact) -> bool {
        f.expires.is_none_or(|e| e > self.clock.now())
    }

    /// Всего строк в файле фактов (для проверки уплотнения).
    #[must_use]
    pub fn fact_file_lines(&self) -> usize {
        self.fact_lines
    }

    /// Запомнить текст хозяина по теме (с проверкой на дубликат).
    pub fn remember(&mut self, text: &str, subject: Subject) -> Result<Remembered, MemoryError> {
        self.remember_with(NewFact::owner_said(subject, text))
    }

    /// Предложение от мозга: источник - предположение, уверенность не выше 0,8.
    /// Не затирает то, что сказал хозяин.
    pub fn propose(&mut self, mut fact: NewFact) -> Result<Remembered, MemoryError> {
        fact.source = Source::Inferred;
        fact.confidence = fact.confidence.clamp(0.0, 0.8);
        self.remember_with(fact)
    }

    /// Полная запись: создаёт факт или сливает с похожим той же темы.
    pub fn remember_with(&mut self, nf: NewFact) -> Result<Remembered, MemoryError> {
        let text = nf.text.trim();
        if text.is_empty() {
            return Err(MemoryError::Empty);
        }
        if is_sensitive(text) {
            return Err(MemoryError::Sensitive);
        }
        let now = self.clock.now();
        let scope = nf.scope.unwrap_or_else(|| nf.subject.default_scope());
        let confidence = nf.confidence.clamp(0.0, 1.0);
        let doc = Doc::new(&index_text(&nf.subject, text));
        let Some(idx) = self.find_similar(&nf.subject, text, &doc) else {
            let fact = Fact {
                id: self.next_id,
                subject: nf.subject,
                text: text.to_owned(),
                source: nf.source,
                confidence,
                created: now,
                updated: now,
                expires: nf.expires,
                pinned: nf.pinned,
                scope,
            };
            self.next_id += 1;
            let id = fact.id;
            let news = self.first_health(&fact);
            self.append_put(&fact)?;
            self.facts.push(Entry::new(fact));
            self.exchange.fact(id);
            self.about.news |= news;
            self.compact_if_needed()?;
            return Ok(Remembered {
                id,
                outcome: Outcome::Created,
            });
        };
        let entry = &mut self.facts[idx];
        let f = &mut entry.fact;
        // Сказано меньше, чем известно: подробность не теряется.
        let news = entry.doc.term_count() < doc.term_count() || negated(&f.text) != negated(text);
        let stronger = nf.source.rank() >= f.source.rank();
        let outcome = if news && stronger {
            Outcome::Updated
        } else {
            Outcome::Merged
        };
        if stronger && (news || entry.doc.term_count() == doc.term_count()) {
            text.clone_into(&mut f.text);
            f.source = nf.source;
            f.confidence = confidence;
            entry.doc = doc;
        } else {
            f.confidence = f.confidence.max(confidence);
        }
        f.updated = now;
        f.pinned |= nf.pinned;
        f.expires = match (f.expires, nf.expires) {
            (Some(old), Some(new)) => Some(old.max(new)),
            _ => None,
        };
        if scope == MemoryScope::Local {
            f.scope = MemoryScope::Local;
        }
        let (fact, id) = (entry.fact.clone(), entry.fact.id);
        self.append_put(&fact)?;
        self.exchange.fact(id);
        self.compact_if_needed()?;
        Ok(Remembered { id, outcome })
    }

    /// Тот же факт: слова одного по порядку входят в другой. Хоть одно своё слово у каждого, и это
    /// два факта: «день рождения Кати 5 мая» и «день рождения Лены 5 мая». Повтор в памяти
    /// безвреден, затёртое не вернуть, поэтому похожее звучание («Алина» и «Алёна») не в счёт.
    fn find_similar(&self, subject: &Subject, text: &str, doc: &Doc) -> Option<usize> {
        let new = index_text(subject, text);
        let same = |e: &Entry| {
            let known = index_text(&e.fact.subject, &e.fact.text);
            extends(&known, &new)
                // «Люблю кофе» и «не люблю кофе» это одно, новое вернее; но «не люблю чай» не
                // отменяет «люблю чай с лимоном».
                && (negated(&known) == negated(&new) || e.doc.term_count() == doc.term_count())
        };
        self.facts
            .iter()
            .enumerate()
            .filter(|(_, e)| e.fact.subject == *subject)
            .map(|(i, e)| (i, e, e.doc.jaccard(doc)))
            .filter(|(_, e, near)| *near >= MERGE && same(e))
            .max_by(|a, b| a.2.total_cmp(&b.2))
            .map(|(i, ..)| i)
    }

    /// Забыть всё, где есть все слова запроса. Текст уходит и из файла: сначала запись о
    /// забытом, потом файл без него; в журнале забывания текста нет. Возвращает номера забытых фактов.
    pub fn forget(&mut self, query: &str) -> Result<Vec<u64>, MemoryError> {
        let q = Doc::new(query);
        if q.term_count() == 0 {
            return Ok(Vec::new());
        }
        let ids: Vec<u64> = self
            .facts
            .iter()
            .filter(|e| e.doc.contains_all(&q))
            .map(|e| e.fact.id)
            .collect();
        self.exchange = Exchange::default();
        self.erase_facts(&ids)?;
        Ok(ids)
    }

    /// Стереть факты с этими номерами из памяти и с диска.
    pub(crate) fn erase_facts(&mut self, ids: &[u64]) -> Result<(), MemoryError> {
        let now = self.clock.now();
        for &id in ids {
            if let Some(pos) = self.facts.iter().position(|e| e.fact.id == id) {
                let e = self.facts.remove(pos);
                self.fact_log.append(&FactOut::Del { id, at: now }, true)?;
                self.fact_lines += 1;
                self.forget_log.append(
                    &ForgetLine {
                        id,
                        subject: e.fact.subject.label(),
                        at: now,
                    },
                    false,
                )?;
            }
        }
        if !ids.is_empty() {
            self.compact_facts()?;
        }
        Ok(())
    }

    /// Исправить факт: находит самый подходящий под `old_query` и заменяет текст на слова хозяина.
    pub fn correct(&mut self, old_query: &str, new_text: &str) -> Result<u64, MemoryError> {
        let new_text = new_text.trim();
        let q = Doc::new(old_query);
        if q.term_count() == 0 || new_text.is_empty() {
            return Err(MemoryError::Empty);
        }
        let best = self
            .facts
            .iter()
            .enumerate()
            .filter_map(|(i, e)| {
                let common = e.doc.common(&q);
                // Не меньше половины слов запроса должно найтись в факте.
                (common * 2 >= q.term_count() && common > 0).then(|| (i, common, e.doc.jaccard(&q)))
            })
            .max_by(|a, b| a.1.cmp(&b.1).then(a.2.total_cmp(&b.2)))
            .map(|(i, _, _)| i)
            .ok_or(MemoryError::NotFound)?;
        let now = self.clock.now();
        let e = &mut self.facts[best];
        new_text.clone_into(&mut e.fact.text);
        e.fact.source = Source::OwnerSaid;
        e.fact.confidence = 1.0;
        e.fact.updated = now;
        e.doc = Doc::new(&index_text(&e.fact.subject, new_text));
        let (fact, id) = (e.fact.clone(), e.fact.id);
        self.append_put(&fact)?;
        self.compact_if_needed()?;
        Ok(id)
    }

    /// Живые факты темы (или все), по возрастанию номера.
    #[must_use]
    pub fn list(&self, subject: Option<&Subject>) -> Vec<&Fact> {
        self.facts
            .iter()
            .map(|e| &e.fact)
            .filter(|f| self.alive(f) && subject.is_none_or(|s| f.subject == *s))
            .collect()
    }

    /// Закрепить или открепить факт.
    pub fn pin(&mut self, id: u64, pinned: bool) -> Result<(), MemoryError> {
        let e = self
            .facts
            .iter_mut()
            .find(|e| e.fact.id == id)
            .ok_or(MemoryError::NotFound)?;
        e.fact.pinned = pinned;
        let fact = e.fact.clone();
        self.append_put(&fact)
    }

    fn append_put(&mut self, fact: &Fact) -> Result<(), MemoryError> {
        self.fact_log.append(&FactOut::Put { fact }, true)?;
        self.fact_lines += 1;
        Ok(())
    }

    fn compact_if_needed(&mut self) -> Result<(), MemoryError> {
        let garbage = self.fact_lines.saturating_sub(self.facts.len());
        if self.fact_lines >= self.opts.compact_min_lines
            && garbage * 100 > self.fact_lines * self.opts.garbage_percent
        {
            self.compact_facts()?;
        }
        Ok(())
    }

    /// Атомарно переписывает файл фактов только живыми записями.
    pub fn compact_facts(&mut self) -> Result<(), MemoryError> {
        let now = self.clock.now();
        self.facts
            .retain(|e| e.fact.expires.is_none_or(|x| x > now));
        let path = self.dir.join("facts.jsonl");
        jsonl::rewrite(
            &path,
            self.facts.iter().map(|e| FactOut::Put { fact: &e.fact }),
        )?;
        self.fact_log.reset();
        self.fact_lines = self.facts.len();
        // Номер забытого факта новому не достаётся и после перезапуска.
        let last = self.next_id - 1;
        if last > 0 && self.facts.iter().all(|e| e.fact.id != last) {
            self.fact_log
                .append(&FactOut::Del { id: last, at: now }, true)?;
            self.fact_lines += 1;
        }
        Ok(())
    }
}
