//! Два пути к одному шагу: кнопкой программы (`UI Automation`) и без кнопок (горячая клавиша
//! из карты). Шаг, не получившийся дважды, идёт вторым путём; какой путь сработал, помнится по
//! программе (`route_memory`) и в следующий раз пробуется первым.
//!
//! Повторяется только то, что ничего не успело изменить или даёт то же состояние (см.
//! `retryable`). Клавиши идут лишь в окно впереди и лишь для подписи, у которой в карте
//! программы есть горячая клавиша.

use alfred_desktop::Desktop;
use alfred_domain::{
    ActionKind, ActionOutcome, ActionRequest, AppId, FailReason, Proof, RISKY_FOUND,
};

use crate::hands::{done, resolve_window};
use crate::journal::not_logged;
use crate::mastery::command_step;
use crate::{CancelToken, Clock, Executor, IntentLog};

/// Шаг, у которого есть второй путь.
struct Routable<'a> {
    verb: &'static str,
    app: Option<&'a AppId>,
    /// Подпись для горячей клавиши; `None` — без кнопок этот шаг не сделать.
    label: Option<&'a str>,
}

fn routable(kind: &ActionKind) -> Option<Routable<'_>> {
    Some(match kind {
        ActionKind::Press { app, target } => Routable {
            verb: "press",
            app: app.as_ref(),
            label: target.as_str().rsplit(" > ").next().map(str::trim),
        },
        // Переключение вслепую клавишей перевернуло бы уже нужное состояние.
        ActionKind::Toggle { app, target, on } => Routable {
            verb: "toggle",
            app: app.as_ref(),
            label: on.is_none().then(|| target.as_str()),
        },
        ActionKind::Select { app, target } => Routable {
            verb: "select",
            app: app.as_ref(),
            label: Some(target.as_str()),
        },
        ActionKind::SetValue { app, .. } => Routable {
            verb: "set",
            app: app.as_ref(),
            label: None,
        },
        ActionKind::Expand { app, .. } => Routable {
            verb: "expand",
            app: app.as_ref(),
            label: None,
        },
        _ => return None,
    })
}

/// Можно ли повторить шаг. «Не найдено» ничего не нажимало, его повторяет любой шаг. Остальные
/// неудачи могли случиться уже после нажатия, поэтому повтор разрешён лишь тем шагам, у которых
/// второй раз даёт то же состояние: выбор, раскрытие, переключатель с названным положением.
/// Нажатие и набор второй раз не идут: вышло бы двойное нажатие или двойной текст.
fn retryable(kind: &ActionKind, o: &ActionOutcome) -> bool {
    let ActionOutcome::Failed(why) = o else {
        return false;
    };
    match why {
        FailReason::NotFound => true,
        // Отказ защиты не обходится другим путём.
        FailReason::LaunchFailed { detail } if detail == RISKY_FOUND => false,
        FailReason::Timeout | FailReason::LaunchFailed { .. } => matches!(
            kind,
            ActionKind::Select { .. }
                | ActionKind::Expand { .. }
                | ActionKind::Toggle { on: Some(_), .. }
        ),
        _ => false,
    }
}

impl<D: Desktop, C: Clock, L: IntentLog> Executor<D, C, L> {
    /// Горячая клавиша подписи из карты программы окна впереди. `None` — пути нет.
    fn keys_route(
        &self,
        req: &ActionRequest,
        r: &Routable<'_>,
        front: &AppId,
        cancel: &CancelToken,
    ) -> Option<ActionOutcome> {
        let label = r.label?;
        let hands = self.hands.as_deref()?;
        let chord = self
            .maps
            .as_ref()?
            .shortcut(front, label, self.clock.now())?;
        let window = resolve_window(self, r.app).ok()?;
        if cancel.is_cancelled()
            || !hands.can_send_keys(&chord)
            || self.desktop.foreground().ok().flatten() != Some(window)
        {
            return None;
        }
        if let Err(e) = self.log.begin(req) {
            return Some(not_logged(&e));
        }
        let outcome = match hands.send_keys(window, &chord) {
            Ok(()) => done(&self.desktop, window, Proof::KeysSent),
            Err(e) => crate::open_app::fail(&e),
        };
        self.log.finish(req.id, &outcome);
        Some(outcome)
    }

