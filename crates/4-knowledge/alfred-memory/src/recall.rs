//! Поиск воспоминаний: BM25 по фактам, репликам и сводкам, надбавки, упаковка в бюджет символов.

use crate::clock::DAY;
use crate::fact::{MemoryScope, ModelTrust, Source, Subject};
use crate::memory::Memory;
use crate::text::Doc;
use crate::when::{common, date, day_bound, local_day};

const K1: f32 = 1.2;
const B: f32 = 0.75;
/// Прошлых реплик в одной подсказке: они лишь напоминание, место нужно фактам.
const MAX_TURNS: usize = 2;

/// Что вспомнилось.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecalledKind {
    /// Факт с этим номером.
    Fact(u64),
    /// Реплика с этой отметкой времени.
    Turn(u64),
    /// Сводка этих суток.
    Summary(u64),
}

/// Одно воспоминание для подсказки модели.
#[derive(Debug, Clone, PartialEq)]
pub struct Recalled {
    /// Откуда.
    pub kind: RecalledKind,
    /// Текст для подсказки.
    pub text: String,
    /// Итоговая оценка (больше - важнее).
    pub score: f32,
}

struct Cand<'a> {
    doc: &'a Doc,
    kind: RecalledKind,
    boost: f32,
    /// Сколько слов темы должно совпасть.
    need: usize,
    /// Когда сказано.
    at: u64,
}

#[allow(clippy::cast_precision_loss)]
fn days(secs: u64) -> f32 {
    secs as f32 / DAY as f32
}

impl Memory {
    /// Вспоминает для локальной модели (видна вся память).
    #[must_use]
    pub fn recall(&self, query: &str, budget_chars: usize) -> Vec<Recalled> {
        self.recall_for(query, budget_chars, ModelTrust::OnDevice)
    }

