//! Правило: «в таком состоянии действие даёт такие изменения».
//!
//! Условие это пересечение состояний, где правило сработало: лишние факты отпадают сами. Каждое
//! изменение хранит все объяснения, которые пока не опровергнуты (то же число, довесок действия,
//! копия другого факта), и со второго случая остаётся верное.

use crate::fact::{Action, State, holds};
use std::collections::BTreeMap;

/// Откуда взялось новое значение факта.
#[derive(Clone, PartialEq, Eq)]
pub enum Val {
    /// Довесок действия (ввели «5»: факт стал «5»).
    Arg,
    /// Копия другого факта до действия (ввод закрепил буфер в ячейке).
    From(String),
    /// Всегда одно и то же.
    Const(String),
}

/// Условное правило одного глагола.
#[derive(Clone)]
pub struct Rule {
    /// Факты, верные во всех случаях, когда правило сработало.
    pub pre: State,
    /// Изменения: шаблон ключа (`value@{sel}`) и ещё живые объяснения значения.
    pub eff: BTreeMap<String, Vec<Val>>,
    /// Сколько раз подтверждено.
    pub n: u32,
}

/// Кто держит имя поля: факт, чьё значение (`{V:ключ}`), хвост значения после двоеточия
/// (`{C:ключ}`, `focus=Edit:a1`) или суффикс ключа выбранного (`{K:selected}`, `selected@a1=yes`).
fn holder(tail: &str, key: &str, st: &State) -> Option<String> {
    for (k, v) in st {
        if k == key {
            continue;
        }
        if v == tail {
            return Some(format!("{{V:{k}}}"));
        }
        if v.rsplit_once(':').is_some_and(|(_, t)| t == tail) {
            return Some(format!("{{C:{k}}}"));
        }
        if v == "yes"
            && let Some((p, t)) = k.split_once('@')
            && t == tail
        {
            return Some(format!("{{K:{p}}}"));
        }
    }
    None
}

/// Ключ вида `value@B2` становится `value@{V:sel}`, если в состоянии есть держатель имени `B2`.
pub fn template(key: &str, before: &State, after: &State) -> String {
    if let Some((base, tail)) = key.split_once('@')
        && !tail.is_empty()
    {
        for st in [before, after] {
            if let Some(h) = holder(tail, key, st) {
                return format!("{base}@{h}");
            }
        }
    }
    key.to_string()
}

/// Подставить имя из состояния. `None`: держателя нет или их несколько (тогда правило молчит).
fn resolve(tkey: &str, before: &State) -> Option<String> {
    let Some((base, rest)) = tkey.split_once("@{") else {
        return Some(tkey.to_string());
    };
    let (kind, k) = rest.strip_suffix('}')?.split_once(':')?;
    let name = match kind {
        "V" => before.get(k)?.clone(),
        "C" => before.get(k)?.rsplit_once(':')?.1.to_string(),
        "K" => {
            let mut it = before.iter().filter(|(kk, v)| {
                v.as_str() == "yes" && kk.strip_prefix(k).is_some_and(|r| r.starts_with('@'))
            });
            let (kk, _) = it.next()?;
            if it.next().is_some() {
                return None;
            }
            kk[k.len() + 1..].to_string()
        }
        _ => return None,
    };
    Some(format!("{base}@{name}"))
}

fn explain(key: &str, new: &str, before: &State, action: &Action) -> Vec<Val> {
    let mut v = Vec::new();
    if !new.is_empty() && action.arg == new {
        v.push(Val::Arg);
    }
    if !new.is_empty() {
        for (k, b) in before {
            if b == new && k != key {
                v.push(Val::From(k.clone()));
            }
        }
    }
    v.push(Val::Const(new.to_string()));
    v
}

impl Rule {
    /// Правило из одного наблюдения.
    pub fn first(
        before: &State,
        after: &State,
        action: &Action,
        d: &BTreeMap<String, String>,
    ) -> Self {
        let eff = d
            .iter()
            .map(|(k, v)| (template(k, before, after), explain(k, v, before, action)))
            .collect();
        Self {
            pre: before.clone(),
            eff,
            n: 1,
        }
    }

    /// Тот же ли это набор изменений и не противоречат ли объяснения.
    pub fn fits(
        &self,
        before: &State,
        after: &State,
        action: &Action,
        d: &BTreeMap<String, String>,
    ) -> bool {
        d.len() == self.eff.len()
            && d.iter().all(|(k, v)| {
                self.eff
                    .get(&template(k, before, after))
                    .is_some_and(|have| {
                        explain(k, v, before, action)
                            .iter()
                            .any(|e| have.contains(e))
                    })
            })
    }

    /// Вобрать ещё одно наблюдение.
    pub fn absorb(
        &mut self,
        before: &State,
        after: &State,
        action: &Action,
        d: &BTreeMap<String, String>,
    ) {
        self.pre.retain(|k, v| before.get(k) == Some(v));
        for (k, v) in d {
            let now = explain(k, v, before, action);
            if let Some(have) = self.eff.get_mut(&template(k, before, after)) {
                have.retain(|e| now.contains(e));
            }
        }
        self.n += 1;
    }

    /// Применить к состоянию: лучшее из живых объяснений на каждый факт.
    pub fn apply(&self, before: &State, action: &Action) -> State {
        let mut out = before.clone();
        for (tk, vals) in &self.eff {
            let Some(key) = resolve(tk, before) else {
                continue;
            };
            let new = match vals.first() {
                Some(Val::Arg) => action.arg.clone(),
                Some(Val::From(k)) => before.get(k).cloned().unwrap_or_default(),
                Some(Val::Const(c)) => c.clone(),
                None => continue,
            };
            if new.is_empty() {
                out.remove(&key);
            } else {
                out.insert(key, new);
            }
        }
        out
    }

    /// Какая доля условия верна в состоянии (для правил из одного-двух случаев условие ещё
    /// слишком подробное: оно перечисляет всё, что было вокруг).
    #[allow(clippy::cast_precision_loss)]
    pub fn agreement(&self, state: &State) -> f32 {
        if self.pre.is_empty() {
            return 1.0;
        }
        self.pre
            .iter()
            .filter(|(k, v)| state.get(*k) == Some(*v))
            .count() as f32
            / self.pre.len() as f32
    }

    /// Подходит ли условие к состоянию.
    pub fn applies(&self, state: &State) -> bool {
        holds(state, &self.pre)
    }
}

/// Текст из окна в журнал не попадает: у значения видна только длина.
impl std::fmt::Debug for Val {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Arg => f.write_str("Arg"),
            Self::From(_) => f.write_str("From(..)"),
            Self::Const(c) => write!(f, "Const(len {})", c.chars().count()),
        }
    }
}

/// То же для правила: только размеры.
impl std::fmt::Debug for Rule {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Rule")
            .field("pre", &self.pre.len())
            .field("eff", &self.eff.len())
            .field("n", &self.n)
            .finish()
    }
}
