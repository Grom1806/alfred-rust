//! Перед каждым действием внутри программы: отвечает ли её окно. Клики и клавиши, посланные
//! зависшей программе, копятся в очереди и делают хуже, поэтому Альфред ждёт, а не дождавшись,
//! честно говорит. Одно правило для всех программ.

use std::cell::Cell;
use std::time::Duration;

use alfred_desktop::{Desktop, Wait, look_until};
use alfred_domain::WindowRef;
use alfred_domain::{ActionKind, ActionOutcome, AppId, FailReason};

use crate::hands::resolve_window;
use crate::{CancelToken, Clock, Executor, IntentLog};

/// Сколько ждём программу.
const PATIENCE: Duration = Duration::from_secs(5);

/// Идёт ли действие внутрь окна, и какой программы (`None`: той, что впереди).
pub(crate) fn inside(kind: &ActionKind) -> (bool, Option<&AppId>) {
    match kind {
        ActionKind::Press { app, .. }
        | ActionKind::MenuSelect { app, .. }
        | ActionKind::Toggle { app, .. }
        | ActionKind::Select { app, .. }
        | ActionKind::Expand { app, .. }
        | ActionKind::SetValue { app, .. }
        | ActionKind::Drag { app, .. } => (true, app.as_ref()),
        ActionKind::TypeText { .. }
        | ActionKind::EditText { .. }
        | ActionKind::Key { .. }
        | ActionKind::LookImage
        | ActionKind::ClickPoint { .. }
        | ActionKind::Mouse { .. }
        | ActionKind::ClickNumber { .. } => (true, None),
        _ => (false, None),
    }
}

impl<D: Desktop, C: Clock, L: IntentLog> Executor<D, C, L> {
    /// Дождаться, пока окно действия отвечает. `Err`: зависло или отменено, ничего не послано.
    pub(crate) fn wait_ready(
        &self,
        kind: &ActionKind,
        cancel: &CancelToken,
    ) -> Result<(), ActionOutcome> {
        let (true, app) = inside(kind) else {
            return Ok(());
        };
        // Нет окна: своими словами скажет само действие.
        let Ok(window) = resolve_window(self, app) else {
            return Ok(());
        };
        let until = self.clock.now().saturating_add(PATIENCE);
        // Проверка не удалась: это не доказательство зависания.
        while self.desktop.responsiveness(window).is_ok_and(|r| r.hung) {
            if cancel.is_cancelled() {
                return Err(crate::hands::cancelled_before());
            }
            if self.clock.now() >= until {
                return Err(ActionOutcome::Failed(FailReason::LaunchFailed {
                    detail: "программа не отвечает, ничего не нажимаю".to_owned(),
                }));
            }
            self.clock.sleep(self.cfg.poll_every);
        }
        Ok(())
    }
}

impl<D: Desktop, C: Clock, L: IntentLog> Executor<D, C, L> {
    /// Ждать, пока в окне появится нужное (раскрытое меню, вкладка): первый взгляд сразу, дальше
    /// предохранитель [`look_until`] с шагом опроса, пределом `menu_wait` и проверкой отклика окна
    /// перед каждым взглядом (зависшую программу не опрашиваем). `look` читает дерево один раз и
    /// возвращает `Some`, когда дождались или когда ждать нечего (ошибка); `None` — ещё нет.
    /// Вернётся последнее `Wait::Seen`, иначе `None` (срок вышел или окно замолчало).
    pub(crate) fn wait_look<T>(
        &self,
        window: WindowRef,
        mut look: impl FnMut() -> Option<T>,
    ) -> Option<T> {
        look().or_else(|| self.wait_more(window, look))
    }

    /// То же, когда первый взгляд уже был. Срок считается по часам, а не по числу взглядов: взгляд
    /// на большое окно длиннее шага опроса. По той же причине пауза не короче прошлого взгляда,
    /// чтобы программа не была занята только ответами нам.
    pub(crate) fn wait_more<T>(
        &self,
        window: WindowRef,
        mut look: impl FnMut() -> Option<T>,
    ) -> Option<T> {
        let deadline = self.clock.now().saturating_add(self.cfg.menu_wait);
        let took = Cell::new(Duration::ZERO);
        let waited = look_until(
            u32::MAX,
            0,
            |_| {
                if self.clock.now() >= deadline {
                    return false;
                }
                self.clock.sleep(self.cfg.poll_every.max(took.get()));
                !self.desktop.responsiveness(window).is_ok_and(|r| r.hung)
            },
            || {
                let began = self.clock.now();
                let found = look();
                took.set(self.clock.now().saturating_sub(began));
                found
            },
        );
        match waited {
            Wait::Seen(found) => Some(found),
            Wait::Silent | Wait::GaveUp => None,
        }
    }

    /// Надпись элемента окна впереди, взятого по `AutomationId`: ждём, пока она станет нужной
    /// (`is`), не дольше `menu_wait`. Не дождались — последняя увиденная; `None` — не прочитать.
    pub fn shown_by_id(&self, id: &str, is: impl Fn(&str) -> bool) -> Option<Box<str>> {
        let hands = self.hands.as_deref()?;
        let window = self.desktop.foreground().ok().flatten()?;
        let mut last = None;
        self.wait_look(window, || {
            let name = hands.find_by_id(window, id).ok().flatten()?.name;
            let done = is(&name).then_some(());
            last = Some(name);
            done
        });
        last
    }
}
