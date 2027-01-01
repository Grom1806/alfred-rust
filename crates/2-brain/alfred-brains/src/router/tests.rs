//! Тесты маршрутизатора мозгов.

use super::*;
use alfred_claude::TurnStats;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

struct FakeClock {
    base: Instant,
    offset: AtomicU64,
}
impl FakeClock {
    fn advance(&self, d: Duration) {
        self.offset.fetch_add(d.as_secs(), Ordering::Relaxed);
    }
}
impl Clock for FakeClock {
    fn now(&self) -> Instant {
        self.base + Duration::from_secs(self.offset.load(Ordering::Relaxed))
    }
}

struct Fake {
    name: &'static str,
    trust: Trust,
    fail_start: bool,
    events: VecDeque<BrainEvent>,
    starts: Arc<AtomicUsize>,
}
impl Brain for Fake {
    fn start(&mut self, _: &BrainRequest) -> Result<(), ModelError> {
        self.starts.fetch_add(1, Ordering::Relaxed);
        if self.fail_start {
            Err(ModelError::MissingKey("K".into()))
        } else {
            Ok(())
        }
    }
    fn next_event(&mut self, timeout: Duration) -> Option<BrainEvent> {
        if let Some(e) = self.events.pop_front() {
            return Some(e);
        }
        std::thread::sleep(timeout.min(Duration::from_millis(5)));
        None
    }
    fn interrupt(&mut self) {}
    fn info(&self) -> ModelInfo {
        ModelInfo {
            name: self.name.into(),
            trust: self.trust,
            ctx_tokens: 1,
        }
    }
}

fn err_done(k: ErrorKind) -> BrainEvent {
    BrainEvent::Done(TurnStats {
        is_error: true,
        error_kind: Some(k),
        ..TurnStats::default()
    })
}
fn ok_done() -> BrainEvent {
    BrainEvent::Done(TurnStats::default())
}
fn fake(
    name: &'static str,
    trust: Trust,
    events: Vec<BrainEvent>,
) -> (Box<dyn Brain>, Arc<AtomicUsize>) {
    let starts = Arc::new(AtomicUsize::new(0));
    let f = Fake {
        name,
        trust,
        fail_start: false,
        events: events.into(),
        starts: Arc::clone(&starts),
    };
    (Box::new(f), starts)
}
fn drain(r: &mut BrainRouter) -> Vec<BrainEvent> {
    let mut v = Vec::new();
    while let Some(e) = r.next_event(Duration::from_millis(300)) {
        let end = matches!(e, BrainEvent::Done(_));
        v.push(e);
        if end {
            break;
        }
    }
    v
}
fn req() -> BrainRequest {
    BrainRequest::new("s", "u")
}

#[test]
fn rate_limit_before_text_falls_to_next_and_reports_switch() {
    let (a, _) = fake(
        "A",
        Trust::Subscription,
        vec![err_done(ErrorKind::RateLimited)],
    );
    let (b, _) = fake(
        "B",
        Trust::Subscription,
        vec![BrainEvent::TextDelta("open x".into()), ok_done()],
    );
    let mut r = BrainRouter::new(vec![a, b]);
    assert!(r.start(&req()).is_ok());
    let ev = drain(&mut r);
    assert_eq!(ev[0], BrainEvent::TextDelta("open x".into()));
    assert_eq!(r.take_switches(), vec![("A".into(), "B".into())]);
    assert_eq!(r.active_name().as_deref(), Some("B"));
}

#[test]
fn our_own_interrupt_does_not_rest_the_provider() {
    let (a, a_starts) = fake(
        "A",
        Trust::Subscription,
        vec![err_done(ErrorKind::Other), BrainEvent::Text("x".into())],
    );
    let mut r = BrainRouter::new(vec![a]);
    assert!(r.start(&req()).is_ok());
    r.interrupt();
    // Хвост прерванного хода приходит как есть, отказом провайдера не считается.
    assert_eq!(drain(&mut r), vec![err_done(ErrorKind::Other)]);
    assert!(r.start(&req()).is_ok());
    assert_eq!(a_starts.load(Ordering::Relaxed), 2);
}

#[test]
fn a_big_answer_is_allowed_to_start_late() {
    let (a, _) = fake("A", Trust::Subscription, vec![]);
    let mut r = BrainRouter::new(vec![a]).first_token_timeout(Duration::from_millis(10));
    let mut q = req();
    q.max_tokens = Some(32_000);
    assert!(r.start(&q).is_ok());
    assert_eq!(r.next_event(Duration::from_millis(60)), None);
    assert_eq!(r.active_name().as_deref(), Some("A"));
}

