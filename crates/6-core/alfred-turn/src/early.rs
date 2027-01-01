//! Исполнение по ходу речи: каждая законченная часть фразы стартует, не дожидаясь конца.
//!
//! Фраза делится на части по связкам («открой блокнот и закрой хром»). Часть, за которой
//! уже идёт следующая, закончена и исполняется сразу, один раз. Последняя часть ещё
//! растёт: она стартует, только если один и тот же разбор виден в двух устойчивых
//! кусках подряд и уверенность высокая. Начинаем лишь обратимое, не меняющее данных,
//! разрешённое защитой и только по слову хозяина; закрытие всегда ждёт финала.
//!
//! Что исполнено, помнится по (номер части, отпечаток). Финальная фраза берёт эти итоги
//! вместо повторного запуска и исполняет только остальное по порядку. Если финал на том же
//! месте даёт другое действие, итог честно говорит об этом: откатов нет.

use alfred_desktop::Desktop;
use alfred_domain::{
    ActionId, ActionKind, ActionOutcome, ActionRequest, Fingerprint, Origin, PolicyDecision,
    Reversibility, TurnEvent,
};
use alfred_exec::{CancelToken, Clock, Detail, IntentLog};
use alfred_fuzzy::says;
use alfred_intent::{AppCatalog, finished};

use crate::TurnEngine;
use crate::reply;

/// Уверенность, с которой можно стартовать ещё растущую последнюю часть.
const GROWING_MIN_CONFIDENCE: f32 = 0.85;
/// Наибольшее число частей одной фразы (как в плане мозга).
pub(crate) const MAX_CLAUSES: usize = crate::MAX_PLAN_ACTIONS;

/// Что за частичный текст пришёл.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartialKind {
    /// Обычный устойчивый кусок: последняя часть может ещё дорасти.
    Growing,
    /// Распознаватель пометил текст законченным: последняя часть тоже закончена.
    Final,
}

/// Часть фразы, исполненная по ходу речи.
#[derive(Debug)]
pub(crate) struct Executed {
    pub(crate) index: usize,
    pub(crate) fingerprint: Fingerprint,
    pub(crate) action: ActionId,
    pub(crate) outcome: ActionOutcome,
    /// Подробность этого дела: ответ и остаток фразы нуждаются в ней и после конца речи.
    detail: Option<Detail>,
}

/// Состояние одной фразы: что уже исполнено и что видели в прошлом куске.
#[derive(Debug, Default)]
pub(crate) struct EarlyState {
    executed: Vec<Executed>,
    /// Последняя (растущая) часть прошлого куска: номер и отпечаток.
    seen_last: Option<(usize, Fingerprint)>,
    /// Начинать ли и договорённые поиск, сайт или файл, пока хозяин говорит следующее.
    follows: bool,
}

impl EarlyState {
    /// Начинается новая фраза: всё прежнее забыто.
    pub(crate) fn begin_utterance(&mut self) {
        self.discard();
    }

    /// Пришла финальная фраза: прошлый кусок больше не нужен.
    pub(crate) fn forget_partial(&mut self) {
        self.seen_last = None;
    }

    /// Выбросить всё исполненное.
    pub(crate) fn discard(&mut self) {
        self.executed.clear();
        self.seen_last = None;
    }

    /// Сделанное кодом по ходу речи, строками списка шагов.
    pub(crate) fn told(&self, names: &AppCatalog) -> String {
        let done = self.executed.iter().filter(|e| e.outcome.is_success());
        let line = |e: &Executed| {
            let kind = e.fingerprint.kind();
            let said = reply::spoken(&e.outcome, kind, names, e.detail.as_ref());
            format!("by the code - done: {said}\n")
        };
        done.map(line).collect()
    }

    /// Есть ли исполненное по ходу речи.
    pub(crate) fn has_executed(&self) -> bool {
        !self.executed.is_empty()
    }

