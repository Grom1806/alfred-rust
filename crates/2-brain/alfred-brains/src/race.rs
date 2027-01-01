//! Гонка двух подписочных мозгов: побеждает тот, чья ПЕРВАЯ ГОДНАЯ строка плана пришла раньше.
//!
//! Оба мозга получают один запрос. Пока ни у кого нет годной строки, ответы держатся в воротах
//! [`PlanGate`]; как только строка появилась у одного, он становится ведущим, а второй
//! прерывается сразу (процесс убит или отправлен interrupt). Побеждает не тот, кто быстрее начал
//! писать, а тот, кто первый написал команду, которую можно исполнять.
//!
//! Платный ключ в гонку не допускается: конструктор принимает только подписки (деньги за токены
//! проигравшего не нужны, подписка их не растит). Токены проигравшего прибавляются к итогу хода,
//! чтобы учёт был честным.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use alfred_claude::{BrainEvent, TurnStats};

use crate::brain::{Brain, BrainRequest, ModelInfo, Trust};
use crate::error::ModelError;
use crate::gate::{GateOut, PlanGate};
use crate::spend::{add_spent, done_stats, drain_until_done, is_spent};

/// Сколько дочитывать проигравшего, чтобы узнать его расход и не оставить хвост.
const SETTLE: Duration = Duration::from_millis(250);
/// Шаг опроса одного соперника, пока живы оба.
const SLICE: Duration = Duration::from_millis(3);

enum State {
    Idle,
    Racing { alive: [bool; 2] },
    Won(usize),
}

/// Гонка двух подписок.
pub struct RaceBrain {
    sides: [Box<dyn Brain>; 2],
    state: State,
    gates: [PlanGate; 2],
    pending: VecDeque<BrainEvent>,
    spent: TurnStats,
    /// Проигравший ещё не дочитан до `Done`.
    loser_open: Option<usize>,
    finished: bool,
    wins: [u32; 2],
}

impl RaceBrain {
    /// Гонка `a` против `b`. Ошибка, если кто-то не подписка: платные ключи, бесплатное облако
    /// и локальные модели в гонку не идут.
    pub fn new(a: Box<dyn Brain>, b: Box<dyn Brain>) -> Result<Self, ModelError> {
        if a.info().trust != Trust::Subscription || b.info().trust != Trust::Subscription {
            return Err(ModelError::NotRaceable);
        }
        Ok(Self {
            sides: [a, b],
            state: State::Idle,
            gates: [PlanGate::new(false), PlanGate::new(false)],
            pending: VecDeque::new(),
            spent: TurnStats::default(),
            loser_open: None,
            finished: true,
            wins: [0, 0],
        })
    }

    /// Сколько ходов выиграл каждый: `[первый, второй]`.
    #[must_use]
    pub fn wins(&self) -> [u32; 2] {
        self.wins
    }

    /// Дочитывает проигравшего и прибавляет его расход.
    fn settle_loser(&mut self) {
        if let Some(i) = self.loser_open.take()
            && let Some(s) = drain_until_done(&mut *self.sides[i], SETTLE)
        {
            add_spent(&mut self.spent, &s);
        }
    }

    fn win(&mut self, i: usize, evs: Vec<BrainEvent>, alive: [bool; 2]) {
        let other = 1 - i;
        self.wins[i] += 1;
        self.state = State::Won(i);
        if alive[other] {
            self.sides[other].interrupt();
            self.loser_open = Some(other);
        }
        self.pending.extend(evs);
    }

    fn finish(&mut self, ev: BrainEvent) -> BrainEvent {
        match ev {
            BrainEvent::Done(mut s) => {
                self.settle_loser();
                self.finished = true;
                if is_spent(&self.spent) {
                    add_spent(&mut s, &self.spent);
                    self.spent = TurnStats::default();
                }
                BrainEvent::Done(s)
            }
            BrainEvent::Closed => {
                self.finished = true;
                BrainEvent::Closed
            }
            other => other,
        }
    }
}

impl Brain for RaceBrain {
    fn warm(&mut self, system: &str) {
        for s in &mut self.sides {
            s.warm(system);
        }
    }

    fn start(&mut self, req: &BrainRequest) -> Result<(), ModelError> {
        if !self.finished {
            for s in &mut self.sides {
                s.interrupt();
            }
            for s in &mut self.sides {
                let _ = drain_until_done(&mut **s, SETTLE);
            }
        }
        self.settle_loser();
        self.pending.clear();
        self.spent = TurnStats::default();
        self.gates = [PlanGate::new(false), PlanGate::new(false)];
        let mut alive = [false; 2];
        let mut first_err = None;
        for (i, s) in self.sides.iter_mut().enumerate() {
            let trust = s.info().trust;
            match s.start(&req.for_trust(trust)) {
                Ok(()) => alive[i] = true,
                Err(e) => first_err = first_err.or(Some(e)),
            }
        }
        if alive == [false, false] {
            self.state = State::Idle;
            self.finished = true;
            return Err(first_err.unwrap_or(ModelError::NoProvider));
        }
        self.finished = false;
        self.state = State::Racing { alive };
        Ok(())
    }

