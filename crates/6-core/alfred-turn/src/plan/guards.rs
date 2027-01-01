//! Охрана круга: шаги без сдвига, повтор того же шага, неясный исход.
//!
//! Приёмы взяты как идеи, без чужого кода, из двух открытых проектов с лицензиями Apache-2.0
//! и MIT: «три действия без сдвига экрана, пауза» и защита от повтора того же нажатия у
//! `DeskDive` (`src/control/gate.rs`), «неясный исход не повторяется, а сверяется со свежим
//! наблюдением» у NVIDIA NOCA. Здесь они сделаны под наш круг: наблюдение — это текст экрана,
//! который мозг получает в начале каждого круга ([`Rounds`](super::Rounds)).
//!
//! Охрана ничего не нажимает и ничего не читает с экрана сама: она сравнивает тексты экранов
//! (по отпечатку, без хранения слов) и итоги действий.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use alfred_domain::{ActionKind, ActionOutcome, AppId, Proof};

/// Сколько кругов подряд шаги делаются, а экран тот же, прежде чем дело остановят.
pub(crate) const STALL_ROUNDS: u8 = 3;

/// Что сказать, когда дело остановлено.
pub(crate) const NO_PROGRESS: &str = "Экран не меняется, шаги ничего не дают. Остановился.";

/// Итог шага в строке для мозга: тот же шаг в третий круг подряд при том же экране не повторяется.
pub(crate) const SAME_STEP: &str =
    "skipped: same step, the screen has not changed since last round";

/// Итог шага в строке для мозга: прошлый раз исход был неясен, а экран с тех пор сдвинулся.
pub(crate) const UNSURE_STEP: &str =
    "skipped: its outcome was unknown and the screen has changed since, check the screen first";

/// Строка шага, по которой сравнивают повторы: без регистра и лишних пробелов.
fn key(line: &str) -> Box<str> {
    line.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
        .into()
}

/// Отпечаток текста экрана; слова нигде не хранятся.
fn signature(text: &str) -> u64 {
    let mut h = DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

/// Двигает ли такой итог дело само по себе: видно только по экрану, поэтому «нажато, вызов
/// вернулся» и «горячая клавиша отправлена» не в счёт, а прочитанное, набранное и изменившееся
/// в счёт. Ненайденное, отказ и неясное не двигают.
fn moves(outcome: &ActionOutcome) -> bool {
    match outcome {
        ActionOutcome::Done { evidence } => !matches!(
            evidence.proof,
            Proof::Invoked | Proof::Dispatched | Proof::KeysSent
        ),
        _ => false,
    }
}

/// Шаги, где повтор при том же экране ничего не даёт; ввод и клавиши не годятся: их след на
/// экране в тексте мозга может не быть. Сигнал грубый (слова экрана, без цвета и рисунка), поэтому
/// охрана режет только повтор одного и того же шага и дело, где нового уже нет.
const fn by_name(kind: &ActionKind) -> bool {
    matches!(
        kind,
        ActionKind::Press { .. }
            | ActionKind::MenuSelect { .. }
            | ActionKind::Select { .. }
            | ActionKind::Expand { .. }
    )
}

/// Шаг, исход которого не удалось узнать.
#[derive(Debug)]
struct Unsure {
    line: Box<str>,
    /// Экран, при котором шаг был дан.
    sig: Option<u64>,
    /// Сменился ли экран к следующему кругу; `None` — круг ещё тот же, где шаг дан.
    changed: Option<bool>,
}

/// Что дали шаги этого круга.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Did {
    #[default]
    Nothing,
    /// Что-то делали.
    Tried,
    /// Хоть один шаг двигал дело.
    Moved,
}