    /// Забрать итог части с номером `index`.
    pub(crate) fn take(&mut self, index: usize) -> Option<Executed> {
        let at = self.executed.iter().position(|e| e.index == index)?;
        Some(self.executed.swap_remove(at))
    }

    /// Забрать всё оставшееся (по порядку частей).
    pub(crate) fn take_rest(&mut self) -> Vec<Executed> {
        let mut rest = std::mem::take(&mut self.executed);
        rest.sort_by_key(|e| e.index);
        rest
    }

    /// Итог именно этого действия на месте `index`, если оно уже удалось по ходу речи.
    pub(crate) fn done(&self, index: usize, kind: &ActionKind) -> Option<&ActionOutcome> {
        self.get(index)
            .filter(|e| same_deed(&e.fingerprint, &kind.fingerprint()) && e.outcome.is_success())
            .map(|e| &e.outcome)
    }

    fn get(&self, index: usize) -> Option<&Executed> {
        self.executed.iter().find(|e| e.index == index)
    }
}

/// То же ли это дело. Слова слух уточняет до конца фразы: «рецепт борща» и «рецепта борща» ищут одно, и
/// вторая вкладка с тем же ни к чему.
fn same_deed(a: &Fingerprint, b: &Fingerprint) -> bool {
    a == b
        || match (a.kind(), b.kind()) {
            (
                ActionKind::WebSearch { engine, query },
                ActionKind::WebSearch {
                    engine: other,
                    query: said,
                },
            ) => engine == other && says(query.as_str(), said.as_str()) == Some(0),
            _ => false,
        }
}

/// Можно ли начинать действие по неоконченной фразе. `whole`: эту просьбу хозяин уже договорил и
/// говорит следующую, поэтому «найди рецепт борща» длиннее не станет.
fn allows_early(kind: &ActionKind, whole: bool) -> bool {
    kind.reversibility() == Reversibility::Reversible
        && !kind.changes_data()
        && (kind.allows_early_start() || whole && kind.only_shows() && !kind.only_tells())
}

impl<D: Desktop, C: Clock, L: IntentLog> TurnEngine<D, C, L> {
    /// Делать ли по ходу речи и то, что хозяин договорил и говорит следующее: искать, открывать сайты и
    /// файлы.
    pub const fn follow(&mut self, on: bool) {
        self.early.follows = on;
    }

    /// Началась новая фраза хозяина: забыть исполненное по прошлому куску.
    pub fn begin_utterance(&mut self) {
        self.sync_apps();
        self.early.begin_utterance();
        self.exec.new_request();
        self.amend.heard_mark = Some(self.exec.undo_mark());
    }

    /// Частичная речь. Возвращает события раннего действия (пусто, если ничего не начато).
    pub fn handle_partial(
        &mut self,
        text: &str,
        origin: Origin,
        cancel: &CancelToken,
    ) -> Vec<TurnEvent> {
        self.handle_partial_as(text, PartialKind::Growing, origin, cancel)
    }

