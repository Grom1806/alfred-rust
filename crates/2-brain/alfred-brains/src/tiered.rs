//! Ярусный мозг: простое идёт быстрой модели, сложное и сбои быстрой - главной.
//!
//! Быстрая модель получает тот же запрос и ту же систему плюс постоянную добавку
//! [`FAST_NOTE`]. Её ответ держится в воротах [`PlanGate`], пока не появится первая годная строка
//! плана. Если за срок строки нет, модель сказала `escalate` или отказалась, ход автоматически
//! уходит главной модели с тем же запросом: хозяин получает ответ, а лишнее ожидание ограничено
//! сроком быстрой модели. Токены брошенной попытки прибавляются к итогу хода.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use alfred_claude::{BrainEvent, TurnStats};

use crate::brain::{Brain, BrainRequest, ModelInfo};
use crate::error::ModelError;
use crate::gate::{FAST_NOTE, GateOut, PlanGate};
use crate::router::COOLDOWN_SHORT;
use crate::spend::{add_spent, done_stats, drain_until_done, is_spent};
use crate::stream::error_done;
use crate::tier::Tier;

/// Сколько ждать первую годную строку у быстрой модели, прежде чем передать ход главной.
pub const FAST_DEADLINE: Duration = Duration::from_millis(2500);
/// Сколько дочитывать брошенную быструю попытку.
const SETTLE: Duration = Duration::from_millis(400);
/// Сколько ждать `Done` быстрой, которая уже сдалась сама.
const TAIL: Duration = Duration::from_millis(60);

enum State {
    Idle,
    /// Быстрая модель пишет, ворота закрыты до срока.
    FastGate(Instant),
    /// Годная строка есть: события быстрой идут наружу как есть.
    FastOpen,
    Main,
}

/// Счётчики работы ярусов (для `--bench-brain` и журнала).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TierCounts {
    /// Ходов, отданных быстрой модели.
    pub fast_started: u32,
    /// Ходов, законченных быстрой моделью.
    pub fast_won: u32,
    /// Ходов, переданных главной после быстрой.
    pub escalated: u32,
}

/// Ярусный мозг над быстрой и главной моделями.
pub struct TieredBrain {
    fast: Box<dyn Brain>,
    main: Box<dyn Brain>,
    deadline: Duration,
    state: State,
    req: Option<BrainRequest>,
    gate: PlanGate,
    pending: VecDeque<BrainEvent>,
    spent: TurnStats,
    resting_until: Option<Instant>,
    finished: bool,
    counts: TierCounts,
}

impl TieredBrain {
    /// Быстрая и главная модели; срок быстрой [`FAST_DEADLINE`].
    #[must_use]
    pub fn new(fast: Box<dyn Brain>, main: Box<dyn Brain>) -> Self {
        Self {
            fast,
            main,
            deadline: FAST_DEADLINE,
            state: State::Idle,
            req: None,
            gate: PlanGate::new(true),
            pending: VecDeque::new(),
            spent: TurnStats::default(),
            resting_until: None,
            finished: true,
            counts: TierCounts::default(),
        }
    }

    /// Меняет срок быстрой модели.
    #[must_use]
    pub fn fast_deadline(mut self, d: Duration) -> Self {
        self.deadline = d;
        self
    }

    /// Счётчики ярусов.
    #[must_use]
    pub fn counts(&self) -> TierCounts {
        self.counts
    }

    fn interrupt_active(&mut self) {
        if self.finished {
            return;
        }
        match self.state {
            State::FastGate(_) | State::FastOpen => {
                self.fast.interrupt();
                let _ = drain_until_done(&mut *self.fast, SETTLE);
            }
            State::Main => self.main.interrupt(),
            State::Idle => {}
        }
    }

    fn fast_resting(&self) -> bool {
        self.resting_until.is_some_and(|t| Instant::now() < t)
    }

    fn fast_system(system: &str) -> String {
        format!("{system}\n{FAST_NOTE}")
    }

    /// Запрос для быстрой модели: система та же плюс постоянная добавка.
    fn fast_request(req: &BrainRequest) -> BrainRequest {
        BrainRequest {
            max_tokens: req.max_tokens,
            system: Self::fast_system(&req.system),
            ..req.clone()
        }
    }

