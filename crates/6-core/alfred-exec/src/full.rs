//! «Полный доступ»: хозяин открыл всё сразу. Включает его только нажатие в красном окне, а перед
//! оплатой, отправкой и удалением навсегда на экране стоит красная строка: «стоп» успевает.
//!
//! После перезапуска режим выключен: в файле его нет, поэтому и включить его файлом нельзя.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use alfred_desktop::Desktop;
use alfred_domain::{
    ActionKind, ActionOutcome, ActionRequest, FailReason, Guard, Origin, Safety, Stand, WindowRef,
};

use crate::hands::cancelled_before;
use crate::{CancelToken, Clock, Executor, IntentLog};

/// Столько красная строка стоит до дела.
const HOLD: Duration = Duration::from_secs(3);
/// Столько ждём, пока она покажется.
const SHOWN: Duration = Duration::from_secs(1);
/// Шаг, с которым слушаем «стоп».
const STEP: Duration = Duration::from_millis(50);
/// Строку показать не вышло: столько после этого опасное спрашивает «да».
const DIM: Duration = Duration::from_mins(10);
/// Подпись кнопки или окна длиннее этого в строку не берётся.
const NAME: usize = 32;
/// Дела, перед которыми стоит строка.
const WARNED: [Guard; 3] = [Guard::Pay, Guard::Send, Guard::Delete];

const NOT_SHOWN: &str = "не смог показать красную строку, поэтому не сделал. Повторите просьбу, и я \
спрошу «да»";
const MOVED: &str = "пока стояла красная строка, окно сменилось, поэтому не сделал";
const OTHER_CHAT: &str = "пока стояла красная строка, в окне открылось другое, поэтому не сделал";
const WHOSE: &str = "не смог узнать, чей чат открыт, поэтому не отправил. Нажмите сами";
const BLIND: &str = "Не вижу, чей чат открыт и кому это уйдёт.";
const OWN_FILE: &str = "файл своей защиты я не правлю";
/// Отказы, которые хозяин слышит как есть.
pub(crate) const REASONS: [&str; 5] = [NOT_SHOWN, MOVED, OTHER_CHAT, WHOSE, OWN_FILE];

const TITLE: &str = "Полный доступ";
const TEXT: &str = "Я буду видеть всё, и банк с паролями. То, что я вижу, уходит в облако, к \
модели.\nПлатить, отправлять и удалять буду без вопроса.\nЕсли я ослышусь или меня обманет чужое \
письмо, деньги, сообщение или файл уже не вернуть.\nВыключить можно словами «верни защиту».";

/// Красная строка на экране. Уронили её: строка убрана.
pub trait Sign: Send {
    /// Видна ли она сейчас.
    fn shown(&self) -> bool;
}

/// Кто показывает хозяину красное: окно, строку, точку.
pub trait Alarm: Send + Sync {
    /// Поставить строку `text` и дождаться, что её видно, не дольше `within`. `hold`: сколько она
    /// простоит. `None`: показать негде.
    fn warn(&self, text: &str, hold: Duration, within: Duration) -> Option<Box<dyn Sign>>;
    /// Отметка у лица, пока режим включён.
    fn full_access(&self, on: bool);
    /// Красное окно. `true` приходит только от настоящего нажатия хозяина.
    fn ask_full(&self, title: &str, text: &str, yes: &str, no: &str) -> Receiver<bool>;
}

/// Что стало с просьбой включить режим.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FullAsked {
    /// Окно открыто, решает хозяин.
    Asked,
    /// Режим уже включён.
    Already,
    /// Показать красное негде, а без него режима нет.
    NoAlarm,
}

/// Режим и тот, кто показывает красное.
#[derive(Default)]
pub(crate) struct Full {
    alarm: Option<Arc<dyn Alarm>>,
    on: Arc<AtomicBool>,
    /// Окно открыто и ждёт ответа.
    asking: Arc<AtomicBool>,
    /// Последнее дело шло в чат, которого не узнать.
    blind: AtomicBool,
    /// До этого времени строке не верим и спрашиваем «да».
    dim: Mutex<Option<Duration>>,
}

impl<D: Desktop, C: Clock, L: IntentLog> Executor<D, C, L> {
    /// Подключить того, кто показывает красное. Без него полного доступа нет.
    #[must_use]
    pub fn with_alarm(mut self, alarm: Arc<dyn Alarm>) -> Self {
        self.full.alarm = Some(alarm);
        self
    }

