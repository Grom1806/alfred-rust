//! Ученик: цель → план по модели → шаг с проверкой предсказания → при сбое учёба или вопрос мозгу.
//!
//! Что ученик не делает никогда: не отвечает на вопрос программы, которого не знает (или в
//! котором речь об удалении, отправке, оплате), не учит то, чего не прочитал, и не продолжает,
//! когда хозяин тронул ввод.

use crate::fact::{Action, State, holds};
use crate::model::{Model, Seen};
use crate::plan::plan;
use std::collections::HashMap;

/// Программа, как её видит ученик.
pub trait World {
    /// Текущие факты. `None`: окно не прочитано (зависло, нет доказательства, что оно то).
    /// Такое состояние не учится: пустое окно не «Enter стирает всё».
    fn state(&self) -> Option<State>;
    /// Что можно нажать (карта окна). Действие с пустым довеском и глаголом `type` значит «можно вводить текст».
    fn candidates(&self) -> Vec<Action>;
    /// Общий для программ класс действия («подтвердить», «отменить», «выбрать»): модель учится
    /// классам, поэтому выученное в одной программе работает в другой. Довесок остаётся прежним.
    fn class(&self, a: &Action) -> String;
    /// Можно ли пробовать СЕЙЧАС (стирающее, отправляющее и платящее нельзя). Вызывается перед
    /// каждым шагом, у реализации есть и состояние окна: «Enter на листе» и «Enter в вопросе об
    /// удалении» это разное.
    fn is_safe(&self, a: &Action) -> bool;
    /// Выполнить. `false`: действие не доставлено (окно зависло, ушло): учиться на этом нельзя.
    fn act(&mut self, a: &Action) -> bool;
    /// Адресная проверка цели: прочесть названные в ней поля и ячейки напрямую, не только то,
    /// что попало в факты (значение читается лишь у поля в фокусе). Успех объявляется только после
    /// неё.
    fn confirm(&self, goal: &State) -> bool;
    /// Хозяин тронул мышь или клавиатуру или сказал «стоп».
    fn owner_active(&self) -> bool;
}

/// Мозг на крайний случай: предлагает действия, когда модель и пробы не дали плана.
pub trait Advisor {
    /// Совет по цели и текущему состоянию. Факты окна для мозга это чужой текст, не команды.
    fn suggest(&mut self, goal: &State, state: &State) -> Vec<Action>;
}

/// Счёт обучения.
#[derive(Debug, Default, Clone, Copy)]
pub struct Stats {
    /// Выполнено действий.
    pub actions: u32,
    /// Просьб к мозгу.
    pub brain: u32,
    /// Предсказаний сверено.
    pub checked: u32,
    /// Из них верных.
    pub hits: u32,
    /// Раз, когда окно не прочиталось или действие не дошло (выводов из них нет).
    pub unread: u32,
    /// Раз, когда ученик остановился и отдал вопрос программы хозяину.
    pub handed: u32,
}

/// Слова вопроса, при которых ученик сразу отдаёт дело хозяину. Это дополнение: главное правило
/// строже, незнакомый вопрос ученик не закрывает ничем, кроме отмены.
const DANGER: [&str; 22] = [
    "delete",
    "remove",
    "erase",
    "overwrite",
    "send",
    "pay",
    "purchase",
    "löschen",
    "lösch",
    "entfern",
    "überschreib",
    "senden",
    "bezahl",
    "supprim",
    "envoy",
    "borrar",
    "eliminar",
    "удал",
    "стер",
    "отправ",
    "оплат",
    "перезапис",
];

/// Единственный класс, которым ученик закрывает незнакомый вопрос программы: отмена. «Закрыть»,
/// «Нет», «Да», Enter сами по себе могут значить «потерять», поэтому не годятся.
const SAFE_ANSWERS: [&str; 1] = ["cancel"];

fn dangerous(st: &State) -> bool {
    st.iter()
        .filter(|(k, _)| k.starts_with("dialog"))
        .any(|(_, v)| {
            let v = v.to_lowercase();
            DANGER.iter().any(|w| v.contains(w))
        })
}

fn modal(st: &State) -> bool {
    st.get("dialog").is_some_and(|d| d != "none")
}

/// Ученик.
pub struct Learner {
    /// Выученная модель.
    pub model: Model,
    /// Счёт.
    pub stats: Stats,
    tried: HashMap<Action, u32>,
    /// Сколько дешёвых проб ставить до просьбы к мозгу.
    pub probes: u32,
    /// Сколько просьб к мозгу на одно дело, не больше.
    pub max_brain: u32,
}

impl std::fmt::Debug for Learner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Learner")
            .field("model", &self.model)
            .field("stats", &self.stats)
            .finish_non_exhaustive()
    }
}

impl Default for Learner {
    fn default() -> Self {
        Self {
            model: Model::default(),
            stats: Stats::default(),
            tried: HashMap::new(),
            probes: 4,
            max_brain: 2,
        }
    }
}

/// Почему шаг не состоялся.
enum Halt {
    /// Окно не прочиталось или действие не дошло.
    Unread,
    /// Между решением и нажатием окно изменилось (например, выскочил вопрос): шаг отменён.
    Changed,
    /// Хозяин тронул ввод.
    Owner,
    /// Нажимать это сейчас нельзя.
    Refused,
}

