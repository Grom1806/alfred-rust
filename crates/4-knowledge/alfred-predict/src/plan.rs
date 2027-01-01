//! План без мозга: поиск в ширину по уверенным предсказаниям модели.

use crate::fact::{Action, State, holds};
use crate::model::{Model, dialog_of};
use std::collections::{HashSet, VecDeque};

/// Кратчайшая цепочка (номера в `cands`), после которой верны факты цели. Идёт только по
/// шагам, где подошло условие правила; внутри вопроса программы ещё и подтверждённому
/// (`sure`): догадка по чужому случаю в план не попадает. `None`: по модели не дойти.
/// Предел `cap` состояний держит цену недостижимой цели в миллисекундах.
pub fn plan(
    model: &Model,
    start: &State,
    goal: &State,
    cands: &[Action],
    depth: usize,
    cap: usize,
) -> Option<Vec<usize>> {
    if holds(start, goal) {
        return Some(Vec::new());
    }
    let mut seen: HashSet<State> = HashSet::new();
    seen.insert(start.clone());
    let mut q: VecDeque<(State, Vec<usize>)> = VecDeque::new();
    q.push_back((start.clone(), Vec::new()));
    while let Some((st, path)) = q.pop_front() {
        if path.len() >= depth || seen.len() > cap {
            continue;
        }
        for (i, a) in cands.iter().enumerate() {
            let Some(g) = model
                .predict(&st, a)
                .filter(|g| g.fits && (g.sure || dialog_of(&st).is_none()))
            else {
                continue;
            };
            if g.state == st || !seen.insert(g.state.clone()) {
                continue;
            }
            let mut p = path.clone();
            p.push(i);
            if holds(&g.state, goal) {
                return Some(p);
            }
            q.push_back((g.state, p));
        }
    }
    None
}