    /// Программа окна впереди: по ней ведётся память о путях.
    fn front_app(&self, app: Option<&AppId>) -> Option<AppId> {
        if let Some(a) = app {
            return Some(a.clone());
        }
        let w = self.desktop.foreground().ok().flatten()?;
        self.desktop.observe(w).ok().map(|s| s.app)
    }

    /// Запомнить, получилась ли команда программы: опыт копится на каждом задании хозяина.
    /// Подпись берётся, только если она есть в карте: слова хозяина и содержимое не хранятся.
    fn learn_from(&self, kind: &ActionKind, app: &AppId, out: &ActionOutcome) {
        let ok = out.is_success();
        if !ok && !matches!(out, ActionOutcome::Failed(FailReason::NotFound)) {
            return;
        }
        if let Some(known) = self.mastery.as_ref()
            && let Some((verb, label)) = command_step(kind)
        {
            known.stepped(app.as_str(), &format!("{verb} {label}"), ok);
            let Some((label, version)) = self
                .maps
                .as_ref()
                .and_then(|m| m.command(app, label, self.clock.now()))
            else {
                return;
            };
            known.note(app.as_str(), &version, &format!("{verb} {label}"), ok);
        }
    }

    /// Выполнить действие с запасным путём (см. описание модуля).
    pub(crate) fn execute_routed(
        &self,
        req: &ActionRequest,
        cancel: &CancelToken,
    ) -> ActionOutcome {
        let Some(r) = routable(&req.kind) else {
            return self.execute_once(req, cancel);
        };
        let Some(front) = self.front_app(r.app) else {
            return self.execute_once(req, cancel);
        };
        let out = self.by_routes(req, &r, &front, cancel);
        self.learn_from(&req.kind, &front, &out);
        out
    }

    fn by_routes(
        &self,
        req: &ActionRequest,
        r: &Routable<'_>,
        front: &AppId,
        cancel: &CancelToken,
    ) -> ActionOutcome {
        let name = front.as_str();
        if self.routes.prefers_keys(name, r.verb)
            && let Some(o) = self.keys_route(req, r, front, cancel)
        {
            self.routes.note(name, r.verb, true, o.is_success());
            // Клавиша могла уже подействовать: кнопкой повторяется только безопасное.
            if o.is_success() || !retryable(&req.kind, &o) {
                return o;
            }
        }
        let mut out = self.execute_once(req, cancel);
        if !retryable(&req.kind, &out) {
            if out.is_success() {
                self.routes.note(name, r.verb, false, true);
            }
            return out;
        }
        // Второй заход кнопкой: раскрытое меню или вкладка могли не успеть показаться. Нажатие и
        // поле ждали этого сами, и мозгу второй такой же поиск ничего не даст: он смотрит на окно.
        let waited = matches!(
            req.kind,
            ActionKind::Press { .. } | ActionKind::SetValue { .. }
        );
        if !(waited && self.aim.led()) {
            self.clock.sleep(self.cfg.poll_every);
            out = self.execute_once(req, cancel);
        }
        self.routes.note(name, r.verb, false, out.is_success());
        if out.is_success() || !retryable(&req.kind, &out) {
            return out;
        }
        // Две неудачи кнопкой: путь без кнопок.
        match self.keys_route(req, r, front, cancel) {
            Some(k) => {
                self.routes.note(name, r.verb, true, k.is_success());
                if k.is_success() { k } else { out }
            }
            None => out,
        }
    }
}

#[cfg(test)]
mod tests {
    use alfred_domain::Target;

    use super::*;

    /// Нажатие, которое могло подействовать, второй раз не идёт: иначе письмо уйдёт дважды.
    #[test]
    fn uncertain_press_is_never_repeated() {
        let press = ActionKind::Press {
            app: None,
            target: Target::new("Далее"),
        };
        let toggle = |on| ActionKind::Toggle {
            app: None,
            target: Target::new("Сетка"),
            on,
        };
        let late = ActionOutcome::Failed(FailReason::Timeout);
        let missing = ActionOutcome::Failed(FailReason::NotFound);
        assert!(!retryable(&press, &late));
        assert!(!retryable(&toggle(None), &late));
        assert!(retryable(&toggle(Some(true)), &late));
        assert!(retryable(&press, &missing));
    }
}