#[test]
fn switched_event_is_visible_in_routed_stream() {
    let (a, _) = fake(
        "A",
        Trust::Subscription,
        vec![BrainEvent::Closed, BrainEvent::Closed],
    );
    let (b, _) = fake("B", Trust::Local, vec![BrainEvent::Text("done".into())]);
    let mut r = BrainRouter::new(vec![a, b]);
    assert!(r.start(&req()).is_ok());
    assert_eq!(
        r.next_routed(Duration::from_millis(200)),
        Some(RoutedEvent::Switched {
            from: "A".into(),
            to: "B".into()
        })
    );
}

#[test]
fn one_quick_break_is_retried_without_switching() {
    let (a, a_starts) = fake(
        "A",
        Trust::Subscription,
        vec![
            BrainEvent::Closed,
            BrainEvent::Text("ok".into()),
            BrainEvent::Closed,
        ],
    );
    let (b, b_starts) = fake("B", Trust::Local, vec![]);
    let mut r = BrainRouter::new(vec![a, b]);
    assert!(r.start(&req()).is_ok());
    let wait = Duration::from_millis(200);
    assert_eq!(r.next_event(wait), Some(BrainEvent::Text("ok".into())));
    assert_eq!(r.take_switches().len(), 0);
    // Текст уже исполняется: второй обрыв повтора не даёт, отвечает следующий.
    assert_eq!(r.next_event(wait), Some(BrainEvent::Anew));
    assert_eq!(a_starts.load(Ordering::Relaxed), 2);
    assert_eq!(b_starts.load(Ordering::Relaxed), 1);
}

#[test]
fn rate_limit_cooldown_30_minutes() {
    let clock = Arc::new(FakeClock {
        base: Instant::now(),
        offset: AtomicU64::new(0),
    });
    let (a, a_starts) = fake(
        "A",
        Trust::Subscription,
        vec![err_done(ErrorKind::RateLimited)],
    );
    let (b, _) = fake(
        "B",
        Trust::Subscription,
        vec![
            BrainEvent::Text("x".into()),
            ok_done(),
            BrainEvent::Text("y".into()),
            ok_done(),
        ],
    );
    let mut r = BrainRouter::with_clock(vec![a, b], clock.clone());
    assert!(r.start(&req()).is_ok());
    drain(&mut r);
    assert_eq!(a_starts.load(Ordering::Relaxed), 1);
    // Второй ход: A ещё отдыхает и даже не запускается.
    assert!(r.start(&req()).is_ok());
    assert_eq!(a_starts.load(Ordering::Relaxed), 1);
    clock.advance(Duration::from_mins(29));
    assert!(r.start(&req()).is_ok());
    assert_eq!(a_starts.load(Ordering::Relaxed), 1);
    clock.advance(Duration::from_mins(2));
    assert!(r.start(&req()).is_ok());
    assert_eq!(a_starts.load(Ordering::Relaxed), 2);
}

#[test]
fn personal_requests_skip_free_cloud() {
    let (cloud, cloud_starts) = fake(
        "cloud",
        Trust::FreeCloud,
        vec![BrainEvent::Text("x".into())],
    );
    let (local, _) = fake("local", Trust::Local, vec![BrainEvent::Text("y".into())]);
    let mut r = BrainRouter::new(vec![cloud, local]);
    let mut q = req();
    q.contains_personal = true;
    assert!(r.start(&q).is_ok());
    assert_eq!(r.active_name().as_deref(), Some("local"));
    assert_eq!(cloud_starts.load(Ordering::Relaxed), 0);
    assert!(r.start(&req()).is_ok());
    assert_eq!(r.active_name().as_deref(), Some("cloud"));
}

#[test]
fn only_free_cloud_and_personal_means_no_provider() {
    let (cloud, _) = fake("cloud", Trust::FreeCloud, vec![]);
    let mut r = BrainRouter::new(vec![cloud]);
    let mut q = req();
    q.contains_personal = true;
    assert!(matches!(r.start(&q), Err(ModelError::NoProvider)));
}

#[test]
fn silence_for_first_token_timeout_falls_through() {
    let (a, _) = fake("A", Trust::Subscription, vec![]);
    let (b, _) = fake("B", Trust::Local, vec![BrainEvent::Text("ok".into())]);
    let mut r = BrainRouter::new(vec![a, b]).first_token_timeout(Duration::from_millis(40));
    assert!(r.start(&req()).is_ok());
    let e = r.next_event(Duration::from_secs(2));
    assert_eq!(e, Some(BrainEvent::Text("ok".into())));
    assert_eq!(r.take_switches().len(), 1);
}

