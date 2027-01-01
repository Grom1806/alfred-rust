//! Состояние программы как набор фактов и действие как пара «глагол, довесок».
//!
//! Имён программ здесь нет: ключи фактов (`mode`, `dialog`, `sel`, `value@B2`) даёт наблюдатель
//! по карте окна, а летучее (часы, мигание курсора) он отбрасывает до модели.

use std::collections::BTreeMap;

/// Состояние: ключ факта и его значение. Отсутствующий факт равен пустой строке.
pub type State = BTreeMap<String, String>;

/// Действие: глагол (`click:cell`, `key:Enter`, `type`) и довесок (какая ячейка, какой текст).
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Action {
    /// Что делается, без довеска.
    pub verb: String,
    /// Над чем или что вводится; пусто, если довеска нет.
    pub arg: String,
}

impl Action {
    /// Действие с довеском.
    pub fn new(verb: &str, arg: &str) -> Self {
        Self {
            verb: verb.into(),
            arg: arg.into(),
        }
    }
}

/// Что изменилось: ключ и новое значение (пустое: факт пропал).
pub fn diff(before: &State, after: &State) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for (k, v) in after {
        if before.get(k) != Some(v) {
            out.insert(k.clone(), v.clone());
        }
    }
    for k in before.keys() {
        if !after.contains_key(k) {
            out.insert(k.clone(), String::new());
        }
    }
    out
}

/// Все ли факты `facts` верны в `state`.
pub fn holds(state: &State, facts: &State) -> bool {
    facts.iter().all(|(k, v)| state.get(k) == Some(v))
}

/// Набранный текст в журнал не идёт: у довеска видна только длина.
impl std::fmt::Debug for Action {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Action")
            .field("verb", &self.verb)
            .field("arg_len", &self.arg.chars().count())
            .finish()
    }
}

/// Ключи с `?` впереди говорят «такой факт не прочитан»: `?on@x` один факт, `?@x` все факты
/// элемента `x` (`on@x`, `selected@x`, `open@x`, `value@x`), `?@*` все состояния всех элементов. Ни метка, ни сам факт не идут ни в
/// правила, ни в сравнение «до и после». Отсутствие и «неизвестно» это разное.
pub fn clean(before: &State, after: &State) -> (State, State) {
    let mut keys: Vec<&str> = Vec::new();
    let mut elems: Vec<&str> = Vec::new();
    for k in before.keys().chain(after.keys()) {
        if let Some(e) = k.strip_prefix("?@") {
            elems.push(e);
        } else if let Some(k) = k.strip_prefix('?') {
            keys.push(k);
        }
    }
    let keep = |s: &State| -> State {
        s.iter()
            .filter(|(k, _)| {
                !k.starts_with('?')
                    && !keys.contains(&k.as_str())
                    && !k.split_once('@').is_some_and(|(base, t)| {
                        elems.contains(&t)
                            || (elems.contains(&"*")
                                && matches!(base, "on" | "selected" | "open" | "value"))
                    })
            })
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    };
    (keep(before), keep(after))
}