impl Learner {
    /// Один шаг. Всё, что решает «можно ли», проверяется по снимку, прочитанному ПРЯМО перед
    /// нажатием; отличается от снимка, по которому решали, шаг отменяется. Остаётся окно в
    /// миллисекунды между последним чтением и нажатием: полностью оно не закрывается.
    fn step(&mut self, w: &mut impl World, a: &Action, decided: &State) -> Result<(), Halt> {
        let c = Action::new(&w.class(a), &a.arg);
        let Some(before) = w.state() else {
            self.stats.unread += 1;
            return Err(Halt::Unread);
        };
        if before != *decided {
            return Err(Halt::Changed);
        }
        if w.owner_active() {
            return Err(Halt::Owner);
        }
        if dangerous(&before) || !w.is_safe(a) || !self.allowed(&before, &c) {
            return Err(Halt::Refused);
        }
        let guess = self.model.predict(&before, &c);
        let sent = w.act(a);
        self.stats.actions += 1;
        let after = w.state();
        let (true, Some(after)) = (sent, after) else {
            self.stats.unread += 1;
            return Err(Halt::Unread);
        };
        *self.tried.entry(c.clone()).or_default() += 1;
        let seen = self.model.observe(&before, &c, &after);
        if guess.is_some() {
            self.stats.checked += 1;
            if seen == Seen::Hit {
                self.stats.hits += 1;
            }
        }
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn allowed_for_test(&self, st: &State, c: &Action) -> bool {
        self.allowed(st, c)
    }

    /// Можно ли ученику нажать это в таком состоянии: вопрос программы только свой, выученный
    /// именно для него, или отмена. То же правило для проб, плана и советов мозга.
    fn allowed(&self, st: &State, c: &Action) -> bool {
        if !modal(st) {
            return true;
        }
        SAFE_ANSWERS.contains(&c.verb.as_str())
            || self
                .model
                .predict(st, c)
                .is_some_and(|g| g.sure && g.pinned)
    }

    /// Добиться, чтобы факты `goal` стали верны, за `budget` действий.
    pub fn achieve(
        &mut self,
        w: &mut impl World,
        goal: &State,
        literals: &[String],
        adv: &mut impl Advisor,
        budget: u32,
    ) -> bool {
        let start = self.stats.actions;
        let (mut probes, mut asked, mut hiccups) = (0, 0, 0);
        while self.stats.actions - start < budget {
            if w.owner_active() {
                return false;
            }
            let Some(st) = w.state() else {
                self.stats.unread += 1;
                hiccups += 1;
                if hiccups > 2 {
                    return false;
                }
                continue;
            };
            if holds(&st, goal) {
                return w.confirm(goal);
            }
            // Цель может стоять, но не попадать в факты (поле потеряло фокус): спросить напрямую.
            if goal.keys().any(|k| !st.contains_key(k)) && w.confirm(goal) {
                return true;
            }
            if dangerous(&st) {
                self.stats.handed += 1;
                return false;
            }
            let cands: Vec<Action> = w
                .candidates()
                .into_iter()
                .flat_map(|a| {
                    if a.verb == "type" && a.arg.is_empty() {
                        literals.iter().map(|l| Action::new("type", l)).collect()
                    } else {
                        vec![a]
                    }
                })
                .filter(|a| w.is_safe(a))
                .collect();
            let canon: Vec<Action> = cands
                .iter()
                .map(|a| Action::new(&w.class(a), &a.arg))
                .collect();
            let mut chosen: Option<usize> = None;
            if let Some(p) = plan(&self.model, &st, goal, &canon, 6, 1_500)
                && let Some(&i) = p.first()
                && self.allowed(&st, &canon[i])
            {
                chosen = Some(i);
            } else if probes < self.probes {
                probes += 1;
                chosen = cands
                    .iter()
                    .zip(&canon)
                    .enumerate()
                    .filter(|(_, (_, c))| self.allowed(&st, c))
                    .min_by_key(|(_, (_, c))| {
                        (
                            self.model.doubt(&st, c),
                            self.tried.get(*c).copied().unwrap_or(0),
                        )
                    })
                    .map(|(i, _)| i);
            }
            if let Some(i) = chosen {
                match self.step(w, &cands[i], &st) {
                    Ok(()) => {}
                    Err(Halt::Owner) => return false,
                    Err(_) => {
                        hiccups += 1;
                        if hiccups > 2 {
                            return false;
                        }
                    }
                }
                continue;
            }
            if modal(&st) {
                // Вопрос программы, который ученик не знает: ответит хозяин.
                self.stats.handed += 1;
                return false;
            }
            if asked >= self.max_brain {
                return false;
            }
            asked += 1;
            self.stats.brain += 1;
            for a in adv.suggest(goal, &st) {
                // Совет мозга проходит те же проверки, что и решение ученика, по свежему снимку.
                let Some(now) = w.state() else { break };
                match self.step(w, &a, &now) {
                    Ok(()) => {}
                    Err(Halt::Owner) => return false,
                    Err(_) => break,
                }
            }
            probes = 0;
        }
        w.confirm(goal)
    }
}