    fn next_event(&mut self, timeout: Duration) -> Option<BrainEvent> {
        let end = Instant::now() + timeout;
        loop {
            if let Some(e) = self.pending.pop_front() {
                return Some(self.finish(e));
            }
            let left = end.saturating_duration_since(Instant::now());
            match self.state {
                State::Idle => return None,
                State::Won(i) => {
                    let ev = self.sides[i].next_event(left)?;
                    return Some(self.finish(ev));
                }
                State::Racing { mut alive } => {
                    let both = alive == [true, true];
                    for i in 0..2 {
                        if !alive[i] {
                            continue;
                        }
                        let slice = if both { left.min(SLICE) } else { left };
                        let Some(ev) = self.sides[i].next_event(slice) else {
                            continue;
                        };
                        match self.gates[i].feed(ev) {
                            GateOut::Held | GateOut::Escalate => {}
                            GateOut::Release(evs) => {
                                self.win(i, evs, alive);
                                break;
                            }
                            GateOut::Ended(evs) => {
                                alive[i] = false;
                                self.state = State::Racing { alive };
                                if alive == [false, false] {
                                    // Оба кончили без годной строки: наружу уходит последний ответ.
                                    self.state = State::Idle;
                                    self.pending.extend(evs);
                                } else if let Some(s) = done_stats(&evs) {
                                    add_spent(&mut self.spent, &s);
                                }
                                break;
                            }
                        }
                    }
                    if self.pending.is_empty() && Instant::now() >= end {
                        return None;
                    }
                }
            }
        }
    }

    fn interrupt(&mut self) {
        match self.state {
            State::Racing { .. } => {
                for s in &mut self.sides {
                    s.interrupt();
                }
            }
            State::Won(i) => self.sides[i].interrupt(),
            State::Idle => {}
        }
    }

    fn release(&mut self) {
        // Проигравшая сторона закрывается отдельно; отпускается только победитель.
        if let State::Won(i) = self.state {
            self.sides[i].release();
        }
    }

    fn deed_over(&mut self) {
        for s in &mut self.sides {
            s.deed_over();
        }
    }

    fn rest(&mut self) {
        for s in &mut self.sides {
            s.rest();
        }
    }

    /// Каждый помнит только свои ответы, а победить в следующем ходе может любой.
    fn recalls(&self) -> bool {
        false
    }

    fn forget_talk(&mut self) {
        for s in &mut self.sides {
            s.forget_talk();
        }
    }

