//! Модель программы: по глаголу правила и «пустые места» (когда действие ничего не делает).

use crate::fact::{Action, State, clean, diff, holds};
use crate::rule::Rule;
use std::collections::HashMap;

const KEEP: usize = 12;
/// Пределы роста: шумное окно не должно раздуть модель и память.
const MAX_RULES: usize = 24;
const MAX_NULLS: usize = 8;
const MAX_OPS: usize = 512;

/// Всё, что известно об одном глаголе.
#[derive(Debug, Default, Clone)]
struct Op {
    rules: Vec<Rule>,
    /// Состояния, где действие что-то сделало: опора для поиска виновника «ничего».
    wins: Vec<State>,
    /// Группы «ничего не вышло»: факты, общие для случаев и отличные от удачных.
    nulls: Vec<State>,
}

/// Предсказание.
#[derive(Clone, PartialEq, Eq)]
pub struct Guess {
    /// Каким будет состояние.
    pub state: State,
    /// Была ли опора на подтверждённый опыт (не догадка по чужому случаю).
    pub sure: bool,
    /// Подошло ли условие какого-то правила (а не взято чужое по догадке).
    pub fits: bool,
    /// Выучено ли именно для этого вопроса программы (если вопрос открыт). Ответ на вопрос,
    /// выученный на другом, не годится: «Да» на «Сохранить?» не то же, что «Да» на «Удалить?».
    pub pinned: bool,
}

impl std::fmt::Debug for Guess {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Guess")
            .field("facts", &self.state.len())
            .field("sure", &self.sure)
            .field("fits", &self.fits)
            .field("pinned", &self.pinned)
            .finish()
    }
}

/// Итог сверки.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Seen {
    /// Глагола не знали: предсказать было нечем.
    Unknown,
    /// Предсказание совпало.
    Hit,
    /// Не совпало: модель исправлена, это новое знание.
    Surprise,
}

/// Модель программы. В `Debug` только размеры: значения полей и подписи окна в журнал не идут.
#[derive(Default, Clone)]
pub struct Model {
    ops: HashMap<String, Op>,
}

impl std::fmt::Debug for Model {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let rules: usize = self.ops.values().map(|o| o.rules.len()).sum();
        f.debug_struct("Model")
            .field("ops", &self.ops.len())
            .field("rules", &rules)
            .finish()
    }
}

/// Вопрос с пустой подписью или с отметкой «не знаю» (`?`) не опознан: ответ на него не выучить.
fn known_dialog(d: &str) -> bool {
    !d.is_empty() && !d.starts_with('?') && !d.starts_with('|')
}

pub(crate) fn dialog_of(state: &State) -> Option<&str> {
    state
        .get("dialog")
        .map(String::as_str)
        .filter(|d| *d != "none")
}

impl Model {
    /// Известен ли глагол.
    pub fn knows(&self, verb: &str) -> bool {
        self.ops.contains_key(verb)
    }

    /// Насколько мало опыта по действию (меньше значит интереснее пробовать).
    pub fn doubt(&self, state: &State, a: &Action) -> u32 {
        self.ops.get(&a.verb).map_or(0, |op| {
            if op.nulls.iter().any(|c| !c.is_empty() && holds(state, c)) {
                return 99;
            }
            op.rules
                .iter()
                .filter(|r| r.applies(state))
                .map(|r| r.n)
                .max()
                .unwrap_or(0)
        })
    }

    /// Что будет, если сделать `a` в `state`. `None`: глагол не знаем.
    pub fn predict(&self, state: &State, a: &Action) -> Option<Guess> {
        let op = self.ops.get(&a.verb)?;
        if op.nulls.iter().any(|c| !c.is_empty() && holds(state, c)) {
            // «Ничего не вышло» в вопросе программы не опора: такое нажатие там не делаем.
            return Some(Guess {
                state: state.clone(),
                sure: true,
                fits: true,
                pinned: dialog_of(state).is_none(),
            });
        }
        let best = op
            .rules
            .iter()
            .filter(|r| r.applies(state))
            .max_by_key(|r| (r.pre.len(), r.n));
        if let Some(r) = best {
            return Some(Guess {
                state: r.apply(state, a),
                sure: r.n >= 2,
                fits: true,
                pinned: dialog_of(state)
                    .is_none_or(|d| known_dialog(d) && r.pre.get("dialog").is_some_and(|p| p == d)),
            });
        }
        // Условие ещё подробнее, чем нужно: берём самое близкое правило (≥ 3/4 условия), но это
        // лишь надежда (`sure = false`), внутри вопроса программы она не годится.
        let near = op
            .rules
            .iter()
            .map(|r| (r.agreement(state), r))
            .filter(|(g, _)| *g >= 0.75)
            .max_by(|x, y| x.0.total_cmp(&y.0).then(x.1.n.cmp(&y.1.n)))
            .map(|(_, r)| r);
        if let Some(r) = near {
            return Some(Guess {
                state: r.apply(state, a),
                sure: false,
                fits: true,
                pinned: false,
            });
        }
        op.rules.iter().max_by_key(|r| r.n).map(|r| Guess {
            state: r.apply(state, a),
            sure: false,
            fits: false,
            pinned: false,
        })
    }

    /// Сверить итог с предсказанием и поправить модель. Звать только с честно прочитанными
    /// «до» и «после»: непрочитанное окно и отказ действия сюда не попадают.
    pub fn observe(&mut self, before: &State, a: &Action, after: &State) -> Seen {
        let (before, after) = &clean(before, after);
        let verdict = match self.predict(before, a) {
            None => Seen::Unknown,
            Some(g) if g.state == *after => Seen::Hit,
            Some(_) => Seen::Surprise,
        };
        if !self.ops.contains_key(&a.verb) && self.ops.len() >= MAX_OPS {
            return verdict;
        }
        let d = diff(before, after);
        let op = self.ops.entry(a.verb.clone()).or_default();
        if d.is_empty() {
            let blame: State = before
                .iter()
                .filter(|(k, v)| {
                    op.wins.is_empty() || op.wins.iter().any(|w| w.get(*k) != Some(*v))
                })
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            if blame.is_empty() {
                return verdict;
            }
            let full = op.nulls.len() >= MAX_NULLS;
            let merged = op.nulls.iter_mut().find_map(|c| {
                let both: State = c
                    .iter()
                    .filter(|(k, v)| blame.get(*k) == Some(*v))
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
                if both.is_empty() {
                    None
                } else {
                    Some((c, both))
                }
            });
            match merged {
                Some((c, both)) => *c = both,
                None if !full => op.nulls.push(blame),
                None => {}
            }
        } else {
            if op.wins.len() == KEEP {
                op.wins.remove(0);
            }
            op.wins.push(before.clone());
            op.nulls.retain(|c| !holds(before, c));
            if let Some(r) = op.rules.iter_mut().find(|r| r.fits(before, after, a, &d)) {
                r.absorb(before, after, a, &d);
            } else {
                if op.rules.len() >= MAX_RULES
                    && let Some(i) = op
                        .rules
                        .iter()
                        .enumerate()
                        .min_by_key(|(_, r)| r.n)
                        .map(|(i, _)| i)
                {
                    op.rules.swap_remove(i);
                }
                op.rules.push(Rule::first(before, after, a, &d));
            }
        }
        verdict
    }
}
