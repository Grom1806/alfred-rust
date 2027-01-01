//! Набор сразу после нажатия. Диалог («Сохранить как») приходит не в тот же миг, а нажатие уже
//! вернулось: текст, посланный сразу, лёг бы в документ за диалогом. Поэтому перед набором ждём,
//! пока в окне что-нибудь переменится после нажатия. Не дождались: нажатие окна не меняет
//! («Жирный», «Вставить строку»), и место ввода прежнее.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use alfred_desktop::{Desktop, InputAt, SWITCHED_OFF, UiRole};
use alfred_domain::{ActionKind, ActionOutcome, FailReason, PlanKey, Proof, WindowRef};

use crate::app_cmd::{Look, look};
use crate::input_home::{self, Home};
use crate::screen::clean;
use crate::tab_close::is_browser;
use crate::ui_ops::busy;
use crate::{CancelToken, Clock, Executor, IntentLog};

/// Столько после нажатия ждём перемены.
const WAIT: Duration = Duration::from_millis(500);
/// Столько, пока окно занято: оно как раз и строит диалог.
const BUSY_WAIT: Duration = Duration::from_secs(2);

/// Столько после нажатия ждёт снимок: меню и диалог приходят быстрее.
const SHOT_WAIT: Duration = Duration::from_millis(300);
/// Столько после нажатия на странице ждёт новый экран: меню и окошко сайт часто сперва докачивает.
const PAGE_WAIT: Duration = Duration::from_millis(900);
/// Длиннее имя нажатой кнопки мозгу не нужно.
const NAME_MAX: usize = 60;
/// Отказ нажать, когда поверх окна открыто другое окно программы и отвечать надо ему.
pub const COVERED: &str = "поверх открыто другое окно программы, смотреть надо на него";

/// Последнее нажатие, действие которого ещё не видно.
#[derive(Debug, Clone)]
struct Last {
    window: WindowRef,
    /// Что было видно до него.
    before: Look,
    /// Когда нажато.
    at: Duration,
    /// Нажата клавиша, а не кнопка.
    key: bool,
    /// Сама кнопка обещает окно (см. [`asks_more`]).
    promised: bool,
    /// Окна не дождались, и набор уже отказан.
    refused: bool,
}

/// Память о последнем нажатии.
#[derive(Debug, Default)]
pub(crate) struct Pressed {
    last: Mutex<Option<Last>>,
    /// Обещала ли окно кнопка, которую нажимает текущий шаг.
    promised: AtomicBool,
    /// Что было с вводом перед набором, для строки в текстовом режиме.
    input: Mutex<Option<(InputAt, Home)>>,
    /// Имя кнопки, нажатой последним шагом.
    name: Mutex<Option<Box<str>>>,
}

/// Многоточие в конце имени («Сохранить как…») по правилам Windows значит, что команда сначала
/// спросит что-то ещё, то есть откроет окно.
fn asks_more(name: &str) -> bool {
    name.trim_end().ends_with('…') || name.trim_end().ends_with("...")
}

/// Может ли клавиша открыть окно или поле, в которое потом пишут: поиск, печать, своё сочетание
/// программы. После остальных место ввода прежнее, и ждать нечего.
fn opens(key: PlanKey) -> bool {
    matches!(key.as_str(), "ctrl+f" | "ctrl+p")
        || (key.is_own() && key.is_shortcut() && !alfred_app_maps::deletes(key.as_str()))
}

/// Показало ли окно что-то новое. Занятая программа не отвечает, где ввод, а нажатая кнопка берёт
/// его себе: ни то ни другое ещё не новое окно.
fn moved(before: &Look, now: &Look) -> bool {
    let focus = now.0.as_ref().is_some_and(|f| {
        before.0.as_ref() != Some(f) && !matches!(f.role, UiRole::Button | UiRole::MenuItem)
    });
    focus || (&now.1, &now.2, &now.3) != (&before.1, &before.2, &before.3)
}

