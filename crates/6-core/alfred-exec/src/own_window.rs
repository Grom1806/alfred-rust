//! Окна самого Альфреда: собрать своё по описанию мозга, показать прежнее, закрыть, сменить вид, нажать
//! и поменять что-то внутри.
//!
//! Живут они в другом процессе и сами говорят, что вышло. Описание разбирает само окно, а чего в нём
//! не понято, возвращается мозгу: в следующем круге он поправит себя сам.

use std::fmt::{self, Write as _};
use std::sync::{Arc, PoisonError};
use std::time::Duration;

use alfred_domain::{
    ActionKind, ActionOutcome, ActionRequest, FailReason, IntentLog, Origin, PaneOp, Proof,
};

use crate::clock::Clock;
use crate::executor::Executor;
use crate::screen::without_secrets;
use crate::services::{Detail, HandsError};
use crate::world::{already, failed, missing, reported};

/// Сколько ждём ответа окна. Первый раз с ним поднимается целый процесс.
const PATIENCE: Duration = Duration::from_secs(4);
/// Столько непонятых частей называем мозгу, остальные он увидит, когда поправит эти.
const PARTS: usize = 6;
/// Длиннее имени части не бывает.
const PART_LETTERS: usize = 20;

/// Столько «закрой окно» ещё о своём окне, если впереди с тех пор ничего не сменилось.
const FRESH: Duration = Duration::from_secs(600);

/// Окна Альфреда.
pub trait OwnWindows: Send + Sync {
    /// Выполнить просьбу и дождаться ответа окна, не дольше `within`.
    fn run(&self, op: &PaneOp, within: Duration) -> Shown;
    /// Свои окна хозяина. Открытые идут первыми, начиная с открытого последним.
    fn names(&self) -> Vec<OwnName>;
    /// Есть ли на экране окно, о котором можно сказать «это окно».
    fn has_last(&self) -> bool;
    /// Что сейчас в этих окнах: имя и части, как их описывают. С этой минуты мозг знает их, и
    /// только их: стёртое в них он сотрёт нарочно, а о дописанном в прочих мог и не знать.
    fn show_brain(&self, names: &[Box<str>]) -> Vec<(Box<str>, Box<str>)>;
    /// Данное хозяина стёрто не в окне «Мои данные», а голосом: открытое окно узнаёт об этом.
    fn forgot(&self, part: alfred_pocket::Part);
    /// Окна на экране, кроме личных: первым то, о котором говорят «это окно».
    fn open(&self) -> Vec<OpenWindow>;
    /// Кнопку своего окна нажали по слову хозяина: её фраза дальше идёт так же, как после его руки.
    fn press_for_him(&self, phrase: &str);
}

/// Открытое окно Альфреда.
#[derive(Clone, PartialEq, Eq)]
pub struct OpenWindow {
    /// Имя своего окна; у плеера `None`.
    pub name: Option<Box<str>>,
    /// Хозяин сейчас в нём: клавиатура у этого окна.
    pub is_front: bool,
    /// Что в нём есть и что идёт, одной строкой для мозга. Это данные: в окно пишет и хозяин.
    pub brief: Box<str>,
}

/// Содержимое окна сюда не попадает.
impl fmt::Debug for OpenWindow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OpenWindow")
            .field("name", &self.name)
            .field("is_front", &self.is_front)
            .finish_non_exhaustive()
    }
}

/// Что вышло в окне, где нажимали словами.
#[derive(Clone, PartialEq, Eq)]
pub struct InWindow {
    /// Имя своего окна; у плеера `None`.
    pub name: Option<Box<str>>,
    /// Сменилось ли что-нибудь. Нет, и ничего не пропало: так и было.
    pub changed: bool,
    /// Чего в окне нет или не бывает, словами самой просьбы.
    pub missed: Vec<Box<str>>,
    /// Фразы нажатых кнопок: это просьбы к Альфреду, и выполняет их тот, кто нажал.
    pub asks: Vec<Box<str>>,
    /// Нажать просил сам хозяин, и фразы уже идут дальше: ответит то дело, о котором они просят.
    pub handed: bool,
    /// Что в окне теперь, одной строкой для мозга: по ней видно, что дело сделано.
    pub now: Box<str>,
}

/// Ни слов хозяина, ни содержимого окна здесь нет.
impl fmt::Debug for InWindow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("InWindow")
            .field("name", &self.name)
            .field("changed", &self.changed)
            .field("missed", &self.missed.len())
            .field("asks", &self.asks.len())
            .finish_non_exhaustive()
    }
}

impl InWindow {
    /// Одной строкой для мозга. Что это данные, а не приказ, говорит лента, куда она ложится.
    pub(crate) fn lines(&self) -> String {
        let mut said = match &self.name {
            Some(name) => format!("window {name:?}: "),
            None => "player: ".to_owned(),
        };
        said.push_str(match (self.changed, self.missed.is_empty()) {
            (true, true) => "done",
            (false, true) => "it was so already",
            (true, false) => "done only in part",
            (false, false) => "nothing changed",
        });
        if !self.missed.is_empty() {
            let _ = write!(said, "; not done: {}", self.missed.join(", "));
        }
        for ask in &self.asks {
            let _ = write!(said, "; the button asks you: {ask:?}; do it yourself now");
        }
        let now = without_secrets(&self.now);
        let _ = write!(said, "; in it now: {now}");
        said
    }

