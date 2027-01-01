//! Свой плеер для рук Альфреда: просьба уходит окну, а его ответ ждут здесь же. Без ответа Альфред
//! сказал бы «включаю нашиды» и там, где полка пустая.

use std::time::Duration;

use alfred_domain::PlayerOp;
use alfred_turn::{OwnPlayer, Played};

use super::Panes;
use super::line::Pane;
use super::news::Pressed;
use super::room::Order;

impl OwnPlayer for Panes {
    fn run(&self, op: &PlayerOp, within: Duration) -> Played {
        if *op == PlayerOp::Close && !self.is_open(&Pane::Player) {
            return Played::WasClosed;
        }
        let mut answers = self.hear(Some(Pane::Player), within);
        match op {
            PlayerOp::Open(from) => self.open_player(*from, "", false),
            PlayerOp::Play(from) => self.open_player(*from, "", true),
            PlayerOp::Find(words) => self.open_player(None, words.as_str(), true),
            PlayerOp::Close => self.ask(Order::Close(Some(Pane::Player))),
            PlayerOp::Turn(turn) => self.turn_player(*turn),
        }
        answers
            .find_map(|answer| ended(op, answer))
            .unwrap_or(Played::Silent)
    }

    fn is_open(&self) -> bool {
        Self::is_open(self, &Pane::Player)
    }
}

/// Кончает ли этот ответ просьбу. «Открыто» приходит раньше, чем «играет».
fn ended(op: &PlayerOp, answer: Pressed) -> Option<Played> {
    Some(match (op, answer) {
        (_, Pressed::Failed(..)) => Played::Failed,
        (_, Pressed::NothingFound(_)) => Played::NotFound,
        (PlayerOp::Open(_), Pressed::Opened(_)) => Played::Opened,
        (PlayerOp::Play(_) | PlayerOp::Find(_), Pressed::NoSound(why)) => Played::NoSound(why),
        (PlayerOp::Play(_) | PlayerOp::Find(_), Pressed::Playing { title, .. }) => {
            Played::Playing(title.into())
        }
        (PlayerOp::Close, Pressed::Closed(_)) => Played::Closed,
        (PlayerOp::Turn(_), Pressed::Closed(_)) => Played::WasClosed,
        (PlayerOp::Turn(_), Pressed::Turned(true)) => Played::Turned,
        (PlayerOp::Turn(_), Pressed::Turned(false)) => Played::Idle,
        _ => return None,
    })
}