/// Состояние охраны на одно дело.
#[derive(Debug, Default)]
pub(crate) struct Guards {
    /// Сколько знаков накопленного текста экранов уже учтено.
    seen_len: usize,
    /// Отпечаток экрана, который видел мозг в этом круге, и снимка, если он был.
    sig: Option<u64>,
    shot: Option<u64>,
    /// Экран тот же, что в прошлом круге.
    same: bool,
    did: Did,
    /// В этом круге мозг просил подождать программу: повтор того же шага значит «проверь ещё раз».
    waited: bool,
    /// Кругов подряд «делали, а экран тот же».
    idle: u8,
    /// Удавшиеся шаги этого круга, прошлого и позапрошлого.
    done: Vec<Box<str>>,
    prev: Vec<Box<str>>,
    prev2: Vec<Box<str>>,
    unsure: Option<Unsure>,
    /// Программа, которую мозг в этом деле открыл последней: дело делается в ней.
    place: Option<AppId>,
    /// Из какой программы мозг уносил дело в другую: повтор строки значит, что он уверен.
    strayed: Option<AppId>,
    /// После этого в ней уже что-то сделано: дело осталось бы половиной тут, половиной там.
    begun: bool,
}

/// Шаг руками в самом документе программы, а не взгляд и не выход окна вперёд.
const fn by_hand(kind: &ActionKind) -> bool {
    matches!(
        kind,
        ActionKind::TypeText { .. }
            | ActionKind::EditText { .. }
            | ActionKind::SetValue { .. }
            | ActionKind::Press { .. }
            | ActionKind::MenuSelect { .. }
            | ActionKind::Drag { .. }
            | ActionKind::ClickPoint { .. }
            | ActionKind::ClickNumber { .. }
            | ActionKind::Mouse { .. }
    )
}

impl Guards {
    /// Программа, в которой идёт дело.
    pub(crate) const fn place(&self) -> Option<&AppId> {
        self.place.as_ref()
    }

    /// Из какой программы дело уже уносили.
    pub(crate) const fn strayed(&self) -> Option<&AppId> {
        self.strayed.as_ref()
    }

    /// Сделано ли в той программе хоть что-то после отказа её покидать.
    pub(crate) const fn begun(&self) -> bool {
        self.begun
    }

    /// Дело уносят из `place`; дальше решает мозг.
    pub(crate) fn stray(&mut self, place: AppId) {
        self.strayed = Some(place);
    }

    /// Экран, с которого начался этот круг. `None`: мозг его не видел или ждал программу.
    pub(crate) fn screen(&self) -> Option<u64> {
        let shown = self.sig.filter(|_| !self.waited)?;
        let mut h = DefaultHasher::new();
        (shown, self.shot).hash(&mut h);
        Some(h.finish())
    }

    /// Шаги этого круга не оставили на экране `next` следа: имена и состояния те же, что до них.
    pub(crate) fn no_trace(&self, next: &str) -> bool {
        self.did != Did::Nothing
            && !self.waited
            && self.sig == Some(signature(next.trim_start_matches('\n')))
    }

    /// Шаги ничего не дали уже столько кругов подряд, что следующий ответ последний.
    pub(crate) fn stalls(&self, next: &str) -> bool {
        self.idle + 1 >= STALL_ROUNDS && self.did == Did::Tried && self.no_trace(next)
    }

    /// Стоит ли дело: в этом круге мозг может только сказать, чего не нашёл.
    pub(crate) const fn stalled(&self) -> bool {
        self.idle >= STALL_ROUNDS
    }

    /// Дописанное к `seen` помимо экрана новым экраном не считается.
    pub(crate) const fn read_up_to(&mut self, seen: usize) {
        self.seen_len = seen;
    }

    /// Мозг ждёт программу.
    pub(crate) const fn waits(&mut self) {
        self.waited = true;
    }

    /// Начало круга. `seen` это весь накопленный текст экранов дела: новый хвост это экран,
    /// который сейчас получает мозг, `shot` отпечаток снимка к нему. Истина, если дело пора
    /// остановить.
    pub(crate) fn begin(&mut self, seen: &str, shot: Option<u64>) -> bool {
        // Экраны дописываются через перевод строки; первый идёт без него.
        let tail = seen
            .get(self.seen_len..)
            .unwrap_or(seen)
            .trim_start_matches('\n');
        self.seen_len = seen.len();
        let sig = (!tail.trim().is_empty()).then(|| signature(tail));
        self.same = sig.is_some() && sig == self.sig;
        self.shot = shot;
        let waited = std::mem::take(&mut self.waited);
        if waited {
            self.done.clear();
        }
        match std::mem::take(&mut self.did) {
            Did::Nothing => {}
            Did::Tried if self.same && !waited => self.idle += 1,
            Did::Tried | Did::Moved => self.idle = 0,
        }
        self.sig = sig;
        self.prev2 = std::mem::replace(&mut self.prev, std::mem::take(&mut self.done));
        // Неясный шаг сверяется ровно один круг: потом он как любой другой.
        self.unsure = self.unsure.take().and_then(|mut u| {
            if u.changed.is_some() {
                return None;
            }
            u.changed = Some(sig != u.sig);
            Some(u)
        });
        self.stalled()
    }