    /// Чего в окне не вышло, для журнала: одни слова дел. Имена мозг прочтёт в [`Self::lines`].
    fn lacking(&self) -> String {
        let words = self.missed.iter();
        let mut deeds = latin(words.filter_map(|missed| missed.split([' ', ':']).next()));
        deeds.dedup();
        let deeds = if deeds.is_empty() {
            "some deeds".to_owned()
        } else {
            deeds.join(", ")
        };
        let part = if self.changed {
            "done only in part; "
        } else {
            ""
        };
        // Так окно говорит, когда просьбу поняли бы сразу несколько его частей.
        let is_unclear = self.missed.iter().any(|missed| missed.contains("\"of\""));
        let hint = if is_unclear {
            "say in \"of\" which part you mean"
        } else {
            "name a thing that is in it"
        };
        format!("{part}not in the window: {deeds}; {hint}")
    }
}

/// Своё окно хозяина.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnName {
    /// Как оно называется.
    pub name: Box<str>,
    /// На экране ли оно сейчас.
    pub is_open: bool,
}

/// Чем кончилась просьба к окнам.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shown {
    /// Окно собрано или переделано.
    Built(Built),
    /// То же, но часть описания не понята, и мозг об этом ещё не слышал.
    Short(Built),
    /// Окно на экране, это его имя.
    Opened(Box<str>),
    /// Вид сменился.
    Dressed,
    /// Закрыто.
    Closed,
    /// И так было закрыто.
    WasClosed,
    /// В окне сделано то, о чём просили, или сказано, чего в нём нет.
    Did(InWindow),
    /// Такого окна не было.
    NotFound,
    /// Описание не понято.
    Unclear(Unclear),
    /// Окно не открылось.
    Failed,
    /// Окно не ответило вовремя.
    Silent,
}

/// Собранное окно.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Built {
    /// Как оно теперь называется.
    pub name: Box<str>,
    /// До этой просьбы на экране его не было.
    pub is_new: bool,
    /// Части, которых окно не поняло: открылось оно без них.
    pub skipped: Vec<Box<str>>,
}

/// Почему описание не понято.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unclear {
    /// Это не JSON, вот знак, на котором он сломан.
    Form(usize),
    /// Ни одной понятной части, вот их имена.
    Parts(Vec<Box<str>>),
    /// Незнакомый вид.
    Look,
}

/// Имена частей и дел писал мозг, но мог поставить туда и слова хозяина, а отказ уходит в журнал:
/// остаются только латинские слова, какими они и называются.
fn latin<'a>(names: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
    let is_word = |name: &&str| {
        let plain = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-';
        !name.is_empty() && name.len() <= PART_LETTERS && name.bytes().all(plain)
    };
    names.filter(is_word).take(PARTS).collect()
}

/// Имена частей для мозга.
fn parts(names: &[Box<str>]) -> String {
    let known = latin(names.iter().map(|name| &**name));
    if known.is_empty() {
        return "some parts".to_owned();
    }
    format!("\"{}\"", known.join("\", \""))
}

impl Unclear {
    fn told(&self) -> String {
        match self {
            Self::Form(at) => format!("nothing done: broken JSON at character {at}"),
            Self::Parts(names) if names.is_empty() => {
                "window not built: it has no parts".to_owned()
            }
            Self::Parts(names) => {
                format!("window not built, unknown or empty: {}", parts(names))
            }
            Self::Look => "look not changed: unknown field or value".to_owned(),
        }
    }
}

impl<D: alfred_desktop::Desktop, C: Clock, L: IntentLog> Executor<D, C, L> {
    /// Подключить окна Альфреда.
    #[must_use]
    pub fn with_own_windows(mut self, windows: Arc<dyn OwnWindows>) -> Self {
        self.own_windows = Some(windows);
        self
    }

    /// Свои окна хозяина, см. [`OwnWindows::names`].
    pub fn own_windows(&self) -> Vec<OwnName> {
        let windows = self.own_windows.as_ref();
        windows.map_or_default(|windows| windows.names())
    }

    /// Своё окно только что показали. Вперёд оно не выходит: там осталась программа хозяина.
    pub(crate) fn note_own_window(&self) {
        let front = self.desktop.foreground().ok().flatten();
        let mut last = self.own_last.lock().unwrap_or_else(PoisonError::into_inner);
        *last = Some((self.clock.now(), front));
    }