    fn start_main(&mut self) -> Result<(), ModelError> {
        let Some(req) = self.req.as_ref() else {
            return Err(ModelError::NoProvider);
        };
        self.main.start(req)?;
        self.state = State::Main;
        Ok(())
    }

    /// Передаёт ход главной модели; сбой её запуска становится итоговой ошибкой хода.
    ///
    /// `graceful`: быстрая сама сдалась (`escalate`, отказ), её `Done` вот-вот придёт, и по нему
    /// известен точный расход. Главная стартует сразу, а хвост быстрой дочитывается недолго;
    /// иначе (срок вышел) быстрая прерывается без ожидания.
    fn escalate(&mut self, rest: bool, graceful: bool) {
        self.counts.escalated += 1;
        if rest {
            self.resting_until = Some(Instant::now() + COOLDOWN_SHORT);
        }
        if graceful {
            self.begin_main_after_escalation();
            if let Some(s) = drain_until_done(&mut *self.fast, TAIL) {
                add_spent(&mut self.spent, &s);
                return;
            }
        }
        self.fast.interrupt();
        if let Some(s) = drain_until_done(&mut *self.fast, SETTLE) {
            add_spent(&mut self.spent, &s);
        }
        if !graceful {
            self.begin_main_after_escalation();
        }
    }

    fn begin_main_after_escalation(&mut self) {
        if let Err(e) = self.start_main() {
            self.state = State::Idle;
            self.finished = true;
            self.pending.push_back(error_done(e.kind()));
        }
    }

