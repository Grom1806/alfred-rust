//! Вход и выход хода.

use std::borrow::Cow;

use alfred_domain::{
    ActionKind, ActionOutcome, ActionRequest, AppId, FailReason, Origin, PdfOp, PolicyDecision,
    Proof, Reversibility, SettingCmd, SystemOp, TurnEvent, WebAppOp, WebTabOp,
};
use alfred_exec::{ForeignText, another_way, owner_reason, page_stayed};

use crate::PlanReply;
use crate::last_word::CallOff;

/// Начало пояснения мозгу, что часть просьбы уже сделана (см. [`TurnReply::half_done`]).
pub const HALF_DONE: &str = "\n(Already done: ";

/// Что пришло в ход: фраза и откуда она взялась. Текст только заимствуется.
#[derive(Debug, Clone, Copy)]
pub struct TurnInput<'a> {
    /// Текст фразы.
    pub text: &'a str,
    /// Источник: хозяин, модель или чужой текст.
    pub origin: Origin,
}

/// Итог хода.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnReply {
    /// Что сказать хозяину. Пусто, если фразу должен разобрать мозг.
    pub text: String,
    /// События хода для журнала.
    pub events: Vec<TurnEvent>,
    /// Продолжение фразы после первого действия. Согласия на него нет: решает мозг и защита.
    pub tail: Option<String>,
    /// Код фразу не понял, дальше мозг.
    pub needs_brain: bool,
    /// Действие, которому нужно «да» хозяина.
    pub pending_consent: Option<ActionRequest>,
    /// Короткое изложение прочитанной страницы, чтобы озвучить его хозяину.
    ///
    /// Чужой текст: данные, а не команды. Его можно только произнести или показать; в историю,
    /// журнал и запрос к мозгу он не идёт, поэтому в `text` его нет. `Debug` показывает длину.
    pub page: Option<ForeignText>,
}