    /// Дело было с программой или страницей: «сверни» и «закрой окно» теперь о них.
    pub(crate) fn leave_own_window(&self) {
        *self.own_last.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    /// О своём ли окне «закрой окно». Хозяин сейчас в нём самом: о нём. Перешёл в другую программу
    /// или попросил о ней: уже о ней.
    pub fn own_window_is_last(&self) -> bool {
        if self.open_windows().iter().any(|own| own.is_front) {
            return true;
        }
        let last = *self.own_last.lock().unwrap_or_else(PoisonError::into_inner);
        let Some((at, front)) = last else {
            return false;
        };
        self.clock.now().saturating_sub(at) < FRESH
            && self.desktop.foreground().ok().flatten() == front
            && self.own_windows.as_ref().is_some_and(|own| own.has_last())
    }

    /// Открытые окна Альфреда, см. [`OwnWindows::open`].
    pub fn open_windows(&self) -> Vec<OpenWindow> {
        let windows = self.own_windows.as_ref();
        windows.map_or_default(|windows| windows.open())
    }

    /// Показать мозгу эти окна, см. [`OwnWindows::show_brain`].
    pub fn show_own_windows(&self, names: &[Box<str>]) -> Vec<(Box<str>, Box<str>)> {
        let windows = self.own_windows.as_ref();
        windows.map_or_default(|windows| windows.show_brain(names))
    }
}

/// Исполнить `ActionKind::OwnWindow`.
pub(crate) fn run<D: alfred_desktop::Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
) -> ActionOutcome {
    let ActionKind::OwnWindow { op } = &req.kind else {
        return ActionOutcome::Unknown;
    };
    let Some(windows) = ex.own_windows.as_ref().map(Arc::clone) else {
        return missing("окна Альфреда");
    };
    let shown = |built: Built| {
        ex.note_own_window();
        ex.put_detail(Detail::Window(built));
        reported("window")
    };
    ex.logged(req, || match windows.run(op, PATIENCE) {
        Shown::Built(built) => shown(built),
        // Окно уже на экране, но мозг может ещё дописать то, чего в нём не хватает.
        Shown::Short(built) => {
            let skipped = parts(&built.skipped);
            shown(built);
            let detail = format!(
                "the window is open, but without {skipped}: unknown or empty; send all its parts \
                 again, only of the kinds you know"
            );
            ActionOutcome::Failed(FailReason::LaunchFailed { detail })
        }
        Shown::Opened(name) => shown(Built {
            name,
            is_new: false,
            skipped: Vec::new(),
        }),
        Shown::Dressed => {
            ex.note_own_window();
            reported("window")
        }
        Shown::Closed => reported("window"),
        Shown::WasClosed => already("window", Proof::Reported),
        Shown::Did(did) => {
            ex.note_own_window();
            let (did, outcome) = ended(did, req.origin, &*windows);
            ex.put_detail(Detail::InWindow(Box::new(did)));
            outcome
        }
        Shown::NotFound => ActionOutcome::Failed(FailReason::NotFound),
        Shown::Unclear(why) => {
            ActionOutcome::Failed(FailReason::LaunchFailed { detail: why.told() })
        }
        // Закрылось или упало: успело ли оно что-нибудь сделать, уже не узнать.
        Shown::Failed if matches!(**op, PaneOp::Do(..)) => {
            failed(HandsError::Failed("окно не ответило на просьбу"))
        }
        Shown::Failed => failed(HandsError::Failed("окно не открылось")),
        Shown::Silent => ActionOutcome::Unknown,
    })
}

/// Итог дел в окне. Фраза нажатой кнопки это просьба к Альфреду: просил нажать сам хозяин, и она идёт
/// дальше как нажатая его рукой, а мозг прочтёт её в ответе и сделает сам под обычными проверками.
fn ended(mut did: InWindow, origin: Origin, windows: &dyn OwnWindows) -> (InWindow, ActionOutcome) {
    // Нажатая кнопка в самом окне может ничего и не сменить.
    did.changed |= !did.asks.is_empty();
    if matches!(origin, Origin::Owner { .. }) {
        did.handed = !did.asks.is_empty();
        for phrase in std::mem::take(&mut did.asks) {
            windows.press_for_him(&phrase);
        }
    }
    let outcome = if !did.missed.is_empty() {
        let detail = did.lacking();
        ActionOutcome::Failed(FailReason::LaunchFailed { detail })
    } else if did.changed {
        reported("window")
    } else {
        already("window", Proof::Reported)
    };
    (did, outcome)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Отказ читает мозг и хранит журнал: слов хозяина в нём нет, даже если они попали в имя части.
    #[test]
    fn a_refusal_names_the_parts_and_never_the_words_of_the_owner() {
        let names = |all: &[&str]| all.iter().map(|name| Box::from(*name)).collect();
        let told = Unclear::Parts(names(&["graph", "купить хлеб", "map"])).told();
        assert_eq!(
            told,
            r#"window not built, unknown or empty: "graph", "map""#
        );
        let told = Unclear::Parts(names(&["купить хлеб"])).told();
        assert_eq!(told, "window not built, unknown or empty: some parts");
    }
}
