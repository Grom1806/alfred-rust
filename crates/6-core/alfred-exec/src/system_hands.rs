//! Системные места и питание: страницы настроек, Корзина, блокировка, выключение.
//!
//! Руки получают только готовый [`SystemOp`] из закрытого списка: строки в оболочку из речи
//! хозяина не уходят. Необратимое (выключить, перезагрузить, выйти, очистить Корзину) сюда
//! доходит только после «да» по общим правилам защиты.

use std::sync::{Arc, Mutex, PoisonError};

use alfred_desktop::Desktop;
use alfred_domain::{
    ActionKind, ActionOutcome, ActionRequest, IntentLog, LoadReport, SystemOp, WaitPick,
};

use crate::clock::Clock;
use crate::executor::Executor;
use crate::services::{Detail, HandsError, WaitReport};
use crate::settings::UndoEntry;
use crate::world::{failed, missing, reported};

/// Руки в систему.
pub trait SystemHands: Send + Sync {
    /// Выполнить просьбу.
    ///
    /// # Errors
    /// [`HandsError`], если система не приняла просьбу.
    fn run(&self, op: SystemOp) -> Result<(), HandsError>;

    /// Снять выключение, пока идут его последние секунды («стоп»). `true`: было что снимать.
    fn call_off(&self) -> bool;

    /// Сведения о компьютере для мозга («сколько места на диске»), без ожидания; ещё не собраны
    /// — `None`.
    fn facts(&self) -> Option<String>;

    /// Что сейчас грузит компьютер: фраза для хозяина и её числа.
    fn load(&self) -> Option<LoadReport>;
}

/// Подделка: помнит просьбы и ничего не делает с настоящим компьютером.
#[derive(Default)]
pub struct FakeSystem {
    ops: Mutex<Vec<SystemOp>>,
}

impl FakeSystem {
    /// Пустая подделка.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Какие просьбы пришли.
    #[must_use]
    pub fn ops(&self) -> Vec<SystemOp> {
        self.ops
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl SystemHands for FakeSystem {
    fn run(&self, op: SystemOp) -> Result<(), HandsError> {
        self.ops
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(op);
        Ok(())
    }

    fn call_off(&self) -> bool {
        false
    }

    fn facts(&self) -> Option<String> {
        Some("8 ядер; память 16 ГБ, занято 40 %; диск C: свободно 120 из 480 ГБ; заряд 80 %".into())
    }

    fn load(&self) -> Option<LoadReport> {
        Some(LoadReport {
            said: "Процессор больше всего занимают: Игра 41 %.".into(),
            cpu: vec![("Игра".into(), 41)],
            memory: Vec::new(),
        })
    }
}

/// Исполнить `ActionKind::System`.
pub(crate) fn run<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
) -> ActionOutcome {
    let ActionKind::System { op } = &req.kind else {
        return ActionOutcome::Unknown;
    };
    let Some(system) = ex.system.as_ref().map(Arc::clone) else {
        return missing("руки в систему");
    };
    ex.logged(req, || {
        if *op == SystemOp::Load {
            let Some(load) = system.load() else {
                return failed(HandsError::Failed("процессы не прочитались"));
            };
            ex.put_detail(Detail::Load(Box::new(load)));
            return reported("load");
        }
        // Назначенное на срок лежит в делах, а не в системе.
        let mut planned = 0;
        if *op == SystemOp::AbortShutdown
            && let Some(tasks) = ex.tasks.as_ref()
        {
            match tasks.cancel_waits(&WaitPick::Power) {
                Ok(gone) => planned = gone.len(),
                Err(HandsError::Unavailable) => {}
                Err(e) => return failed(e),
            }
        }
        let front = (*op == SystemOp::OnlyFront)
            .then(|| ex.desktop.foreground().ok().flatten())
            .flatten();
        if let Err(e) = system.run(*op)
            && planned == 0
        {
            if *op == SystemOp::AbortShutdown {
                ex.put_detail(Detail::Waiting(WaitReport::Titles(Vec::new())));
            }
            return failed(e);
        }
        if matches!(op, SystemOp::ShowDesktop | SystemOp::OnlyFront) {
            // Иначе «верни как было» откатило бы прошлое дело, а окна остались бы свёрнуты.
            let back = Arc::clone(&system);
            ex.undo.push(UndoEntry::File(Box::new(move || {
                back.run(SystemOp::RestoreWindows).map(|()| false)
            })));
        }
        front
            .and_then(|w| Some((ex.desktop.observe(w).ok()?.app, w)))
            .map(|(app, w)| crate::window_cmd::bring(ex, &app, w, &ex.stop))
            .filter(|back| !back.is_success())
            .unwrap_or_else(|| reported("system"))
    })
}
