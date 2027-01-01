//! Текст ушёл в окно, а в поле его не видно: программа показывает его позже срока, правит
//! по-своему или не отдаёт. «Не вышло» здесь неправда: мозг набирал то же самое ещё раз, и в
//! документе оставались две копии (23.12). Поэтому помнится, куда и что ушло: тот же текст сразу
//! следом сначала ищется в поле, а второй раз не набирается. Слова самого хозяина набираются всегда.
//!
//! Память живёт одно дело, и в ней отпечаток, а не текст.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Mutex, MutexGuard, PoisonError};

use alfred_domain::{ActionId, ActionKind, Origin};

use super::{
    ActionOutcome, ActionRequest, CancelToken, Clock, Desktop, Executor, FailReason, IntentLog,
    Proof, Seen, WindowRef, done, read_back,
};

/// Отказ набрать тот же текст ещё раз.
pub const SENT_BEFORE: &str =
    "этот текст уже отправлен, но в поле его не видно, второй раз не печатаю";

#[derive(Debug)]
struct Sent {
    by: ActionId,
    window: WindowRef,
    text: u64,
}

/// Последний набор, которого в поле не видно.
#[derive(Debug, Default)]
pub(crate) struct Unseen(Mutex<Option<Sent>>);

fn mark(text: &str) -> u64 {
    let mut hash = DefaultHasher::new();
    text.hash(&mut hash);
    hash.finish()
}

/// Шаг, после которого курсор и текст в поле прежние: показ окна, взгляд, память, файлы. Мозг
/// часто повторяет план целиком («открой, напиши»), и открытое уже окно повтора не оправдывает.
fn leaves_text(kind: &ActionKind) -> bool {
    !crate::aim::in_windows(kind)
        || matches!(
            kind,
            ActionKind::OpenApp { .. }
                | ActionKind::FocusApp { .. }
                | ActionKind::MaximizeApp { .. }
                | ActionKind::FrontWindow { .. }
                | ActionKind::LookImage
                | ActionKind::ReadValue { .. }
                | ActionKind::Scroll { .. }
        )
}

impl Unseen {
    fn lock(&self) -> MutexGuard<'_, Option<Sent>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn holds(&self, window: WindowRef, text: &str) -> bool {
        let last = self.lock();
        last.as_ref()
            .is_some_and(|s| s.window == window && s.text == mark(text))
    }

    /// Дело кончилось, или текст нашёлся.
    pub(crate) fn forget(&self) {
        self.lock().take();
    }

    /// После шага. Между двумя наборами сделано что-то ещё («раз», `Enter`, «раз»): повтор
    /// нарочный. Отказ и ненайденная кнопка не в счёт, они ничего не сделали.
    pub(crate) fn after(&self, req: &ActionRequest, outcome: &ActionOutcome) {
        let acted = matches!(
            outcome,
            ActionOutcome::Done { .. }
                | ActionOutcome::Unknown
                | ActionOutcome::Failed(FailReason::Timeout)
        );
        if acted && !leaves_text(&req.kind) {
            self.lock().take_if(|s| s.by != req.id);
        }
    }
}

impl<D: Desktop, C: Clock, L: IntentLog> Executor<D, C, L> {
    /// Текст ушёл в окно: что из него видно в поле.
    pub(crate) fn sent(
        &self,
        req: &ActionRequest,
        window: WindowRef,
        text: &str,
        cancel: &CancelToken,
    ) -> ActionOutcome {
        match read_back(self, text, cancel) {
            Seen::Present => done(&self.desktop, window, Proof::ValueRead),
            Seen::Unreadable => done(&self.desktop, window, Proof::Typed),
            // Поле отдаёт значение, а набранного в нём нет: «напечатал» не говорим.
            Seen::Missing => {
                *self.unseen.lock() = Some(Sent {
                    by: req.id,
                    window,
                    text: mark(text),
                });
                ActionOutcome::Unknown
            }
        }
    }

    /// Мозг шлёт тот же текст сразу после набора, которого не видно. Нашёлся: уже сделано.
    /// `None`: набирать.
    pub(crate) fn sent_before(
        &self,
        req: &ActionRequest,
        window: WindowRef,
        text: &str,
        cancel: &CancelToken,
    ) -> Option<ActionOutcome> {
        if !matches!(req.origin, Origin::Model { .. }) || !self.unseen.holds(window, text) {
            return None;
        }
        if !matches!(read_back(self, text, cancel), Seen::Present) {
            return Some(ActionOutcome::Failed(FailReason::LaunchFailed {
                detail: SENT_BEFORE.to_owned(),
            }));
        }
        self.unseen.forget();
        Some(match done(&self.desktop, window, Proof::ValueRead) {
            ActionOutcome::Done { evidence } => ActionOutcome::AlreadyDone { evidence },
            other => other,
        })
    }
}
