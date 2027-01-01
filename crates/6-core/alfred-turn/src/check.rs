//! Самопроверка шага: «сделал — посмотрел — поправил».
//!
//! Шаг в окне, результат которого руки доказать не могут (клавиши ушли, кнопка нажата, вызов
//! ещё идёт), показывается мозгу снимком только этого окна. Мозг отвечает `ok` или одной строкой
//! поправки. Банки, пароли, почта, переписка и браузеры не снимаются ([`alfred_app_maps::may_capture`]);
//! без фразы хозяина (вне его задания) проверки нет.

use alfred_domain::{
    ActionId, ActionKind, ActionOutcome, CheckCode, Proof, Reversibility, WindowRef, command_risk,
};
use alfred_exec::CancelToken;

/// Поправок на один шаг плана, не больше.
pub(crate) const MAX_FIXES: u32 = 2;

/// Что увидели на снимке.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Looked {
    /// Всё на месте.
    Ok,
    /// Одна строка поправки на языке плана.
    Fix(String),
    /// Дело не закончено: просимого на экране нет. Внутри короткие слова взгляда, чего нет или что
    /// не так; пусто, если он не сказал. Только в ответ на [`StepCheck::check_task`].
    Missing(String),
    /// Проверить нельзя.
    Blind,
}

impl Looked {
    pub(crate) const fn code(&self) -> CheckCode {
        match self {
            Self::Ok => CheckCode::Ok,
            Self::Fix(_) => CheckCode::Fix,
            Self::Missing(_) => CheckCode::Missing,
            Self::Blind => CheckCode::Blind,
        }
    }
}

/// Недоказанные шаги одного окна, на которые ещё не смотрели: им хватает одного снимка на всех.
/// Шаг с риском лежит здесь один: на прежние уже посмотрели, а следующий ждёт взгляда на него.
#[derive(Default)]
pub(crate) struct Group {
    window: Option<WindowRef>,
    action: Option<ActionId>,
    steps: String,
    risky: bool,
}

impl Group {
    /// Окно накопленных шагов.
    pub(crate) const fn window(&self) -> Option<WindowRef> {
        self.window
    }

    /// Здесь шаг с риском: дальше только после взгляда на него.
    pub(crate) const fn is_risky(&self) -> bool {
        self.risky
    }

    /// Накоплены шаги другого окна.
    pub(crate) fn other_window(&self, window: WindowRef) -> bool {
        self.window.is_some_and(|w| w != window)
    }

    pub(crate) fn push(&mut self, window: WindowRef, action: ActionId, step: &str, risky: bool) {
        self.window = Some(window);
        self.action = Some(action);
        self.risky = risky;
        if !self.steps.is_empty() {
            self.steps.push('\n');
        }
        self.steps.push_str(step);
    }

    /// Забрать накопленное: окно, последнее действие и строки плана. `None` — пусто.
    pub(crate) fn take(&mut self) -> Option<(WindowRef, ActionId, String)> {
        let taken = std::mem::take(self);
        Some((taken.window?, taken.action?, taken.steps))
    }
}

/// Шаг с риском: необратимый, опасное слово в строке или кнопка подтверждения. Такой смотрится
/// до следующего шага, а всё перед ним — до него.
pub(crate) fn risky(kind: &ActionKind, line: &str) -> bool {
    // Слова за точкой называют место, а не команду («empty cell», «eraser tool»): как имя кнопки их
    // уже оценило само действие.
    let place = matches!(kind, ActionKind::Mouse { .. });
    kind.reversibility() != Reversibility::Reversible
        || !place && command_risk(line) != Reversibility::Reversible
        || matches!(
            kind,
            ActionKind::Press { .. } | ActionKind::MenuSelect { .. }
        ) && confirms(line)
}

/// Кто смотрит на окно: снимок и мозг живут снаружи движка.
pub trait StepCheck: Send {
    /// Скоро будет что проверять по заданию `task`: можно заранее поднять нужное, не задерживая
    /// план.
    fn begin(&mut self, _task: &str) {}

    /// Посмотреть на окно: `task` — фраза хозяина, `step` — исполненные строки плана (одна или
    /// несколько, по строке на шаг).
    fn check(&mut self, window: WindowRef, task: &str, step: &str, cancel: &CancelToken) -> Looked;

    /// Дело закончено: выполнена ли просьба `task` целиком, а не только шаги `steps`.
    fn check_task(
        &mut self,
        window: WindowRef,
        task: &str,
        steps: &str,
        cancel: &CancelToken,
    ) -> Looked {
        self.check(window, task, steps, cancel)
    }