/// Отказ посреди ответа: следующий отвечает заново и ведёт дальше, а заменить некем, так хозяин
/// слышит об отказе.
#[test]
fn a_break_in_the_middle_is_taken_over_anew() {
    let begun = BrainEvent::TextDelta("open a".into());
    for end in [err_done(ErrorKind::Overloaded), BrainEvent::Closed] {
        let (a, a_starts) = fake("A", Trust::Subscription, vec![begun.clone(), end.clone()]);
        let other = BrainEvent::TextDelta("open b".into());
        let (b, b_starts) = fake("B", Trust::Local, vec![other.clone(), ok_done()]);
        let mut r = BrainRouter::new(vec![a, b]);
        assert!(r.start(&req()).is_ok());
        let want = [begun.clone(), BrainEvent::Anew, other, ok_done()];
        assert_eq!(drain(&mut r), want);
        assert_eq!(r.take_switches(), vec![("A".into(), "B".into())]);
        // Следующий круг дела отказавшего уже не ждёт.
        assert!(r.start(&req()).is_ok());
        let starts = [&a_starts, &b_starts].map(|n| n.load(Ordering::Relaxed));
        assert_eq!(starts, [1, 2]);

        let (alone, _) = fake("A", Trust::Subscription, vec![begun.clone(), end.clone()]);
        let mut r = BrainRouter::new(vec![alone]);
        assert!(r.start(&req()).is_ok());
        assert_eq!(drain(&mut r), [begun.clone(), end]);
        assert!(r.start(&req()).is_ok(), "единственного ждать незачем");
    }
}

#[test]
fn start_error_falls_through_and_all_failed_returns_last_error() {
    let starts = Arc::new(AtomicUsize::new(0));
    let bad = Fake {
        name: "bad",
        trust: Trust::PaidKey,
        fail_start: true,
        events: VecDeque::new(),
        starts,
    };
    let (b, _) = fake("B", Trust::Subscription, vec![err_done(ErrorKind::Auth)]);
    let mut r = BrainRouter::new(vec![Box::new(bad), b]);
    assert!(r.start(&req()).is_ok());
    assert_eq!(r.active_name().as_deref(), Some("B"));
    let ev = drain(&mut r);
    assert!(
        matches!(ev.last(), Some(BrainEvent::Done(s)) if s.error_kind == Some(ErrorKind::Auth))
    );
}

#[test]
fn order_paid_never_first_and_main_leads() {
    use ProviderKind::*;
    assert_eq!(
        default_order(None),
        [
            ClaudeSubscription,
            ChatGptSubscription,
            FreeCloud,
            Local,
            PaidKey
        ]
    );
    assert_eq!(default_order(Some(PaidKey))[0], ClaudeSubscription);
    assert_eq!(
        *default_order(Some(PaidKey)).last().unwrap_or(&Local),
        PaidKey
    );
    assert_eq!(default_order(Some(Local))[..2], [Local, ClaudeSubscription]);
    let (p, _) = fake("paid", Trust::PaidKey, vec![]);
    let (c, _) = fake("claude", Trust::Subscription, vec![]);
    let names: Vec<_> = order_providers(Some(PaidKey), vec![(PaidKey, p), (ClaudeSubscription, c)])
        .iter()
        .map(|b| b.info().name)
        .collect();
    assert_eq!(names, ["claude".into(), "paid".into()] as [Box<str>; 2]);
}

/// Провайдер, который запоминает, что получил в `user`.
struct Spy {
    trust: Trust,
    seen: Arc<std::sync::Mutex<Vec<String>>>,
}
#[allow(clippy::unwrap_used)]
impl Brain for Spy {
    fn start(&mut self, r: &BrainRequest) -> Result<(), ModelError> {
        self.seen.lock().unwrap().push(r.user.clone());
        Ok(())
    }
    fn next_event(&mut self, _: Duration) -> Option<BrainEvent> {
        Some(ok_done())
    }
    fn interrupt(&mut self) {}
    fn info(&self) -> ModelInfo {
        ModelInfo {
            name: "spy".into(),
            trust: self.trust,
            ctx_tokens: 1,
        }
    }
}