    /// Включён ли полный доступ.
    pub fn has_full(&self) -> bool {
        self.full.on.load(Ordering::Acquire)
    }

    /// Открыть красное окно. Ответа не ждёт: режим включится сам, когда хозяин нажмёт.
    pub fn ask_full(&self) -> FullAsked {
        let Some(alarm) = &self.full.alarm else {
            return FullAsked::NoAlarm;
        };
        if self.has_full() {
            return FullAsked::Already;
        }
        if self.full.asking.swap(true, Ordering::AcqRel) {
            return FullAsked::Asked;
        }
        let pressed = alarm.ask_full(TITLE, TEXT, "Включить", "Оставить как есть");
        let (alarm, on) = (Arc::clone(alarm), Arc::clone(&self.full.on));
        let asking = Arc::clone(&self.full.asking);
        std::thread::spawn(move || {
            let yes = pressed.recv() == Ok(true);
            if yes && asking.load(Ordering::Acquire) {
                on.store(true, Ordering::Release);
                alarm.full_access(true);
            }
            asking.store(false, Ordering::Release);
        });
        FullAsked::Asked
    }

    /// Выключить режим и забыть открытое окно. `true`: он был включён.
    pub fn drop_full(&self) -> bool {
        self.full.asking.store(false, Ordering::Release);
        let was = self.full.on.swap(false, Ordering::AcqRel);
        if was && let Some(alarm) = &self.full.alarm {
            alarm.full_access(false);
        }
        was
    }

    /// Таблица, которая действует сейчас, если хозяин выбрал `chosen`.
    pub fn table(&self, chosen: Safety) -> Safety {
        if !self.has_full() {
            return chosen;
        }
        let stand = |g: Guard| {
            // Что рассказывать о хозяине модели, решает он сам: это не разрешение на дела.
            if g == Guard::About {
                chosen.of(g)
            } else if WARNED.contains(&g) && self.is_dim() {
                Stand::Ask
            } else {
                Stand::Own
            }
        };
        Guard::ALL
            .into_iter()
            .fold(chosen, |t, g| t.with(g, stand(g)))
    }

    /// Строки не видно: дела нет, а следующие спрашивают «да».
    fn unseen(&self) -> ActionOutcome {
        let until = self.clock.now() + DIM;
        *self.full.dim.lock().unwrap_or_else(PoisonError::into_inner) = Some(until);
        refuse(NOT_SHOWN)
    }

    /// Открыто ли красное окно.
    pub(crate) fn asks_full(&self) -> bool {
        self.full.asking.load(Ordering::Acquire)
    }

    fn is_dim(&self) -> bool {
        let dim = self.full.dim.lock().unwrap_or_else(PoisonError::into_inner);
        dim.is_some_and(|until| self.clock.now() < until)
    }

    /// Дело, перед которым нужна строка.
    fn warned(&self, kind: &ActionKind, front: Option<WindowRef>) -> Option<Guard> {
        let site = || front.is_some_and(|w| crate::tab_close::is_browser(&self.desktop, w));
        let chat = |w: WindowRef| {
            self.desktop
                .observe(w)
                .ok()
                .and_then(|s| crate::screen::app_guards(Some(s.app.as_str())))
                .is_some_and(|g| g == [Guard::Chats])
        };
        if matches!(kind, ActionKind::Key { key } if key.is_enter()) && front.is_some_and(chat) {
            return Some(Guard::Send);
        }
        if kind.deletes_part() && site() {
            return Some(Guard::Delete);
        }
        let guards = kind.guards();
        WARNED.into_iter().find(|g| guards.contains(g))
    }

    /// Не узнать, кому уйдёт это дело: при полном доступе о нём спрашивается «да», а не строка.
    pub fn sends_blind(&self, kind: &ActionKind) -> bool {
        let blind = self.has_full() && {
            let front = self.desktop.foreground().ok().flatten();
            self.warned(kind, front).is_some_and(|guard| {
                let target = crate::hands::resolve_window(self, kind.app())
                    .ok()
                    .or(front);
                target.is_some_and(|w| self.place_for(w, guard).unknown)
            })
        };
        self.full.blind.store(blind, Ordering::Relaxed);
        blind
    }