    /// Похоже, дело кончено, и мозг скоро это скажет: начать взгляд на всё дело уже сейчас, не
    /// задерживая хода. Ответ отдаёт [`Self::check_task`], если спросили о том же, а окно с тех пор
    /// стоит; иначе он пропадает. О том же самом могут попросить ещё раз.
    fn look_ahead(&mut self, _window: WindowRef, _task: &str, _steps: &str) {}

    /// План закончен: забыть всё, что связано с его снимками.
    fn end(&mut self) {}

    /// Видел ли он хоть один снимок: чистого незачем менять на другого чистого.
    fn used(&self) -> bool {
        true
    }
}

/// Действие внутри окна впереди (без названной программы).
pub(crate) fn in_front_window(kind: &ActionKind) -> bool {
    matches!(
        kind,
        ActionKind::Press { app: None, .. }
            | ActionKind::MenuSelect { app: None, .. }
            | ActionKind::TypeText { .. }
            | ActionKind::EditText { .. }
            | ActionKind::SetValue { app: None, .. }
            | ActionKind::Toggle { app: None, .. }
            | ActionKind::Select { app: None, .. }
            | ActionKind::Expand { app: None, .. }
            | ActionKind::Scroll { app: None, .. }
            | ActionKind::Drag { app: None, .. }
            | ActionKind::Mouse { .. }
            | ActionKind::Key { .. }
    )
}

/// Окно шага, результат которого ничем не доказан; `None` — смотреть незачем.
pub(crate) fn unproven(kind: &ActionKind, outcome: &ActionOutcome) -> Option<WindowRef> {
    let in_window = matches!(
        kind,
        ActionKind::Press { .. }
            | ActionKind::MenuSelect { .. }
            | ActionKind::TypeText { .. }
            | ActionKind::SetValue { .. }
            | ActionKind::Toggle { .. }
            | ActionKind::Select { .. }
            | ActionKind::Expand { .. }
            | ActionKind::Scroll { .. }
    );
    match outcome {
        ActionOutcome::Done { evidence }
            if in_window
                && evidence.window != WindowRef::NONE
                && matches!(
                    evidence.proof,
                    Proof::Invoked | Proof::Dispatched | Proof::Typed | Proof::KeysSent
                ) =>
        {
            Some(evidence.window)
        }
        _ => None,
    }
}

/// Кнопки подтверждения: поправка со снимка не нажимает их никогда.
const CONFIRM: &[&str] = &[
    "да",
    "ок",
    "ok",
    "yes",
    "разрешить",
    "разрешаю",
    "allow",
    "удалить",
    "delete",
    "remove",
    "отправить",
    "send",
    "подтвердить",
    "confirm",
    "принять",
    "accept",
    "согласен",
    "agree",
    "продолжить",
    "continue",
    "опубликовать",
    "publish",
    "оплатить",
    "pay",
    "купить",
    "buy",
    "установить",
    "install",
    "заменить",
    "replace",
    "сбросить",
    "reset",
    "выйти",
    "enable",
    "включить содержимое",
];

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Все слова `what` идут подряд в одном из источников (фраза хозяина или исполненный шаг).
fn named(what: &str, sources: &[&str]) -> bool {
    let want = words(what);
    !want.is_empty()
        && sources
            .iter()
            .any(|s| words(s).windows(want.len()).any(|w| w == want.as_slice()))
}

fn confirms(label: &str) -> bool {
    CONFIRM.iter().any(|c| named(c, &[label]))
}

/// Поправка пришла после снимка, а на снимке мог быть чужой текст. Поэтому ей можно только
/// обратимое действие в этом же окне, и всё, что она называет (подпись, значение, печатаемое),
/// должно уже быть во фразе хозяина или в самом шаге: экран не добавляет своих слов. Кнопки
/// подтверждения не нажимаются вовсе. Дальше всё равно решает защита.
pub(crate) fn fixable(kind: &ActionKind, line: &str, task: &str, step: &str) -> bool {
    if kind.reversibility() != Reversibility::Reversible || !in_front_window(kind) {
        return false;
    }
    let Some((verb, rest)) = line.trim().split_once(char::is_whitespace) else {
        return false;
    };
    // Шагов может быть несколько: слова одной поправки не склеиваются из разных строк.
    let sources: Vec<&str> = std::iter::once(task).chain(step.lines()).collect();
    let label = |l: &str| !confirms(l) && l.split('>').all(|part| named(part, &sources));
    match verb.to_ascii_lowercase().as_str() {
        // Печатать можно и слова вроде «да»: это текст, а не кнопка.
        "type" => named(rest, &sources),
        "set" => rest
            .split_once(" = ")
            .is_some_and(|(field, value)| !confirms(field) && named(value, &sources)),
        "toggle" => rest
            .trim()
            .rsplit_once(char::is_whitespace)
            .is_some_and(|(what, _)| label(what)),
        "press" | "select" | "expand" | "collapse" => label(rest),
        _ => false,
    }
}
