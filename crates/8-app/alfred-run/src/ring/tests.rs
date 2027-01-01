//! Звонок целиком: предел, отбой словом и что при этом цело. Динамик поддельный.

use std::sync::atomic::AtomicU64;

use alfred_ear::{Ear, FRAME, FakeRecognizer, VadConfig};

use super::*;
use crate::listen::{Ears, Heard, Queue};

/// Динамик, который считает удары.
#[derive(Clone, Default)]
struct Count(Arc<Mutex<(usize, usize)>>);

impl Horn for Count {
    fn play(&mut self, _pcm: &[i16]) {
        lock(&self.0).0 += 1;
    }
    fn stop(&mut self) {
        lock(&self.0).1 += 1;
    }
}

fn quiet_room() -> Around {
    Around {
        manner: Manner::default(),
        voice: None,
        busy: Box::new(|| false),
    }
}

/// Звонок, у которого каждый взгляд на часы это полсекунды.
fn quick(horn: &Count) -> (Ring, Arc<Mutex<Vec<RingNews>>>) {
    let (start, looks) = (Instant::now(), AtomicU64::new(0));
    let clock = move || start + Duration::from_millis(500 * looks.fetch_add(1, Ordering::Relaxed));
    let horn = horn.clone();
    let open = move || Some(Box::new(horn.clone()) as Box<dyn Horn>);
    let ring = Ring::with_time(
        quiet_room(),
        Box::new(open),
        Box::new(clock),
        Duration::ZERO,
    );
    let news = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&news);
    ring.said(move |n| lock(&log).push(n.clone()));
    (ring, news)
}