    /// Итог исполненного шага.
    pub(crate) fn note(&mut self, kind: &ActionKind, line: &str, outcome: &ActionOutcome) {
        self.did = self.did.max(Did::Tried);
        if outcome.is_success()
            && let ActionKind::OpenApp { app } | ActionKind::FocusApp { app } = kind
        {
            self.place = Some(app.clone());
        }
        self.begun |= self.strayed.is_some() && outcome.is_success() && by_hand(kind);
        let mut moved = moves(outcome);
        if outcome.is_success() {
            let k = key(line);
            // Новый шаг двигает дело, даже когда слова на экране те же: меняется цвет, шрифт,
            // рисунок, а их в тексте экрана нет. Шаг, уже сделанный в прошлом круге, не двигает.
            moved |=
                !matches!(outcome, ActionOutcome::AlreadyDone { .. }) && !self.prev.contains(&k);
            self.done.push(k);
        }
        if moved {
            self.did = Did::Moved;
        }
        if matches!(outcome, ActionOutcome::Unknown) {
            self.unsure = Some(Unsure {
                line: key(line),
                sig: self.sig,
                changed: None,
            });
        }
    }

    /// Не исполнять ли шаг: что сказать мозгу в итогах, если нет.
    pub(crate) fn blocked(&mut self, kind: &ActionKind, line: &str) -> Option<&'static str> {
        let k = key(line);
        // Набор, с которого круг начинается, сверят руки: они прочтут поле и второй раз не наберут.
        let hands_check = matches!(kind, ActionKind::TypeText { .. }) && self.did == Did::Nothing;
        let why = if !hands_check
            && self
                .unsure
                .as_ref()
                .is_some_and(|u| u.changed == Some(true) && u.line == k)
        {
            UNSURE_STEP
        } else if self.same && by_name(kind) && self.prev.contains(&k) && self.prev2.contains(&k) {
            // Два раза подряд бывает нужно («увеличить шрифт», «Далее»), на третий раз это петля.
            SAME_STEP
        } else {
            return None;
        };
        // Пропущенный шаг тоже «делали, а сдвига нет».
        self.did = self.did.max(Did::Tried);
        Some(why)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alfred_domain::{AppId, Evidence, WindowRef, WindowState};

    fn app() -> AppId {
        AppId::new("notepad").unwrap_or_else(|| unreachable!("имя в тесте верное"))
    }

    fn done(proof: Proof) -> ActionOutcome {
        ActionOutcome::Done {
            evidence: Evidence {
                window: WindowRef::NONE,
                observed: WindowState::gone(app()),
                proof,
            },
        }
    }

    fn press() -> ActionKind {
        ActionKind::Press {
            app: None,
            target: alfred_domain::Target::new("Далее"),
        }
    }

    /// Прочитанное и набранное двигает дело и без смены экрана в тексте: останова нет.
    #[test]
    fn a_step_with_a_real_proof_is_progress() {
        let mut g = Guards::default();
        for _ in 0..4 {
            g.begin("экран", None);
            g.note(&press(), "type 1", &done(Proof::ValueRead));
        }
        assert!(!g.begin("экран", None));
    }

    /// Неясный исход: повтор запрещён, только если экран с тех пор сменился, и только на круг.
    #[test]
    fn an_unknown_step_is_repeated_only_when_the_screen_did_not_change() {
        let mut g = Guards::default();
        g.begin("экран один", None);
        g.note(&press(), "press Далее", &ActionOutcome::Unknown);
        g.begin("экран один\nэкран два", None);
        assert!(g.blocked(&press(), "press Далее").is_some());
        let mut g = Guards::default();
        g.begin("экран один", None);
        g.note(&press(), "press Далее", &ActionOutcome::Unknown);
        g.begin("экран один\nэкран один", None);
        assert!(g.blocked(&press(), "press Далее").is_none());
    }
}
