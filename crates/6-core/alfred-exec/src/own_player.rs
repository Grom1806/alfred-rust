//! Свой плеер Альфреда: открыть окно, включить полку или запись, закрыть.
//!
//! Окно живёт в другом процессе и само говорит, что вышло. Без его ответа Альфред не скажет
//! «включаю»: полка могла оказаться пустой, а окно не открыться.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use alfred_domain::{
    ActionKind, ActionOutcome, ActionRequest, FailReason, IntentLog, PlayerOp, Proof,
};

use crate::clock::Clock;
use crate::executor::Executor;
use crate::services::{Detail, HandsError};
use crate::world::{already, failed, missing, reported};

/// Сколько ждём ответа окна. Первый раз с ним поднимается целый процесс.
const PATIENCE: Duration = Duration::from_secs(4);

/// Окно плеера.
pub trait OwnPlayer: Send + Sync {
    /// Выполнить просьбу и дождаться ответа окна, не дольше `within`.
    fn run(&self, op: &PlayerOp, within: Duration) -> Played;
    /// На экране ли окно сейчас.
    fn is_open(&self) -> bool;
}

/// Чем кончилась просьба к плееру.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Played {
    /// Окно открыто, включать не просили.
    Opened,
    /// Играет запись с этим названием.
    Playing(Box<str>),
    /// Такой записи нет, или полка пуста.
    NotFound,
    /// Просили играть, а звука нет.
    NoSound(NoSound),
    /// Подкручено.
    Turned,
    /// Отметить нечего: ни одна запись не выбрана.
    Idle,
    /// Окно закрыто.
    Closed,
    /// Окно и так было закрыто.
    WasClosed,
    /// Окно не открылось.
    Failed,
    /// Окно не ответило вовремя.
    Silent,
}

/// Почему плеер молчит.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoSound {
    /// Файл записи не открылся или испорчен.
    File,
    /// Нет ни колонок, ни наушников.
    Speakers,
}

/// Подделка: помнит просьбы и отвечает заданным.
pub struct FakePlayer {
    asked: Mutex<Vec<PlayerOp>>,
    answer: Played,
}

impl FakePlayer {
    /// Плеер, который на всё отвечает этим.
    #[must_use]
    pub const fn new(answer: Played) -> Self {
        Self {
            asked: Mutex::new(Vec::new()),
            answer,
        }
    }

    /// О чём просили.
    #[must_use]
    pub fn asked(&self) -> Vec<PlayerOp> {
        self.asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl OwnPlayer for FakePlayer {
    fn run(&self, op: &PlayerOp, _: Duration) -> Played {
        let mut asked = self.asked.lock().unwrap_or_else(PoisonError::into_inner);
        asked.push(op.clone());
        self.answer.clone()
    }

    fn is_open(&self) -> bool {
        self.answer != Played::WasClosed
    }
}

impl<D, C: Clock, L: IntentLog> Executor<D, C, L> {
    /// Подключить свой плеер Альфреда.
    #[must_use]
    pub fn with_own_player(mut self, player: Arc<dyn OwnPlayer>) -> Self {
        self.own_player = Some(player);
        self
    }

    /// Открыт ли свой плеер: при закрытом «закрой плеер» говорят о другой программе.
    pub fn own_player_is_open(&self) -> bool {
        let player = self.own_player.as_ref();
        player.is_some_and(|player| player.is_open())
    }
}

/// Исполнить `ActionKind::OwnPlayer`.
pub(crate) fn run<D: alfred_desktop::Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
) -> ActionOutcome {
    let ActionKind::OwnPlayer { op } = &req.kind else {
        return ActionOutcome::Unknown;
    };
    let Some(player) = ex.own_player.as_ref().map(Arc::clone) else {
        return missing("окна плеера");
    };
    ex.logged(req, || match player.run(op, PATIENCE) {
        Played::Closed | Played::Turned => reported("player"),
        Played::Opened => {
            ex.note_own_window();
            reported("player")
        }
        Played::Playing(title) => {
            ex.note_own_window();
            ex.put_detail(Detail::Played(title));
            reported("player")
        }
        // Подкрутить закрытый нельзя, но мозг может сперва его открыть.
        Played::WasClosed if matches!(op, PlayerOp::Turn(_)) => {
            ActionOutcome::Failed(FailReason::LaunchFailed {
                detail: "his player is closed, it needs `player play` first".to_owned(),
            })
        }
        Played::WasClosed => already("player", Proof::Reported),
        Played::NotFound | Played::Idle => ActionOutcome::Failed(FailReason::NotFound),
        Played::NoSound(why) => {
            ex.put_detail(Detail::NoSound(why));
            failed(HandsError::Failed("запись не играет"))
        }
        Played::Failed => failed(HandsError::Failed("плеер не открылся")),
        Played::Silent => ActionOutcome::Unknown,
    })
}

#[cfg(test)]
mod tests {
    use alfred_desktop::FakeDesktop;
    use alfred_domain::{ActionId, CancelToken, Channel, Origin, Shelf, TurnId};

    use super::*;
    use crate::{ExecConfig, ManualClock, MemoryIntentLog};

    #[test]
    fn the_answer_of_the_window_decides_what_is_done() {
        let run = |op: PlayerOp, answer: Played| {
            let player = Arc::new(FakePlayer::new(answer));
            let ex = Executor::new(
                FakeDesktop::new(),
                ManualClock::new(),
                MemoryIntentLog::new(),
                ExecConfig::default(),
            )
            .with_own_player(Arc::<FakePlayer>::clone(&player));
            let req = ActionRequest {
                id: ActionId::new(1),
                turn: TurnId::new(1),
                kind: ActionKind::OwnPlayer { op: op.clone() },
                origin: Origin::Owner {
                    channel: Channel::Voice,
                },
            };
            let outcome = ex.execute(&req, &CancelToken::new());
            assert_eq!(player.asked(), [op]);
            (outcome, ex.take_detail())
        };
        let shelf = PlayerOp::Play(Some(Shelf::Nasheeds));
        let (outcome, detail) = run(shelf.clone(), Played::Playing("Терпение".into()));
        assert!(matches!(outcome, ActionOutcome::Done { .. }));
        assert_eq!(detail, Some(Detail::Played("Терпение".into())));
        let (outcome, _) = run(shelf, Played::NotFound);
        assert_eq!(outcome, ActionOutcome::Failed(FailReason::NotFound));
        let (outcome, _) = run(PlayerOp::Close, Played::WasClosed);
        assert!(matches!(outcome, ActionOutcome::AlreadyDone { .. }));
        let (outcome, _) = run(PlayerOp::Open(None), Played::Silent);
        assert_eq!(outcome, ActionOutcome::Unknown);
    }
}