#[test]
#[allow(clippy::unwrap_used)]
fn each_provider_gets_the_screen_view_that_fits_its_trust() {
    let paid = Arc::new(std::sync::Mutex::new(Vec::new()));
    let free = Arc::new(std::sync::Mutex::new(Vec::new()));
    let mut r = BrainRouter::new(vec![
        Box::new(Spy {
            trust: Trust::FreeCloud,
            seen: Arc::clone(&free),
        }),
        Box::new(Spy {
            trust: Trust::Subscription,
            seen: Arc::clone(&paid),
        }),
    ]);
    let rq = BrainRequest::new("s", "фраза").with_screen(crate::brain::ScreenText {
        full: "#1 кнопка «Секрет»".into(),
        image: None,
        redacted: "кнопок 1".into(),
    });
    assert!(r.start(&rq).is_ok());
    let free = free.lock().unwrap();
    assert_eq!(free.len(), 1);
    assert!(free[0].contains("кнопок 1") && !free[0].contains("Секрет"));
    // Подписка до хода не дошла: бесплатное облако ответило само.
    assert!(paid.lock().unwrap().is_empty());
}

/// Помнит беседу тот, кто её вёл. Пока главный отдыхал, отвечал запасной, а следующий ход снова
/// начнёт главный, и ему разговор надо пересказать. Гонка и быстрая модель, которая сдалась, отдают
/// следующий ход тоже не тому, кто отвечал.
#[test]
#[allow(clippy::unwrap_used)]
fn the_talk_is_recalled_only_by_the_one_who_led_it_and_goes_on() {
    use crate::fake::{ScriptedBrain, text_script};
    let brain = |name: &str, script| -> Box<dyn Brain> {
        Box::new(ScriptedBrain::fixed(name, Trust::Subscription, script).0)
    };
    let said = || text_script(Duration::ZERO, "say да\n", (1, 1));
    let limited = vec![(Duration::ZERO, err_done(ErrorKind::RateLimited))];
    let clock = Arc::new(FakeClock {
        base: Instant::now(),
        offset: AtomicU64::new(0),
    });
    let mut r = BrainRouter::with_clock(
        vec![brain("main", limited), brain("spare", said())],
        clock.clone(),
    );
    assert!(!r.recalls());
    r.start(&req()).unwrap();
    drain(&mut r);
    assert_eq!(r.active_name().as_deref(), Some("spare"));
    assert!(r.recalls());
    clock.advance(COOLDOWN_LIMIT);
    assert!(!r.recalls());

    let mut fast = req();
    fast.tier = Tier::Fast;
    for (script, ask, recalls) in [
        (said(), &fast, true),
        (said(), &req(), true),
        (
            text_script(Duration::ZERO, "escalate\n", (1, 1)),
            &fast,
            false,
        ),
    ] {
        let mut t = crate::TieredBrain::new(brain("fast", script), brain("main", said()));
        t.start(ask).unwrap();
        while !matches!(
            t.next_event(Duration::from_secs(2)),
            Some(BrainEvent::Done(_)) | None
        ) {}
        assert_eq!(t.recalls(), recalls);
    }
}

/// Конец дела и новая просьба доходят до каждого мозга под обёртками, а не только до того, кто вёл
/// ход: у остальных чужое могло остаться от брошенной догадки. Круг того же дела не трогает никого.
#[test]
#[allow(clippy::unwrap_used)]
fn the_end_of_a_deed_reaches_every_brain_under_the_wrappers() {
    let mut probes = Vec::new();
    let mut side = |name: &str| {
        let (b, probe) = crate::fake::ScriptedBrain::fixed(name, Trust::Subscription, Vec::new());
        probes.push(probe);
        Box::new(b) as Box<dyn Brain>
    };
    let race = crate::RaceBrain::new(side("a"), side("b")).unwrap();
    let main = BrainRouter::new(vec![side("main"), Box::new(race)]);
    let mut brain = crate::TieredBrain::new(side("fast"), Box::new(main));
    let told = || {
        probes
            .iter()
            .map(crate::fake::Probe::deeds)
            .collect::<Vec<_>>()
    };
    brain.deed_over();
    assert_eq!(told(), [1; 4]);
    let mut ask = BrainRequest::new("s", "u");
    brain.start(&ask).unwrap();
    let after = told();
    assert!(after.iter().all(|n| *n > 1), "{after:?}");
    ask.same_deed = true;
    brain.start(&ask).unwrap();
    assert_eq!(told(), after);
    // И отпустить память велят каждому: процесс мог остаться у любого.
    brain.rest();
    assert!(probes.iter().all(|p| p.rests() == 1));
}