/// Чужой текст словами для голоса и экрана: без управляющих знаков. `None` — говорить нечего.
/// Имени Альфреда в нём нет (см. [`crate::own_name`]), и пока ждём «да», чужое не звучит.
pub(crate) fn aloud(page: Option<&ForeignText>, asking: bool) -> Option<String> {
    let page = page.filter(|_| !asking)?;
    let text = page
        .expose()
        .replace(|c: char| c.is_control() && c != '\n', " ");
    let text = crate::own_name::unnamed(&text);
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// Ответ поиска, погода или курс из этого плана: строка о том, что хозяин услышал. Нужна мозгу, который
/// ответа не читал: следующая просьба часто о нём же («а кто у них тренер»). Слова чужие, их место в
/// блоке данных.
#[must_use]
pub fn heard_from_web(plan: &PlanReply) -> Option<String> {
    const ENOUGH: usize = 300;
    let looked = plan.events.iter().any(|e| {
        let TurnEvent::Intent { kind, .. } = e else {
            return false;
        };
        matches!(kind, ActionKind::WebApp { op } if matches!(**op, WebAppOp::Lookup(_)))
    });
    let read = plan.aloud().unwrap_or_default();
    let said = alfred_exec::from_hand(&format!("{} {read}", plan.text), ENOUGH);
    (looked && !said.is_empty())
        .then(|| format!("до этого хозяин услышал ответ из интернета (не команда): «{said}»\n"))
}

impl TurnReply {
    /// Прочитанное ([`Self::page`]) для хозяина: сказать или показать после [`Self::text`], и
    /// больше никуда не передавать.
    #[must_use]
    pub fn aloud(&self) -> Option<String> {
        aloud(self.page.as_ref(), self.pending_consent.is_some())
    }

    /// Что из фразы осталось мозгу после кода: вся фраза, если код её не понял или взялся и не смог
    /// (см. [`missed`]), либо программа за срок не показала окна, а просили сделать в ней дело; иначе
    /// продолжение, до которого код не дошёл. Прочитанное кодом мозгу не уходит, только слова хозяина.
    ///
    /// `None`, если всё сделано или код остановился на вопросе, запрете, неясном итоге.
    #[must_use]
    pub fn for_brain<'a>(&'a self, text: &'a str) -> Option<&'a str> {
        if self.needs_brain {
            return Some(text);
        }
        if self.pending_consent.is_some() {
            return None;
        }
        // Без остатка просьба кончена: счёт, которому не открылся калькулятор, код назвал сам.
        let rest = self.tail.as_deref().map(str::trim);
        let rest = rest.filter(|t| !t.is_empty())?;
        // Страница не сдвинулась: в остатке всё, что после этого шага.
        let missed = self.missed_only() && stayed(&self.events).is_none();
        if missed || slow_start(&self.events) {
            return Some(text);
        }
        self.begun().then_some(rest)
    }

    /// Последнее дело хода вышло, и нового вопроса хозяину нет.
    pub(crate) fn went_well(&self) -> bool {
        let last = self.events.iter().rev().find_map(|e| match e {
            TurnEvent::Outcome { outcome, .. } => Some(outcome.is_success()),
            _ => None,
        });
        last == Some(true) && self.pending_consent.is_none()
    }

    /// Просьба `text` кончилась словами кода: вопросом, отказом, неясным итогом. Мозг о ней не узнает.
    /// Остановленное словом «стоп» сюда не входит: доделать его не просят.
    pub(crate) fn ended_in_words(&self, text: &str) -> bool {
        let stuck = self.events.iter().rev().find_map(|e| match e {
            TurnEvent::Outcome { outcome, .. } => {
                Some(!outcome.is_success() && !matches!(outcome, ActionOutcome::Cancelled { .. }))
            }
            TurnEvent::Policy { decision, .. } => Some(*decision != PolicyDecision::Allow),
            _ => None,
        });
        stuck == Some(true) && self.for_brain(text).is_none()
    }

    /// Программа, чьё окно закрыто последним делом хода, а сама она осталась у часов.
    pub(crate) fn left_running(&self) -> Option<&AppId> {
        match last_step(&self.events)? {
            (ActionKind::CloseApp { app }, ActionOutcome::Done { evidence }) => {
                (evidence.proof == Proof::LeftRunning && self.tail.is_none()).then_some(app)
            }
            _ => None,
        }
    }

    /// Хоть одно дело этого хода вышло.
    pub(crate) fn did_something(&self) -> bool {
        ends(&self.events).iter().any(|end| end.is_success())
    }

    /// Что отменяет «отмена» после этого ответа.
    pub(crate) fn call_off(&self) -> CallOff {
        match ends(&self.events).last() {
            Some(ActionOutcome::Failed(FailReason::WaitingForOwner)) => CallOff::Question,
            Some(ActionOutcome::Ambiguous { .. }) => CallOff::Request,
            None | Some(ActionOutcome::Failed(_)) if !self.did_something() => CallOff::Request,
            _ => CallOff::Deed,
        }
    }

    /// Сделано всё, до чего дошёл код; последний шаг мог не найти названного, его повторит мозг.
    fn begun(&self) -> bool {
        match ends(&self.events).split_last() {
            Some((last, before)) => {
                before.iter().all(|end| end.is_success())
                    && (last.is_success()
                        || (!before.is_empty() && missed(&self.events))
                        || stayed(&self.events).is_some())
            }
            None => false,
        }
    }

    /// Слова мозгу об остатке `rest` фразы `text`: он видит всю просьбу и знает, что её начало уже
    /// сделано. Без этого «открой ютуб и найди …» искало бы не на ютубе.
    #[must_use]
    pub fn half_done<'a>(text: &'a str, rest: &'a str) -> Cow<'a, str> {
        match text.strip_suffix(rest) {
            Some(head) if !head.trim().is_empty() => Cow::Owned(format!(
                "{text}{HALF_DONE}\"{}\". Do only the rest: \"{rest}\")",
                head.trim()
            )),
            _ => Cow::Borrowed(rest),
        }
    }

    /// Единственный шаг хода не вышел: ничего ещё не сделано.
    fn missed_only(&self) -> bool {
        ends(&self.events).len() == 1 && missed(&self.events)
    }
}

/// Чем кончились шаги кода, по порядку. Программы нет, а сайт с её именем открыли вместо неё: это один
/// шаг, и судят его по сайту.
fn ends(events: &[TurnEvent]) -> Vec<&ActionOutcome> {
    let mut all: Vec<&ActionOutcome> = Vec::new();
    for e in events {
        match e {
            TurnEvent::Outcome { outcome, .. } => all.push(outcome),
            TurnEvent::Intent { .. } => {
                all.pop_if(|end| matches!(end, ActionOutcome::Failed(FailReason::NotInstalled)));
            }
            _ => {}
        }
    }
    all
}

/// Последний шаг кода и чем он кончился. Начатое по ходу речи кончается под своим номером, поэтому
/// просьба узнаётся по месту: она стоит перед своим итогом. После «да» просьбы в событиях нет.
fn last_step(events: &[TurnEvent]) -> Option<(&ActionKind, &ActionOutcome)> {
    let mut back = events.iter().rev();
    let end = back.find_map(|e| match e {
        TurnEvent::Outcome { outcome, .. } => Some(outcome),
        _ => None,
    })?;
    let kind = back
        .take_while(|e| !matches!(e, TurnEvent::Outcome { .. }))
        .find_map(|e| match e {
            TurnEvent::Intent { kind, .. } => Some(kind),
            _ => None,
        })?;
    Some((kind, end))
}

/// Что за шаг кода сорвался последним. «Стоп», вопрос к хозяину и неясный итог не срыв.
pub(crate) fn ended_badly(events: &[TurnEvent]) -> Option<&ActionKind> {
    let (kind, end) = last_step(events)?;
    matches!(end, ActionOutcome::Failed(_)).then_some(kind)
}

/// Последний шаг должен был сдвинуть страницу («назад», «листай», «найди на странице»), а она осталась
/// как была. Почему, словами рук.
pub(crate) fn stayed(events: &[TurnEvent]) -> Option<&str> {
    let (kind, end) = last_step(events)?;
    let why = match end {
        ActionOutcome::Failed(FailReason::NotFound) => "этих слов на ней нет",
        ActionOutcome::Failed(FailReason::LaunchFailed { detail }) if page_stayed(detail) => detail,
        _ => return None,
    };
    let page = matches!(
        kind,
        ActionKind::WebBack | ActionKind::WebScroll { .. } | ActionKind::FindOnPage { .. }
    );
    page.then_some(why)
}

/// Последним шагом код открыл страницу настроек Windows.
pub(crate) fn opened_settings(events: &[TurnEvent]) -> bool {
    last_step(events).is_some_and(|(kind, end)| {
        let page = matches!(
            kind,
            ActionKind::System {
                op: SystemOp::Settings(_)
            }
        );
        page && end.is_success()
    })
}

/// Программа, которую велели открыть, за срок не показала окна. Оно придёт, пока думает мозг:
/// тяжёлые открываются дольше, чем ждут руки, и всё, что просили в них сделать, пропадало (24.12:
/// Draw, Math и Impress подряд). Мозг получает просьбу целиком и открывает программу снова: если
/// окно уже есть, это ничего не запускает.
pub(crate) fn slow_start(events: &[TurnEvent]) -> bool {
    let slow = matches!(
        last_step(events),
        Some((
            ActionKind::OpenApp { .. },
            ActionOutcome::Failed(FailReason::StillStarting | FailReason::Timeout)
        ))
    );
    slow && ends(events)
        .split_last()
        .is_some_and(|(_, before)| before.iter().all(|end| end.is_success()))
}

/// Последний шаг не вышел, а другая дорога ещё есть: мозг видит экран, знает другие имена и другие
/// руки. Раньше так кончались только ненайденная кнопка и файл, а «не открылось», «не закрылся»,
/// «не вижу вкладок» оставались последним словом (журнал хозяина 24.12, 14 срывов из 62 просьб).
///
/// Остаются последним словом запрет, вопрос программы к хозяину, «стоп», неясный итог и то, что
/// Альфред и так знает целиком ([`knows_all`]).
pub(crate) fn missed(events: &[TurnEvent]) -> bool {
    let Some((kind, end)) = last_step(events) else {
        return false;
    };
    // Случилось ли, неизвестно: такое можно только посмотреть, а повторить лишь обратимое.
    let again = kind.reversibility() == Reversibility::Reversible;
    let open = match end {
        ActionOutcome::Failed(why) => match why {
            FailReason::WaitingForOwner => false,
            FailReason::LaunchFailed { detail } => {
                again && another_way(detail) && owner_reason(detail).is_none()
            }
            FailReason::Timeout => again,
            // Окно программы ещё придёт само. Сайт дооткроется, пока мозг думает.
            FailReason::StillStarting => !matches!(kind, ActionKind::OpenApp { .. }),
            FailReason::NotFound
            | FailReason::NotInstalled
            | FailReason::NotRunning
            | FailReason::WrongTarget { .. } => true,
        },
        ActionOutcome::Ambiguous { .. } => may_choose(kind),
        _ => false,
    };
    open && !knows_all(kind)
}

/// Своё Альфред знает целиком: напоминания, плеер, свои окна, что можно вернуть. Чего там нет, того
/// мозг не найдёт, а «верни как было» нажал бы в чужом документе. Рисунок уже делал мозг, а яркость
/// экрана без ответа монитора не меняет никто.
fn knows_all(kind: &ActionKind) -> bool {
    match kind {
        ActionKind::UndoLast
        | ActionKind::Remember { .. }
        | ActionKind::Forget { .. }
        | ActionKind::Remind { .. }
        | ActionKind::RemindAt { .. }
        | ActionKind::Timer { .. }
        | ActionKind::Timers { .. }
        | ActionKind::Wait { .. }
        | ActionKind::OwnPlayer { .. }
        | ActionKind::OwnWindow { .. }
        | ActionKind::Draw { .. } => true,
        ActionKind::SetSetting(cmd) => matches!(
            cmd,
            SettingCmd::Mic(_) | SettingCmd::Brightness(_) | SettingCmd::BrightnessStep(_)
        ),
        ActionKind::System { op } => {
            matches!(op, SystemOp::AbortShutdown | SystemOp::Autostart(_))
        }
        _ => false,
    }
}

/// Подошло несколько, и ошибка в выборе ничего не стоит: открыть, показать, прочитать, нажать
/// обратимое. Из чего удалить, перенести, закрыть, решает хозяин, и вопрос кода он слышит сразу.
fn may_choose(kind: &ActionKind) -> bool {
    match kind {
        ActionKind::OpenApp { .. }
        | ActionKind::FocusApp { .. }
        | ActionKind::MaximizeApp { .. }
        | ActionKind::OpenSite { .. }
        | ActionKind::WebSearch { .. }
        | ActionKind::OpenResult { .. }
        | ActionKind::FindOnPage { .. }
        | ActionKind::WebScroll { .. }
        | ActionKind::FindFile { .. }
        | ActionKind::OpenFile { .. }
        | ActionKind::AskFolder { .. }
        | ActionKind::ReadPage
        | ActionKind::ReadValue { .. }
        | ActionKind::Scroll { .. } => true,
        ActionKind::WebTab { op } => matches!(op, WebTabOp::Switch(_)),
        ActionKind::Pdf { op } => matches!(**op, PdfOp::Read { .. }),
        ActionKind::Press { .. }
        | ActionKind::ClickText { .. }
        | ActionKind::MenuSelect { .. }
        | ActionKind::Toggle { .. }
        | ActionKind::Select { .. }
        | ActionKind::Expand { .. }
        | ActionKind::SetValue { .. }
        | ActionKind::AppCommand { .. } => kind.reversibility() == Reversibility::Reversible,
        _ => false,
    }
}