    fn info(&self) -> ModelInfo {
        match self.state {
            State::Won(i) => self.sides[i].info(),
            _ => ModelInfo {
                name: format!(
                    "race({}+{})",
                    self.sides[0].info().name,
                    self.sides[1].info().name
                )
                .into(),
                trust: Trust::Subscription,
                ctx_tokens: self.sides[0]
                    .info()
                    .ctx_tokens
                    .min(self.sides[1].info().ctx_tokens),
            },
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::fake::{Probe, Script, ScriptedBrain, text_script};
    use alfred_claude::ErrorKind;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    fn side(name: &str, script: Script) -> (Box<dyn Brain>, Probe) {
        let (b, p) = ScriptedBrain::fixed(name, Trust::Subscription, script);
        (Box::new(b), p)
    }

    fn collect(b: &mut dyn Brain) -> (String, Option<TurnStats>) {
        let mut text = String::new();
        loop {
            match b.next_event(ms(2000)) {
                Some(BrainEvent::TextDelta(t) | BrainEvent::Text(t)) => text.push_str(&t),
                Some(BrainEvent::Done(s)) => return (text, Some(s)),
                Some(BrainEvent::Closed) | None => return (text, None),
                Some(_) => {}
            }
        }
    }

    #[test]
    fn paid_key_or_free_cloud_cannot_race() {
        for trust in [Trust::PaidKey, Trust::FreeCloud, Trust::Local] {
            let (a, _) = ScriptedBrain::fixed("a", Trust::Subscription, vec![]);
            let (b, _) = ScriptedBrain::fixed("b", trust, vec![]);
            assert!(matches!(
                RaceBrain::new(Box::new(a), Box::new(b)),
                Err(ModelError::NotRaceable)
            ));
        }
    }

    #[test]
    fn first_valid_line_wins_and_loser_is_cancelled_at_once() {
        let (a, pa) = side("claude", text_script(ms(300), "open a\n", (50, 5)));
        let (b, pb) = side("codex", text_script(ms(20), "open b\n", (40, 4)));
        let mut r = RaceBrain::new(a, b).unwrap();
        r.start(&BrainRequest::new("s", "u")).unwrap();
        let t0 = Instant::now();
        let (text, stats) = collect(&mut r);
        assert_eq!(text, "open b\n");
        assert!(t0.elapsed() < ms(250), "{:?}", t0.elapsed());
        assert_eq!((pa.interrupts(), pb.interrupts()), (1, 0));
        assert_eq!(r.wins(), [0, 1]);
        assert_eq!(&*r.info().name, "codex");
        // Токены проигравшего (его прерывание дало пустой Done) не теряются и не ломают учёт.
        let s = stats.unwrap();
        assert!(s.input_tokens >= 40);
    }

    #[test]
    fn earlier_prose_does_not_beat_a_later_real_command() {
        // Первый начал писать раньше, но это болтовня; побеждает тот, у кого команда.
        let a_script = vec![
            (ms(5), BrainEvent::TextDelta("Конечно, сейчас.\n".into())),
            (ms(400), BrainEvent::TextDelta("open a\n".into())),
            (ms(405), BrainEvent::Done(TurnStats::default())),
        ];
        let (a, _) = side("claude", a_script);
        let (b, _) = side("codex", text_script(ms(60), "open b\n", (1, 1)));
        let mut r = RaceBrain::new(a, b).unwrap();
        r.start(&BrainRequest::new("s", "u")).unwrap();
        assert_eq!(collect(&mut r).0, "open b\n");
    }

    #[test]
    fn failing_side_leaves_the_other_to_finish_alone() {
        let (a, _) = ScriptedBrain::fixed("claude", Trust::Subscription, vec![]);
        let (b, pb) = side("codex", text_script(ms(10), "open b\n", (1, 1)));
        let mut r = RaceBrain::new(Box::new(a.failing()), b).unwrap();
        r.start(&BrainRequest::new("s", "u")).unwrap();
        assert_eq!(collect(&mut r).0, "open b\n");
        assert_eq!(pb.interrupts(), 0);
    }

    #[test]
    fn both_failing_to_start_is_an_error() {
        let (a, _) = ScriptedBrain::fixed("a", Trust::Subscription, vec![]);
        let (b, _) = ScriptedBrain::fixed("b", Trust::Subscription, vec![]);
        let mut r = RaceBrain::new(Box::new(a.failing()), Box::new(b.failing())).unwrap();
        assert!(r.start(&BrainRequest::new("s", "u")).is_err());
    }

    #[test]
    fn side_that_errors_first_does_not_stop_the_other() {
        let err = vec![(
            ms(5),
            BrainEvent::Done(TurnStats {
                is_error: true,
                error_kind: Some(ErrorKind::RateLimited),
                ..TurnStats::default()
            }),
        )];
        let (a, _) = side("claude", err);
        let (b, _) = side("codex", text_script(ms(40), "open b\n", (3, 1)));
        let mut r = RaceBrain::new(a, b).unwrap();
        r.start(&BrainRequest::new("s", "u")).unwrap();
        let (text, stats) = collect(&mut r);
        assert_eq!(text, "open b\n");
        assert!(stats.is_some_and(|s| !s.is_error));
    }

    #[test]
    fn both_without_a_plan_end_with_one_terminal_event() {
        let (a, _) = side("claude", text_script(ms(5), "просто текст\n", (1, 1)));
        let (b, _) = side("codex", text_script(ms(8), "тоже текст\n", (1, 1)));
        let mut r = RaceBrain::new(a, b).unwrap();
        r.start(&BrainRequest::new("s", "u")).unwrap();
        let (text, stats) = collect(&mut r);
        assert!(stats.is_some());
        assert!(!text.contains("open"));
    }

    #[test]
    fn second_turn_starts_clean_after_a_race() {
        let (a, pa) = side("claude", text_script(ms(200), "open a\n", (1, 1)));
        let (b, pb) = side("codex", text_script(ms(10), "open b\n", (1, 1)));
        let mut r = RaceBrain::new(a, b).unwrap();
        for _ in 0..2 {
            r.start(&BrainRequest::new("s", "u")).unwrap();
            assert_eq!(collect(&mut r).0, "open b\n");
        }
        assert_eq!((pa.starts(), pb.starts()), (2, 2));
    }
}