    /// Вспоминает для модели с данной степенью доверия: личное не уходит в бесплатное облако.
    #[must_use]
    pub fn recall_for(&self, query: &str, budget_chars: usize, trust: ModelTrust) -> Vec<Recalled> {
        if budget_chars == 0 {
            return Vec::new();
        }
        let now = self.clock.now();
        let q = Doc::new(query);
        // «Сделай», «открой», «мне» есть в любой просьбе: по ним вспоминалось бы лишнее.
        let terms: Vec<&str> = q.terms().filter(|t| !common(t)).collect();
        let bare = q.term_count() == 0;
        let cands = self.candidates(trust, now, !bare, terms.len());
        let mut scored: Vec<(f32, &Cand<'_>)> = if bare {
            // Без запроса: только закреплённое.
            cands
                .iter()
                .filter(|c| c.boost > 0.0)
                .map(|c| (c.boost, c))
                .collect()
        } else {
            Self::bm25(&terms, &cands)
        };
        // Подходят одинаково («код домофона 12» и «код домофона 34»): первым сказанное позже.
        scored.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.1.at.cmp(&a.1.at)));
        let ranked = scored.into_iter().map(|(s, c)| (s, c.kind));
        self.pack(ranked, budget_chars)
    }

    fn candidates(
        &self,
        trust: ModelTrust,
        now: u64,
        has_query: bool,
        asked: usize,
    ) -> Vec<Cand<'_>> {
        let mut out =
            Vec::with_capacity(self.facts.len() + self.turns.len() + self.summaries.len());
        for e in &self.facts {
            let f = &e.fact;
            if !self.alive(f) || !trust.allows(f.scope) {
                continue;
            }
            let boost = if has_query {
                let mut b = 0.7 + 0.3 * f.confidence;
                if f.pinned {
                    b *= 1.5;
                }
                if f.source == Source::OwnerSaid {
                    b *= 1.2;
                }
                let age = days(now.saturating_sub(f.updated));
                if age < 7.0 {
                    b *= 1.15;
                } else if age < 30.0 {
                    b *= 1.05;
                }
                b
            } else if f.pinned {
                1.0 + days(f.updated) / 1e6
            } else {
                0.0
            };
            out.push(Cand {
                doc: &e.doc,
                kind: RecalledKind::Fact(f.id),
                boost,
                need: 1,
                at: f.updated,
            });
        }
        // Реплики и сводки личные: бесплатному облаку не показываем.
        if has_query && trust.allows(MemoryScope::Local) {
            for t in &self.turns {
                let age = days(now.saturating_sub(t.turn.at));
                let boost = 0.8 * (0.5 + 0.5 / (1.0 + age / 7.0));
                out.push(Cand {
                    doc: &t.doc,
                    kind: RecalledKind::Turn(t.turn.at),
                    boost,
                    // Прошлая просьба нужна, когда речь о том же, а не об одном общем слове.
                    need: asked / 2 + 1,
                    at: t.turn.at,
                });
            }
            for s in &self.summaries {
                out.push(Cand {
                    doc: &s.doc,
                    kind: RecalledKind::Summary(s.summary.day),
                    boost: 0.9,
                    need: 1,
                    at: s.summary.day * DAY,
                });
            }
        }
        out
    }

    #[allow(clippy::cast_precision_loss)]
    fn bm25<'a, 'b>(terms: &[&str], cands: &'b [Cand<'a>]) -> Vec<(f32, &'b Cand<'a>)> {
        let n = cands.len() as f32;
        let avg = (cands.iter().map(|c| c.doc.len() as f32).sum::<f32>() / n.max(1.0)).max(1.0);
        let idf: Vec<f32> = terms
            .iter()
            .map(|t| {
                let df = cands.iter().filter(|c| c.doc.tf(t) > 0).count() as f32;
                (1.0 + (n - df + 0.5) / (df + 0.5)).ln()
            })
            .collect();
        cands
            .iter()
            .filter(|c| terms.iter().filter(|t| c.doc.tf(t) > 0).count() >= c.need)
            .filter_map(|c| {
                let norm = K1 * (1.0 - B + B * c.doc.len() as f32 / avg);
                let raw: f32 = terms
                    .iter()
                    .zip(&idf)
                    .map(|(t, idf)| {
                        let tf = f32::from(c.doc.tf(t));
                        if tf == 0.0 {
                            0.0
                        } else {
                            idf * tf * (K1 + 1.0) / (tf + norm)
                        }
                    })
                    .sum();
                (raw > 0.0).then_some((raw * c.boost, c))
            })
            .collect()
    }

    fn pack(
        &self,
        ranked: impl Iterator<Item = (f32, RecalledKind)>,
        budget: usize,
    ) -> Vec<Recalled> {
        let mut out: Vec<Recalled> = Vec::new();
        let mut left = budget;
        let mut turns = 0;
        for (score, kind) in ranked {
            if matches!(kind, RecalledKind::Turn(_)) {
                turns += 1;
                if turns > MAX_TURNS {
                    continue;
                }
            }
            let Some(text) = self.text_of(kind) else {
                continue;
            };
            let len = text.chars().count();
            if len <= left {
                left -= len;
                out.push(Recalled { kind, text, score });
            } else if out.is_empty() {
                // Лучшее воспоминание не влезло: лучше обрезок, чем пустота.
                let mut cut: String = text.chars().take(budget.saturating_sub(1)).collect();
                cut.push('…');
                out.push(Recalled {
                    kind,
                    text: cut,
                    score,
                });
                break;
            }
            if left == 0 {
                break;
            }
        }
        out
    }

    fn text_of(&self, kind: RecalledKind) -> Option<String> {
        match kind {
            RecalledKind::Fact(id) => self.facts.iter().find(|e| e.fact.id == id).map(|e| {
                let f = &e.fact;
                let text = match f.subject {
                    Subject::Owner | Subject::Preference => f.text.clone(),
                    _ => format!("{}: {}", f.subject.label(), f.text),
                };
                if !day_bound(&text) {
                    return text;
                }
                // «Завтра контрольная» верно только от того дня, когда это сказано.
                let day = local_day(f.updated, (self.opts.utc_offset)(f.updated));
                format!("{text} (сказано {})", date(day))
            }),
            RecalledKind::Turn(at) => self.turns.iter().find(|t| t.turn.at == at).map(|t| {
                if t.turn.alfred.is_empty() {
                    format!("раньше хозяин просил: {}", t.turn.owner)
                } else {
                    format!("{} → {}", t.turn.owner, t.turn.alfred)
                }
            }),
            RecalledKind::Summary(day) => self.summary(day).map(|s| s.text.clone()),
        }
    }
}