fn wait_for(what: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !what() {
        assert!(Instant::now() < end, "не дождались");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn nobody_answers_and_after_two_minutes_it_gives_up() {
    let horn = Count::default();
    let (ring, news) = quick(&horn);
    ring.start(RingWhat::Alarm, "Пора вставать");
    wait_for(|| lock(&news).len() == 2);
    let started = RingNews::Started {
        what: RingWhat::Alarm,
        text: "Пора вставать".into(),
    };
    assert_eq!(*lock(&news), [started, RingNews::Missed]);
    wait_for(|| lock(&horn.0).1 == 1);
    assert_eq!(lock(&horn.0).0, 60, "два раза в четыре секунды");
    assert!(!ring.is_on() && !ring.hush(), "гасить уже нечего");
}

#[test]
fn strikes_grow_wait_for_a_voice_and_stay_soft_in_a_game() {
    let t0 = Instant::now();
    let at = |ms: u64| t0 + Duration::from_millis(ms);
    let mut s = Strikes::new(t0);
    assert_eq!(s.next(at(0), false, false), Act::Strike);
    assert!((s.level(false) - QUIET).abs() < f32::EPSILON);
    assert!(s.level(false) > QUIET);
    assert!((s.level(true) - QUIET).abs() < f32::EPSILON, "игра");
    assert_eq!(s.next(at(1_900), false, false), Act::Wait);
    // Хозяин говорит: удар ждёт четыре секунды и дальше звучит поверх.
    assert_eq!(s.next(at(2_000), false, true), Act::Wait);
    assert_eq!(s.next(at(5_900), false, true), Act::Wait);
    assert_eq!(s.next(at(6_000), false, true), Act::Strike);
    // Голос Альфреда звонок не перекрывает.
    assert_eq!(s.next(at(8_000), true, false), Act::Wait);
    assert_eq!(s.next(at(12_500), true, false), Act::Wait);
    assert_eq!(s.next(at(12_600), false, false), Act::Strike);
    for _ in 0..30 {
        assert!(s.level(false) <= LOUD);
    }
}

/// Фраза: тишина, голос, тишина дольше предела.
fn phrase() -> impl Iterator<Item = Vec<i16>> {
    let voice: Vec<i16> = (0..FRAME)
        .map(|i| if i % 32 < 16 { 6_000 } else { -6_000 })
        .collect();
    let frame = move |n: usize| match n {
        2..8 => voice.clone(),
        _ => vec![0; FRAME],
    };
    (0..16).map(frame)
}

fn ears_on(ring: &Ring, partial: &str, last: &str) -> Ears<FakeRecognizer> {
    let cfg = VadConfig {
        end_silence_ms: 100,
        ..VadConfig::default()
    };
    let rec = FakeRecognizer::new(&[partial, partial], Some(last));
    let mut ears = Ears::new(Ear::with_config(rec, cfg));
    ears.ring = Some(RingEar::new(ring.clone()));
    ears
}

/// Что слух отдал циклу: тексты и то, что фраза была о звонке.
fn heard(queue: &Queue) -> Vec<String> {
    crate::listen::lock(queue)
        .drain(..)
        .filter_map(|h| match h {
            Heard::HushedRing => Some("звонок".to_owned()),
            Heard::Event {
                event:
                    alfred_ear::EarEvent::Final { text }
                    | alfred_ear::EarEvent::Partial { text, stable: true },
                ..
            } => Some(text.into()),
            _ => None,
        })
        .collect()
}

/// «Стоп» во время звонка гасит только его: ход, который идёт рядом, не отменяется. А то же слово
/// без звонка отменяет.
#[test]
fn stop_over_the_ring_hushes_it_and_leaves_the_deed_alone() {
    let ring = Ring::new(quiet_room(), || Some(Box::<Count>::default()));
    ring.start(RingWhat::Timer, "Таймер сработал.");
    let mut ears = ears_on(&ring, "стоп", "Стоп!");
    let queue = Queue::default();
    let mut stop = false;
    for f in phrase() {
        stop |= ears.hear(&f, &queue);
    }
    assert!(!stop && !ring.is_on());
    assert_eq!(heard(&queue), ["звонок"]);
    for _ in 0..40 {
        ears.hear(&[0; FRAME], &queue);
    }
    for f in phrase() {
        stop |= ears.hear(&f, &queue);
    }
    assert!(stop, "звонка нет: это обычный «стоп»");
}

/// «Стоп, открой хром»: звонок смолк, а просьба идёт дальше. «Не выключай» его не гасит.
#[test]
fn a_wish_after_the_stop_goes_on_and_a_refusal_keeps_the_ring() {
    let ring = Ring::new(quiet_room(), || Some(Box::<Count>::default()));
    ring.start(RingWhat::Alarm, "Будильник");
    let queue = Queue::default();
    let mut no = ears_on(&ring, "не выключай", "Не выключай.");
    phrase().for_each(|f| assert!(!no.hear(&f, &queue)));
    assert!(ring.is_on());
    heard(&queue);
    // Так же начинает и телевизор: звонок ждёт конца фразы и гаснет, только если в ней больше ничего.
    let mut other = ears_on(&ring, "слышу", "Слышу, открой дверь.");
    phrase().for_each(|f| assert!(!other.hear(&f, &queue)));
    assert!(ring.is_on());
    assert_eq!(heard(&queue), ["Слышу, открой дверь."]);
    let mut his = ears_on(&ring, "слышу", "Слышу.");
    phrase().for_each(|f| assert!(!his.hear(&f, &queue)));
    assert!(!ring.is_on());
    assert_eq!(heard(&queue), ["звонок"]);
    ring.start(RingWhat::Alarm, "Будильник");
    let mut yes = ears_on(&ring, "стоп", "Стоп, открой хром.");
    phrase().for_each(|f| assert!(!yes.hear(&f, &queue)));
    assert!(!ring.is_on());
    assert_eq!(heard(&queue), ["Альфред, открой хром."]);
}

/// Звучит и голос Альфреда: «выключи» относится к обоим, поэтому дальше идёт обычный «стоп».
#[test]
fn an_answer_to_his_voice_stops_the_voice_too() {
    let final_of = |text: &str| alfred_ear::EarEvent::Final { text: text.into() };
    let ring = Ring::new(quiet_room(), || Some(Box::<Count>::default()));
    let mut ear = RingEar::new(ring.clone());
    ring.start(RingWhat::Alarm, "Будильник");
    assert_eq!(
        ear.sift(final_of("да выключи"), 320, true),
        Sifted::Rest(final_of("стоп"))
    );
    assert!(!ring.is_on());
    // Звонка давно нет: слова снова обычные.
    assert_eq!(
        ear.sift(final_of("да выключи"), 640, true),
        Sifted::Pass(final_of("да выключи"))
    );
}