    /// Последний штрих события перед выдачей: итог хода получает токены брошенной попытки.
    fn finish(&mut self, ev: BrainEvent) -> BrainEvent {
        match ev {
            BrainEvent::Done(mut s) => {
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

impl Brain for TieredBrain {
    fn warm(&mut self, system: &str) {
        self.fast.warm(&Self::fast_system(system));
        self.main.warm(system);
    }

    fn start(&mut self, req: &BrainRequest) -> Result<(), ModelError> {
        if !req.same_deed {
            // Чужое могло остаться и у того яруса, которому этот ход не достанется.
            self.deed_over();
        }
        self.interrupt_active();
        self.pending.clear();
        self.spent = TurnStats::default();
        self.req = Some(req.clone());
        self.finished = false;
        if req.tier == Tier::Fast && !self.fast_resting() {
            let trust = self.fast.info().trust;
            let fast_req = Self::fast_request(req);
            match self.fast.start(&fast_req.for_trust(trust)) {
                Ok(()) => {
                    self.counts.fast_started += 1;
                    self.gate = PlanGate::new(true);
                    self.state = State::FastGate(Instant::now() + self.deadline);
                    return Ok(());
                }
                Err(_) => self.resting_until = Some(Instant::now() + COOLDOWN_SHORT),
            }
        }
        self.start_main().inspect_err(|_| {
            self.state = State::Idle;
            self.finished = true;
        })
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
                State::Main => {
                    let ev = self.main.next_event(left)?;
                    return Some(self.finish(ev));
                }
                State::FastOpen => {
                    let ev = self.fast.next_event(left)?;
                    if matches!(ev, BrainEvent::Done(_)) {
                        self.counts.fast_won += 1;
                    }
                    return Some(self.finish(ev));
                }
                State::FastGate(dl) => {
                    let wait = left.min(dl.saturating_duration_since(Instant::now()));
                    match self.fast.next_event(wait) {
                        None => {
                            if Instant::now() >= dl {
                                self.escalate(true, false);
                            } else if left.is_zero() || Instant::now() >= end {
                                return None;
                            }
                        }
                        Some(ev) => match self.gate.feed(ev) {
                            GateOut::Held => {}
                            GateOut::Release(evs) => {
                                self.state = State::FastOpen;
                                self.pending.extend(evs);
                            }
                            GateOut::Escalate => self.escalate(false, true),
                            GateOut::Ended(evs) => {
                                let errored = done_stats(&evs).is_none_or(|s| s.is_error);
                                if let Some(s) = done_stats(&evs) {
                                    add_spent(&mut self.spent, &s);
                                }
                                // Сама быстрая закончила, дочитывать нечего.
                                self.counts.escalated += 1;
                                if errored {
                                    self.resting_until = Some(Instant::now() + COOLDOWN_SHORT);
                                }
                                self.begin_main_after_escalation();
                            }
                        },
                    }
                }
            }
        }
    }

    fn interrupt(&mut self) {
        match self.state {
            State::FastGate(_) | State::FastOpen => {
                self.fast.interrupt();
                // Конец прерванного хода не повод передавать брошенную просьбу главной модели.
                self.state = State::FastOpen;
            }
            State::Main => self.main.interrupt(),
            State::Idle => {}
        }
    }

    fn release(&mut self) {
        match self.state {
            State::FastGate(_) | State::FastOpen => self.fast.release(),
            State::Main => self.main.release(),
            State::Idle => {}
        }
    }

    fn deed_over(&mut self) {
        self.fast.deed_over();
        self.main.deed_over();
    }

    fn rest(&mut self) {
        self.fast.rest();
        self.main.rest();
    }

    /// После быстрой, которая сдалась, следующий ход снова начнёт она, а отвечала главная.
    fn recalls(&self) -> bool {
        let asked = self.req.as_ref().map(|r| r.tier);
        match self.state {
            State::FastGate(_) | State::FastOpen => self.fast.recalls(),
            State::Main => asked == Some(Tier::Main) && self.main.recalls(),
            State::Idle => false,
        }
    }

    fn forget_talk(&mut self) {
        self.fast.forget_talk();
        self.main.forget_talk();
    }

    fn info(&self) -> ModelInfo {
        match self.state {
            State::FastGate(_) | State::FastOpen => self.fast.info(),
            State::Idle | State::Main => self.main.info(),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::brain::Trust;
    use crate::fake::{Probe, ScriptedBrain, text_script};
    use alfred_claude::ErrorKind;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    fn fast_req(user: &str) -> BrainRequest {
        let mut r = BrainRequest::new("SYS", user);
        r.tier = Tier::Fast;
        r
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

    fn pair(
        fast_script: crate::fake::Script,
        main_script: crate::fake::Script,
    ) -> (TieredBrain, Probe, Probe) {
        let (f, fp) = ScriptedBrain::fixed("haiku", Trust::Subscription, fast_script);
        let (m, mp) = ScriptedBrain::fixed("main", Trust::Subscription, main_script);
        (TieredBrain::new(Box::new(f), Box::new(m)), fp, mp)
    }

    #[test]
    fn simple_turn_is_answered_by_fast_and_main_is_never_started() {
        let (mut t, fp, mp) = pair(
            text_script(ms(5), "open notepad\n", (10, 3)),
            text_script(ms(5), "say main\n", (99, 9)),
        );
        t.start(&fast_req("открой блокнот")).unwrap();
        let (text, stats) = collect(&mut t);
        assert_eq!(text, "open notepad\n");
        assert_eq!(stats.map(|s| s.input_tokens), Some(10));
        assert_eq!((fp.starts(), mp.starts()), (1, 0));
        assert_eq!(t.counts().fast_won, 1);
        // Быстрая получила добавку, главная её не видит.
        let sent = fp.requests();
        assert!(sent[0].system.starts_with("SYS\n"));
        assert!(sent[0].system.ends_with(FAST_NOTE));
    }

    #[test]
    fn an_interrupted_fast_try_is_not_handed_to_main() {
        let (mut t, _, mp) = pair(
            text_script(ms(500), "open a\n", (1, 1)),
            text_script(ms(5), "say main\n", (2, 2)),
        );
        t.start(&fast_req("открой")).unwrap();
        t.interrupt();
        let _ = collect(&mut t);
        assert_eq!(mp.starts(), 0);
    }

    #[test]
    fn complex_tier_skips_fast_entirely() {
        let (mut t, fp, mp) = pair(
            text_script(ms(5), "open a\n", (1, 1)),
            text_script(ms(5), "say main\n", (2, 2)),
        );
        t.start(&BrainRequest::new("SYS", "сложная фраза")).unwrap();
        let (text, _) = collect(&mut t);
        assert_eq!(text, "say main\n");
        assert_eq!((fp.starts(), mp.starts()), (0, 1));
        assert_eq!(mp.requests()[0].system, "SYS");
    }

    #[test]
    fn escalate_word_hands_the_turn_to_main_and_counts_both_spends() {
        let (mut t, fp, mp) = pair(
            text_script(ms(5), "escalate\n", (7, 1)),
            text_script(ms(5), "open chrome\nsay ok\n", (100, 10)),
        );
        t.start(&fast_req("сделай красиво")).unwrap();
        let (text, stats) = collect(&mut t);
        assert_eq!(text, "open chrome\nsay ok\n");
        let s = stats.unwrap();
        // Токены быстрой попытки прибавлены к итогу главной.
        assert_eq!((s.input_tokens, s.output_tokens), (107, 11));
        assert_eq!((fp.starts(), mp.starts()), (1, 1));
        assert_eq!(t.counts().escalated, 1);
        // Главная получила исходную систему без добавки.
        assert_eq!(mp.requests()[0].system, "SYS");
    }

    #[test]
    fn silent_fast_model_is_escalated_at_its_deadline() {
        let (mut t, fp, mp) = pair(
            vec![(ms(900), BrainEvent::TextDelta("open x\n".into()))],
            text_script(ms(5), "open chrome\n", (5, 5)),
        );
        t = t.fast_deadline(ms(60));
        t.start(&fast_req("открой хром")).unwrap();
        let t0 = Instant::now();
        let (text, _) = collect(&mut t);
        assert_eq!(text, "open chrome\n");
        assert!(t0.elapsed() < ms(600), "{:?}", t0.elapsed());
        assert_eq!((fp.starts(), fp.interrupts(), mp.starts()), (1, 1, 1));
        // Быстрая на отдыхе: следующий простой ход сразу идёт главной.
        t.start(&fast_req("открой хром")).unwrap();
        let _ = collect(&mut t);
        assert_eq!((fp.starts(), mp.starts()), (1, 2));
    }

    #[test]
    fn refusal_and_error_done_from_fast_escalate_without_text_leak() {
        let (mut t, _, mp) = pair(
            text_script(ms(5), "say Не могу этого сделать.\n", (1, 1)),
            text_script(ms(5), "open chrome\n", (5, 5)),
        );
        t.start(&fast_req("что-то")).unwrap();
        let (text, _) = collect(&mut t);
        assert_eq!(text, "open chrome\n", "отказ быстрой не должен просочиться");
        assert_eq!(mp.starts(), 1);

        let err = vec![(
            ms(5),
            BrainEvent::Done(TurnStats {
                is_error: true,
                error_kind: Some(ErrorKind::Overloaded),
                ..TurnStats::default()
            }),
        )];
        let (mut t, _, mp) = pair(err, text_script(ms(5), "open a\n", (1, 1)));
        t.start(&fast_req("открой а")).unwrap();
        assert_eq!(collect(&mut t).0, "open a\n");
        assert_eq!(mp.starts(), 1);
    }

    #[test]
    fn fast_that_cannot_start_falls_to_main() {
        let (f, _) = ScriptedBrain::fixed("haiku", Trust::Subscription, vec![]);
        let (m, mp) = ScriptedBrain::fixed(
            "main",
            Trust::Subscription,
            text_script(ms(5), "open a\n", (1, 1)),
        );
        let mut t = TieredBrain::new(Box::new(f.failing()), Box::new(m));
        t.start(&fast_req("открой а")).unwrap();
        assert_eq!(collect(&mut t).0, "open a\n");
        assert_eq!(mp.starts(), 1);
    }

    #[test]
    fn fast_system_prefix_is_byte_identical_across_turns() {
        let (mut t, fp, _) = pair(
            text_script(ms(2), "open a\n", (1, 1)),
            text_script(ms(2), "say x\n", (1, 1)),
        );
        for phrase in ["раз", "два", "три"] {
            t.start(&fast_req(phrase)).unwrap();
            let _ = collect(&mut t);
        }
        let sent = fp.requests();
        assert_eq!(sent.len(), 3);
        assert!(sent.windows(2).all(|w| w[0].system == w[1].system));
    }
}