/// То же на странице браузера: нажатая ссылка или кнопка берёт ввод себе сразу, а сама страница
/// меняется позже.
fn page_moved(before: &Look, now: &Look) -> bool {
    let field = now.0.as_ref().is_some_and(|f| {
        before.0.as_ref() != Some(f) && matches!(f.role, UiRole::Edit | UiRole::ComboBox)
    });
    field || (&now.1, &now.2, &now.3) != (&before.1, &before.2, &before.3)
}

impl<D: Desktop, C: Clock, L: IntentLog> Executor<D, C, L> {
    /// Перед экраном следующего круга: ссылка и меню на странице срабатывают не сразу, и мозг видел
    /// бы страницу до нажатия. Окна программ ждут набор и снимок. Ответ: с какого времени
    /// открывается сайт, если его открыл свой шаг, см. [`Self::let_site_open`].
    pub(crate) fn let_page_show(&self) -> Option<Duration> {
        let site = self.let_site_open();
        let last = self.pressed.lock().clone();
        let Some((last, hands)) = last.zip(self.hands.as_deref()) else {
            return site;
        };
        if !is_browser(&self.desktop, last.window) {
            return site;
        }
        while self.clock.now().saturating_sub(last.at) < PAGE_WAIT
            && !page_moved(&last.before, &look(self, hands, last.window))
        {
            self.clock.sleep(self.cfg.poll_every);
        }
        site
    }

    /// Перед набором и клавишей: дать прошлому нажатию показать своё окно.
    /// Кнопка обещала окно, а его всё нет: печатать нельзя, текст лёг бы в прежнее.
    pub(crate) fn await_press(
        &self,
        kind: &ActionKind,
        cancel: &CancelToken,
    ) -> Result<(), ActionOutcome> {
        let typing = matches!(
            kind,
            ActionKind::TypeText { .. } | ActionKind::EditText { .. }
        );
        // После отказа клавишам (Escape, отмена) путь открыт, набору нет.
        let last = self.pressed.lock().take_if(|l| typing || !l.refused);
        let Some((mut last, hands)) = last
            .filter(|l| typing || matches!(kind, ActionKind::Key { .. }) && !l.key)
            .zip(self.hands.as_deref())
        else {
            return Ok(());
        };
        while !cancel.is_cancelled() && !moved(&last.before, &look(self, hands, last.window)) {
            let passed = self.clock.now().saturating_sub(last.at);
            if last.promised && passed >= BUSY_WAIT {
                // И сразу повторённый набор лёг бы туда же: до другого нажатия или нового дела нельзя.
                last.refused = true;
                *self.pressed.lock() = Some(last);
                let detail = "окно после нажатия не открылось".to_owned();
                return Err(ActionOutcome::Failed(FailReason::LaunchFailed { detail }));
            }
            let longer = last.promised || busy(&self.desktop, last.window);
            if passed >= BUSY_WAIT || passed >= WAIT && !longer {
                break;
            }
            self.clock.sleep(self.cfg.poll_every);
        }
        if !typing {
            input_home::before_key(self, hands, last.window);
        }
        Ok(())
    }

    /// Стоял ли ввод перед набором не в тексте и вернулся ли он туда. Без имён: только вид места.
    pub fn input_story(&self) -> Option<String> {
        let (at, home) = self.pressed.input().take()?;
        Some(format!("ввод: {at:?}, {home:?}"))
    }

    /// Перед снимком: дать последнему нажатию показать своё меню или диалог. Память о нём остаётся.
    pub fn let_show(&self, cancel: &CancelToken) {
        let last = self.pressed.lock().clone();
        let Some((last, hands)) = last.zip(self.hands.as_deref()) else {
            return;
        };
        while self.clock.now().saturating_sub(last.at) < SHOT_WAIT
            && !cancel.is_cancelled()
            && !moved(&last.before, &look(self, hands, last.window))
        {
            self.clock.sleep(self.cfg.poll_every);
        }
    }