    /// То же, что [`Self::handle_partial`], но с пометкой, закончен ли текст.
    pub fn handle_partial_as(
        &mut self,
        text: &str,
        kind: PartialKind,
        origin: Origin,
        cancel: &CancelToken,
    ) -> Vec<TurnEvent> {
        let mut events = Vec::new();
        if !self.cfg.early_start || !Self::is_owner(origin) || self.amends(text) {
            return events;
        }
        let mut rest = text;
        let mut seen_last = None;
        // Сколько текста занимает просьба, которую хозяин ещё не договорил.
        let said = self.early.follows.then(|| finished(text)).flatten();
        let unsaid = said.map(|f| f.rest.len());
        for index in 0..MAX_CLAUSES {
            let Some(parsed) = self.parser.parse(rest) else {
                break;
            };
            if self.about_document_text(&parsed.kind, rest) || self.by_guess(&parsed) {
                break;
            }
            let growing = parsed.tail.is_none() && kind == PartialKind::Growing;
            let action = parsed.kind;
            let confidence = parsed.confidence;
            let next = parsed.tail;
            let fingerprint = action.fingerprint();
            // Часть уже исполнена: то же самое пропускаем, другое не трогаем до финала.
            match self.early.get(index) {
                Some(done) if same_deed(&done.fingerprint, &fingerprint) => {
                    let Some(t) = next else { break };
                    rest = t;
                    continue;
                }
                Some(_) => break,
                None => {}
            }
            // Строго по порядку: часть, которую нельзя начать рано, держит все следующие.
            let whole = next.is_some_and(|next| unsaid.is_some_and(|rest| next.len() >= rest));
            if !allows_early(&action, whole) {
                break;
            }
            if growing {
                let confirmed =
                    self.early.seen_last.as_ref() == Some(&(index, fingerprint.clone()));
                if !confirmed || confidence < GROWING_MIN_CONFIDENCE {
                    seen_last = Some((index, fingerprint));
                    break;
                }
            }
            let req = ActionRequest {
                id: self.ids.action(),
                turn: self.ids.turn(),
                kind: action,
                origin,
            };
            let decision = self.decide(&req);
            if decision != PolicyDecision::Allow {
                break;
            }
            self.remember_looked(text);
            let outcome = self.exec.execute(&req, cancel);
            let detail = self.exec.take_detail();
            events.push(TurnEvent::Policy {
                action: req.id,
                decision,
            });
            events.push(TurnEvent::Outcome {
                action: req.id,
                outcome: outcome.clone(),
            });
            // Отменённое не храним: финальная фраза должна выполниться заново и честно.
            if matches!(outcome, ActionOutcome::Cancelled { .. }) {
                break;
            }
            self.early.executed.push(Executed {
                index,
                fingerprint,
                action: req.id,
                outcome,
                detail,
            });
            let Some(t) = next else { break };
            rest = t;
        }
        self.early.seen_last = seen_last;
        self.exec.end_task();
        events
    }

    /// Итог части для финальной фразы: взять исполненное по ходу речи или исполнить сейчас.
    ///
    /// Третье значение — оговорка, если на этом месте по ходу речи уже было исполнено
    /// другое действие.
    pub(crate) fn clause_outcome(
        &mut self,
        index: usize,
        req: &ActionRequest,
        cancel: &CancelToken,
        events: &mut Vec<TurnEvent>,
    ) -> ClauseOutcome {
        let fingerprint = req.kind.fingerprint();
        let earlier = match self.early.take(index) {
            Some(e) if same_deed(&e.fingerprint, &fingerprint) => {
                events.push(TurnEvent::EarlyReused { action: e.action });
                self.exec.resume_opened(req, &e.outcome);
                return ClauseOutcome {
                    action: e.action,
                    outcome: e.outcome,
                    detail: e.detail,
                    started: false,
                    correction: None,
                };
            }
            other => other,
        };
        let outcome = self.exec.execute(req, cancel);
        let correction = earlier.and_then(|e| {
            reply::early_note(e.fingerprint.kind(), &e.outcome, self.parser.catalog())
        });
        ClauseOutcome {
            action: req.id,
            outcome,
            detail: self.exec.take_detail(),
            started: true,
            correction,
        }
    }
}

/// Итог одной части в финальной фразе.
pub(crate) struct ClauseOutcome {
    pub(crate) action: ActionId,
    pub(crate) outcome: ActionOutcome,
    /// Подробность: найденные файлы, вспомненное, изложение страницы.
    pub(crate) detail: Option<Detail>,
    /// Исполнитель вызван сейчас (а не взят из исполненного раньше).
    pub(crate) started: bool,
    /// Что уже сделано раньше на этом месте другого: «Блокнот уже открыл».
    pub(crate) correction: Option<String>,
}