    /// Что сказать хозяину в вопросе о деле, о котором решили последним.
    pub fn blind_note(&self) -> Option<&'static str> {
        self.full.blind.load(Ordering::Relaxed).then_some(BLIND)
    }

    /// Показать строку и дать хозяину время сказать «стоп».
    pub(crate) fn warn_first(
        &self,
        req: &ActionRequest,
        cancel: &CancelToken,
    ) -> Result<(), ActionOutcome> {
        let front = self.desktop.foreground().ok().flatten();
        let title = front.and_then(|w| self.desktop.window_title(w).ok().flatten());
        if matches!(req.origin, Origin::Model { .. })
            && writes(&req.kind)
            && title
                .as_ref()
                .is_some_and(|t| t.to_lowercase().contains("safety.txt"))
        {
            return Err(refuse(OWN_FILE));
        }
        if !self.has_full() {
            return Ok(());
        }
        let Some(guard) = self.warned(&req.kind, front) else {
            return Ok(());
        };
        // Дело может идти и в окно не впереди: сверяется то окно, куда оно уйдёт.
        let target = crate::hands::resolve_window(self, req.kind.app())
            .ok()
            .or(front);
        let place = target.map(|w| self.place_for(w, guard));
        if place.as_ref().is_some_and(|p| p.unknown) {
            return Err(refuse(WHOSE));
        }
        let title = if target == front {
            title
        } else {
            target.and_then(|w| self.desktop.window_title(w).ok().flatten())
        };
        let chat = place.as_ref().and_then(|p| p.chat.as_deref());
        let line = line(guard, &req.kind, chat.or(title.as_deref()));
        let shown = self
            .full
            .alarm
            .as_ref()
            .and_then(|a| a.warn(&line, HOLD, SHOWN));
        let Some(shown) = shown else {
            return Err(self.unseen());
        };
        let until = self.clock.now() + HOLD;
        while self.clock.now() < until {
            // «Верни защиту» посреди ожидания то же, что «стоп».
            if cancel.is_cancelled() || !self.has_full() {
                return Err(cancelled_before());
            }
            self.clock.sleep(STEP);
        }
        if cancel.is_cancelled() {
            return Err(cancelled_before());
        }
        // Строку убрали или сменили раньше срока: хозяин мог её не прочесть.
        if !shown.shown() {
            return Err(self.unseen());
        }
        if self.desktop.foreground().ok().flatten() != front {
            return Err(refuse(MOVED));
        }
        if target.map(|w| self.place_for(w, guard)) != place {
            return Err(refuse(OTHER_CHAT));
        }
        Ok(())
    }
}

fn refuse(why: &str) -> ActionOutcome {
    ActionOutcome::Failed(FailReason::LaunchFailed {
        detail: why.to_owned(),
    })
}

/// Меняет ли дело что-то в окне впереди.
fn writes(kind: &ActionKind) -> bool {
    matches!(
        kind,
        ActionKind::TypeText { .. }
            | ActionKind::EditText { .. }
            | ActionKind::Key { .. }
            | ActionKind::Press { .. }
            | ActionKind::MenuSelect { .. }
            | ActionKind::SetValue { .. }
            | ActionKind::AppCommand { .. }
    )
}

/// «Сейчас отправлю: кнопка «Отправить», окно «Анна».» О «стоп» лицо пишет под ней само. Чисел с
/// экрана в строке нет: это бывает код или счёт.
fn line(guard: Guard, kind: &ActionKind, title: Option<&str>) -> String {
    let mut out = String::from(match guard {
        Guard::Pay => "Сейчас оплачу",
        Guard::Send => "Сейчас отправлю",
        _ => "Сейчас удалю навсегда",
    });
    let plain = |s: &str| {
        let s = s.trim();
        (!s.is_empty()
            && s.chars().count() <= NAME
            && !s.chars().any(|c| c.is_numeric() || c.is_control()))
        .then(|| s.to_owned())
    };
    let button = match kind {
        ActionKind::Press { target, .. } => plain(target.as_str()),
        ActionKind::ClickText { text } => plain(text.as_str()),
        _ => None,
    };
    let names = [
        button.map(|b| format!("кнопка «{b}»")),
        title.and_then(plain).map(|t| format!("окно «{t}»")),
    ];
    let names: Vec<String> = names.into_iter().flatten().collect();
    if !names.is_empty() {
        out.push_str(": ");
        out.push_str(&names.join(", "));
    }
    out.push('.');
    out
}
