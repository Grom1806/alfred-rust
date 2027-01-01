//! Держат ли точки окно, которое сейчас повезут.
//!
//! Обнять окно точки успевают не сразу. Поедет оно раньше их слова, и хозяин увидит сначала
//! перенос, а обхват уже после него. Поэтому руки стоят и ждут здесь, а «Материя» на каждую просьбу
//! пишет в вывод одну строку: `{"held":66308}`, если держит окно с этим номером, или
//! `{"free":66308}`, если не возьмётся за него.

use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use alfred_windows::Grip;
use serde_json::Value;

/// Номер окна и тот, кто ждёт о нём слова.
type Waits = (u64, SyncSender<Grip>);

/// Ожидание рук. Оно одно на ручку лица, его поток и чтение вывода: окна возят по одному.
#[derive(Clone, Default)]
pub(super) struct Grips(Arc<Mutex<Option<Waits>>>);

impl Grips {
    fn waits(&self) -> MutexGuard<'_, Option<Waits>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Ждать слова об окне `id`. Прежнее ожидание роняется: то окно поедет без точек.
    pub(super) fn wait_for(&self, id: u64) -> Receiver<Grip> {
        let (says, word) = sync_channel(1);
        *self.waits() = Some((id, says));
        word
    }

    /// Точки держат окно `id` или не возьмутся за него. О другом окне слово запоздало.
    pub(super) fn tell(&self, id: u64, holds: bool) {
        if let Some((_, says)) = self.waits().take_if(|(own, _)| *own == id) {
            let _ = says.try_send(if holds { Grip::Held } else { Grip::Free });
        }
    }

    /// Хозяин сказал «стоп», пока окно ещё стоит: пусть там и останется.
    pub(super) fn stay(&self) {
        if let Some((_, says)) = self.waits().take() {
            let _ = says.try_send(Grip::Stay);
        }
    }

    /// Слова уже не будет: руки узнают об этом сразу, по закрытому каналу.
    pub(super) fn let_go(&self) {
        *self.waits() = None;
    }
}

/// Номер окна и слово о нём из строки вывода. `None`: она не об этом.
pub(super) fn read(line: &[u8]) -> Option<(u64, bool)> {
    let line: Value = serde_json::from_slice(line).ok()?;
    let window = |word| line.get(word).and_then(Value::as_u64);
    match (window("held"), window("free")) {
        (Some(id), None) => Some((id, true)),
        (None, Some(id)) => Some((id, false)),
        _ => None,
    }
}

#[cfg(all(test, unix))]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::super::{Cue, Face, FacedLog, Hidden, Post, Programs};
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::mpsc::{RecvTimeoutError, TryRecvError};
    use std::time::{Duration, Instant};

    use alfred_domain::{ActionId, ActionKind, ActionRequest, FrontOp, Origin, TurnId};
    use alfred_turn::{IntentLog as _, MemoryIntentLog};

    #[test]
    fn a_line_about_a_window_is_told_from_any_other() {
        for (line, word) in [
            (r#"{"held":66308}"#, Some((66308, true))),
            (r#"{"free":66308}"#, Some((66308, false))),
            (r#"{"id":8,"said":"yes"}"#, None),
            (r#"{"held":-66308}"#, None),
            (r#"{"held":"66308"}"#, None),
            (r#"{"held":5,"free":5}"#, None),
            ("66308", None),
            ("мусор", None),
        ] {
            assert_eq!(read(line.as_bytes()), word, "{line}");
        }
    }

    #[test]
    fn hands_wait_for_one_window_and_hear_only_about_it() {
        let grips = Grips::default();
        let first = grips.wait_for(5);
        grips.tell(6, true);
        assert_eq!(first.try_recv(), Err(TryRecvError::Empty));
        let second = grips.wait_for(6);
        assert_eq!(first.try_recv(), Err(TryRecvError::Disconnected));
        grips.tell(5, true);
        grips.tell(6, false);
        assert_eq!(second.try_recv(), Ok(Grip::Free));
        let third = grips.wait_for(6);
        grips.let_go();
        // Ждать уже некому: запоздалое «стоп» следующему окну не достанется.
        grips.stay();
        assert_eq!(third.try_recv(), Err(TryRecvError::Disconnected));
    }

    /// Поддельное лицо: окно 5 оно держит, за шестое не возьмётся, о седьмом молчит, а на восьмом
    /// падает.
    const FACE: &str = r#"#!/bin/sh
while read -r line; do
    case "$line" in
    *'"window":{"id":5,'*) echo '{"held":5}' ;;
    *'"window":{"id":6,'*) echo '{"free":6}' ;;
    *'"window":{"id":8,'*) exit 4 ;;
    esac
done
"#;

    #[test]
    fn hands_hear_the_dots_and_never_wait_for_those_that_will_not_come() {
        /// Кто ждёт зря, узнаёт об этом сразу, а не в конце этого срока.
        const LONG: Duration = Duration::from_secs(20);
        let dir = std::env::temp_dir().join(format!("alf-grips-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("matter");
        std::fs::write(&exe, FACE).unwrap();
        std::fs::set_permissions(&exe, PermissionsExt::from_mode(0o755)).unwrap();
        let face = Face::start(&exe, None, Hidden::default()).unwrap();
        let programs = Programs {
            name: |_| None,
            icon: |_| None,
        };
        let log = FacedLog::new(MemoryIntentLog::new(), Some(face.clone()), programs);
        let begin = |id| {
            log.begin(&ActionRequest {
                id: ActionId::new(id),
                turn: TurnId::new(1),
                kind: ActionKind::FrontWindow {
                    op: FrontOp::OtherScreen,
                },
                origin: Origin::OWNER_VOICE,
            })
            .unwrap();
        };
        let carries = |id| face.carries(id, [0, 0, 800, 600], [1920, 0, 2720, 600]);
        let word = |id| carries(id).unwrap().recv_timeout(LONG);
        let nobody = Err(RecvTimeoutError::Disconnected);

        // Дела нет, и проводить нечего.
        assert!(carries(5).is_none());
        begin(1);
        assert_eq!((word(5), word(6)), (Ok(Grip::Held), Ok(Grip::Free)));
        // Заговорил о другом, пока точки ещё бегут к окну: перенести его он всё-таки просил.
        let waits = carries(7).unwrap();
        assert_eq!(
            waits.recv_timeout(Duration::from_millis(100)),
            Err(RecvTimeoutError::Timeout)
        );
        face.cue(Cue::Cut);
        assert_eq!(waits.recv_timeout(LONG), nobody);
        // «Стоп»: окно остаётся, где стоит, а дальше это дело уже не показывают.
        begin(2);
        let waits = carries(7).unwrap();
        face.cue(Cue::Stopped);
        assert_eq!(waits.recv_timeout(LONG), Ok(Grip::Stay));
        assert_eq!(word(5), nobody);
        // Экран занял рассказ: об окне точкам не говорят.
        begin(3);
        face.post(Post::Told {
            id: 1,
            text: "Вот лиса.".into(),
        });
        assert_eq!(word(5), nobody);
        // Лицо упало, не ответив. Пока оно лежит, просить некого, а поднятое отвечает как прежнее.
        begin(4);
        assert_eq!((word(8), word(5)), (nobody, nobody));
        let until = Instant::now() + LONG;
        while word(5) != Ok(Grip::Held) {
            assert!(Instant::now() < until, "поднятое лицо молчит");
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}