    /// Видно ли уже, что сделало последнее нажатие.
    pub(crate) fn press_showed(&self) -> bool {
        let last = self.pressed.lock().clone();
        last.zip(self.hands.as_deref())
            .is_some_and(|(l, hands)| moved(&l.before, &look(self, hands, l.window)))
    }

    /// Выключенная кнопка под диалогом это не провал: программа ждёт ответа в нём.
    pub(crate) fn why_off(&self, outcome: ActionOutcome) -> ActionOutcome {
        let off = matches!(&outcome, ActionOutcome::Failed(FailReason::LaunchFailed { detail })
            if detail.ends_with(SWITCHED_OFF));
        if off && matches!(self.desktop.front_dialog(), Ok(Some(_))) {
            let detail = COVERED.to_owned();
            return ActionOutcome::Failed(FailReason::LaunchFailed { detail });
        }
        outcome
    }

    /// Что нажал последний шаг, именем самой программы. Выбирая место по картинке, мозг ошибается на
    /// строку или значок, и по имени видит это сразу.
    pub fn pressed_name(&self) -> Option<String> {
        let name = self.pressed.name().take()?;
        Some(clean(&name, NAME_MAX)).filter(|n| !n.is_empty())
    }

    /// Вид окна перед нажатием. Зовётся, когда окно дела уже дождались: открытый файл или
    /// программа могли прийти только сейчас, и вид прежнего окна ничего не сказал бы.
    pub(crate) fn look_before(&self, kind: &ActionKind) -> Option<(WindowRef, Look)> {
        let hands = self.hands.as_deref()?;
        let presses = match kind {
            ActionKind::Press { .. }
            | ActionKind::MenuSelect { .. }
            | ActionKind::ClickPoint { .. }
            | ActionKind::Mouse { .. }
            | ActionKind::ClickNumber { .. } => true,
            ActionKind::Key { key } => opens(*key),
            _ => false,
        };
        self.pressed.promised.store(false, Ordering::Relaxed);
        self.pressed.name().take();
        let window = presses.then(|| self.desktop.foreground().ok().flatten())??;
        Some((window, look(self, hands, window)))
    }

    /// После нажатия: вызов прошёл, а что он сделал, ещё не видно.
    pub(crate) fn after_step(
        &self,
        kind: &ActionKind,
        seen: Option<(WindowRef, Look)>,
        outcome: &ActionOutcome,
    ) {
        let unseen = matches!(outcome, ActionOutcome::Done { evidence }
            if matches!(evidence.proof, Proof::Invoked | Proof::Dispatched | Proof::KeysSent));
        if unseen {
            let promised = self.pressed.promised.load(Ordering::Relaxed);
            *self.pressed.lock() = seen.map(|(window, before)| Last {
                // Где ввод, программа не говорит: прихода окна можно и не увидеть.
                promised: promised && before.0.is_some(),
                window,
                before,
                at: self.clock.now(),
                key: matches!(kind, ActionKind::Key { .. }),
                refused: false,
            });
        } else if seen.is_some() && matches!(outcome, ActionOutcome::Done { .. }) {
            // Другое нажатие показало итог: прошлое обещание больше ни при чём.
            self.pressed.lock().take();
        }
    }
}

impl Pressed {
    /// Нажимается кнопка с таким именем в окне.
    pub(crate) fn pressing(&self, name: &str) {
        self.promised.store(asks_more(name), Ordering::Relaxed);
        *self.name() = Some(name.into());
    }

    fn name(&self) -> std::sync::MutexGuard<'_, Option<Box<str>>> {
        self.name.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Дело кончилось или началось новое: прежний отказ набирать его не касается.
    pub(crate) fn new_deed(&self) {
        self.lock().take_if(|l| l.refused);
    }

    /// Перед набором ввод стоял в месте `at`; `home`: чем кончилось возвращение.
    pub(crate) fn note_input(&self, at: InputAt, home: Home) {
        *self.input() = Some((at, home));
    }

    fn input(&self) -> std::sync::MutexGuard<'_, Option<(InputAt, Home)>> {
        self.input.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<Last>> {
        self.last.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
