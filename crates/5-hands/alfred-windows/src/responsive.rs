//! «Отвечает ли окно?» — общая защита всех пачек ввода (мышь, текст, клавиши).
//!
//! Ввод идёт пачками (`SendInput`), а программа разбирает их в своём темпе. Если слать не
//! глядя, очередь растёт и окно «не отвечает» (так было с Paint при тысячах точек в секунду).
//! Поэтому после каждой пачки: спросить окно ([`responds`]), скормить ответ [`Pacer`] и выждать
//! возвращённую паузу. Окно не успевает слишком долго — [`Verdict::Stop`], вызывающий отпускает
//! кнопку и честно сообщает. Никаких имён программ: работает для любого окна.
//!
//! `Pacer` и `RepeatGap` — чистая логика (проверяется без Windows); Win32 только в `sys/responsive.rs`.

pub use alfred_desktop::Responsiveness;

/// Предел одной проверки отзывчивости, мс.
pub const PROBE_MS: u32 = 100;
/// Сообщение об остановке: окно не успевает за вводом.
pub const STALL_MSG: &str = "программа не успевает";

/// Пауза между пачками: нижний и верхний предел, мс. Нижний — и есть потолок скорости ввода.
const MIN_PAUSE_MS: u64 = 4;
const MAX_PAUSE_MS: u64 = 400;
/// Ответ быстрее этого — окно справляется (пауза медленно сокращается), медленнее второго
/// порога — не справляется (пауза растёт).
const FAST_MS: u64 = 10;
const SLOW_MS: u64 = 30;
/// Сколько подряд окно может быть зависшим / медленным до остановки, мс.
const HUNG_LIMIT_MS: u64 = 5_000;
const SLOW_LIMIT_MS: u64 = 15_000;
/// Одинаковое сочетание клавиш подряд не чаще 5 раз в секунду (повторный «отменить» и т. п.).
const REPEAT_GAP_MS: u64 = 200;
/// Стрелки и листание только водят курсором: повторяются, как у зажатой клавиши.
const WALK_GAP_MS: u64 = 30;

/// Решение по ходу ввода.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Продолжать.
    Ok,
    /// Остановиться: причина для хозяина.
    Stop(&'static str),
}

/// Темп ввода: растёт при медленных ответах окна, медленно сокращается при быстрых.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(clippy::struct_field_names)]
pub struct Pacer {
    pause_ms: u64,
    hung_ms: u64,
    slow_ms: u64,
}

impl Default for Pacer {
    fn default() -> Self {
        Self::new()
    }
}

impl Pacer {
    /// Начальный темп: минимальная пауза, счётчики зависания пусты.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            pause_ms: MIN_PAUSE_MS,
            hung_ms: 0,
            slow_ms: 0,
        }
    }

    /// Текущая пауза перед следующей пачкой, мс.
    #[must_use]
    pub const fn pause_ms(&self) -> u64 {
        self.pause_ms
    }

    /// Учесть ответ окна после пачки; вернуть паузу перед следующей, мс.
    pub fn feed(&mut self, r: Responsiveness) -> u64 {
        let spent = r.latency_ms.saturating_add(self.pause_ms);
        if r.hung {
            self.hung_ms = self.hung_ms.saturating_add(spent);
        } else {
            self.hung_ms = 0;
        }
        if r.hung || r.latency_ms > SLOW_MS {
            self.slow_ms = self.slow_ms.saturating_add(spent);
            self.pause_ms = self
                .pause_ms
                .saturating_mul(2)
                .saturating_add(r.latency_ms)
                .clamp(MIN_PAUSE_MS, MAX_PAUSE_MS);
        } else {
            self.slow_ms = 0;
            if r.latency_ms <= FAST_MS {
                let step = (self.pause_ms / 8).max(1);
                self.pause_ms = self.pause_ms.saturating_sub(step).max(MIN_PAUSE_MS);
            }
        }
        self.pause_ms
    }

    /// Можно ли продолжать: окно зависло больше 5 с подряд или долго остаётся медленным.
    #[must_use]
    pub const fn verdict(&self) -> Verdict {
        if self.hung_ms > HUNG_LIMIT_MS || self.slow_ms > SLOW_LIMIT_MS {
            Verdict::Stop(STALL_MSG)
        } else {
            Verdict::Ok
        }
    }
}

/// Одно и то же сочетание подряд уходит не чаще положенного: сколько ждать перед отправкой.
#[derive(Debug, Default)]
pub struct RepeatGap {
    last: Option<(Box<str>, u64)>,
}

impl RepeatGap {
    /// Сколько миллисекунд выждать перед `key` в момент `now_ms`; момент отправки запоминается.
    /// `walks`: клавиша только водит курсором.
    pub fn wait_ms(&mut self, key: &str, walks: bool, now_ms: u64) -> u64 {
        let gap = if walks { WALK_GAP_MS } else { REPEAT_GAP_MS };
        let wait = match &self.last {
            Some((k, at)) if &**k == key => (at + gap).saturating_sub(now_ms),
            _ => 0,
        };
        self.last = Some((key.into(), now_ms + wait));
        wait
    }
}

/// Спросить окно `handle` (число из `WindowRef::handle`): за сколько ответило, не зависло ли.
/// `timeout_ms` не больше [`PROBE_MS`].
#[cfg(windows)]
#[must_use]
pub fn responds(handle: u64, timeout_ms: u32) -> Responsiveness {
    let p = crate::sys::responsive::probe(handle, timeout_ms.min(PROBE_MS));
    Responsiveness {
        latency_ms: p.latency_ms,
        hung: p.hung,
    }
}

/// Ждать, пока окно ответит быстро (не зависло и укладывается в порог), не дольше `max_s` секунд.
/// `true` — окно отзывчиво.
#[cfg(windows)]
#[must_use]
pub fn wait_until_responsive(handle: u64, max_s: u64) -> bool {
    let start = std::time::Instant::now();
    loop {
        let r = responds(handle, PROBE_MS);
        if !r.hung && r.latency_ms <= SLOW_MS {
            return true;
        }
        if start.elapsed().as_secs() >= max_s {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// Шаг после пачки ввода: проверить окно, учесть в `pacer`, выждать паузу. `Err` — остановиться
/// (окно не успевает); вызывающий отпускает зажатое и возвращает ошибку.
///
/// # Errors
/// [`STALL_MSG`], когда окно зависло или остаётся медленным слишком долго.
#[cfg(windows)]
pub fn pace(pacer: &mut Pacer, handle: u64) -> Result<(), &'static str> {
    let pause = pacer.feed(responds(handle, PROBE_MS));
    if let Verdict::Stop(why) = pacer.verdict() {
        return Err(why);
    }
    std::thread::sleep(std::time::Duration::from_millis(pause));
    Ok(())
}

/// Перед отправкой сочетания: если такое же ушло только что, подождать.
#[cfg(windows)]
pub(crate) fn pace_repeat(chord: &crate::chord::Chord) {
    use std::sync::{LazyLock, Mutex, PoisonError};
    use std::time::Instant;
    static GAP: LazyLock<Mutex<RepeatGap>> = LazyLock::new(Mutex::default);
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    let now = u64::try_from(START.elapsed().as_millis()).unwrap_or(u64::MAX);
    let wait = GAP.lock().unwrap_or_else(PoisonError::into_inner).wait_ms(
        &format!("{chord:?}"),
        chord.walks(),
        now,
    );
    if wait > 0 {
        std::thread::sleep(std::time::Duration::from_millis(wait));
    }
}

/// Номер последнего завершённого шага работы (мазка): ставит тот, кто работает, читает монитор.
#[cfg(windows)]
pub static STEP: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Итог наблюдения за окном.
#[cfg(windows)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WatchReport {
    /// Проверок сделано.
    pub probes: u32,
    /// Самая долгая непрерывная пауза ответа (окно не ответило за [`PROBE_MS`] или зависло), мс.
    pub longest_pause_ms: u64,
    /// Номер шага, на котором эта пауза началась.
    pub pause_step: usize,
    /// Сколько проверок нашли окно зависшим (`IsHungAppWindow`).
    pub hung_probes: u32,
    /// Самый долгий ответ одной проверки, мс.
    pub worst_latency_ms: u64,
}

/// Монитор ответа окна: раз в 100 мс шлёт пустое сообщение с ограничением и спрашивает систему,
/// не зависло ли окно. Работает в своём потоке до [`Watch::stop`].
#[cfg(windows)]
pub struct Watch {
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    thread: Option<std::thread::JoinHandle<WatchReport>>,
}

#[cfg(windows)]
impl Watch {
    /// Начать наблюдать за окном `handle`.
    #[must_use]
    pub fn start(handle: u64) -> Self {
        use std::sync::atomic::Ordering;
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = std::sync::Arc::clone(&stop);
        let thread = std::thread::spawn(move || {
            let mut rep = WatchReport::default();
            let mut span: Option<(std::time::Instant, usize)> = None;
            while !flag.load(Ordering::Relaxed) {
                let t0 = std::time::Instant::now();
                let r = responds(handle, PROBE_MS);
                rep.probes += 1;
                rep.worst_latency_ms = rep.worst_latency_ms.max(r.latency_ms);
                rep.hung_probes += u32::from(r.hung);
                let slow = r.hung || r.latency_ms >= u64::from(PROBE_MS);
                if slow {
                    let (began, at_step) = *span.get_or_insert((t0, STEP.load(Ordering::Relaxed)));
                    let len = u64::try_from(began.elapsed().as_millis()).unwrap_or(u64::MAX);
                    if len > rep.longest_pause_ms {
                        rep.longest_pause_ms = len;
                        rep.pause_step = at_step;
                    }
                } else {
                    span = None;
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            rep
        });
        Self {
            stop,
            thread: Some(thread),
        }
    }

    /// Закончить наблюдение и получить итог.
    pub fn stop(mut self) -> WatchReport {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        self.thread
            .take()
            .and_then(|t| t.join().ok())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alfred_desktop::{Desktop, FakeDesktop};
    use alfred_domain::WindowRef;

    fn r(latency_ms: u64, hung: bool) -> Responsiveness {
        Responsiveness { latency_ms, hung }
    }

    #[test]
    fn slow_latency_grows_the_pause() {
        let mut p = Pacer::new();
        let a = p.feed(r(80, false));
        let b = p.feed(r(80, false));
        assert!(a > MIN_PAUSE_MS && b > a, "{a} {b}");
        for _ in 0..20 {
            p.feed(r(90, false));
        }
        assert_eq!(p.pause_ms(), MAX_PAUSE_MS);
    }

    #[test]
    fn fast_latency_shrinks_the_pause_slowly() {
        let mut p = Pacer::new();
        for _ in 0..5 {
            p.feed(r(80, false));
        }
        let high = p.pause_ms();
        let after_one = p.feed(r(1, false));
        assert!(
            after_one < high && after_one > high / 2,
            "{high} {after_one}"
        );
        for _ in 0..200 {
            p.feed(r(1, false));
        }
        assert_eq!(p.pause_ms(), MIN_PAUSE_MS);
        assert_eq!(p.verdict(), Verdict::Ok);
    }

    #[test]
    fn hung_longer_than_five_seconds_stops() {
        let mut p = Pacer::new();
        let mut spent = 0;
        while p.verdict() == Verdict::Ok {
            spent += u64::from(PROBE_MS) + p.pause_ms();
            p.feed(r(100, true));
            assert!(spent < 10_000, "не остановились");
        }
        assert_eq!(p.verdict(), Verdict::Stop(STALL_MSG));
        assert!(spent > HUNG_LIMIT_MS);
    }

    #[test]
    fn a_short_hang_is_forgiven() {
        let mut p = Pacer::new();
        p.feed(r(100, true));
        p.feed(r(100, true));
        p.feed(r(2, false));
        assert_eq!(p.verdict(), Verdict::Ok);
    }

    #[test]
    fn busy_but_alive_window_is_not_called_hung() {
        // Окно не успевает за предел пробы (латентность = PROBE_MS), но система его зависшим
        // не считает: ждём дольше пяти секунд, остановка только по общему пределу медленности.
        let mut p = Pacer::new();
        let mut spent = 0;
        while spent <= HUNG_LIMIT_MS + 1_000 {
            spent += u64::from(PROBE_MS) + p.feed(r(u64::from(PROBE_MS), false));
        }
        assert_eq!(p.verdict(), Verdict::Ok);
    }

    #[test]
    fn staying_slow_for_long_stops() {
        let mut p = Pacer::new();
        for _ in 0..200 {
            p.feed(r(90, false));
        }
        assert_eq!(p.verdict(), Verdict::Stop(STALL_MSG));
    }

    #[test]
    fn same_chord_is_capped_at_five_per_second() {
        let mut g = RepeatGap::default();
        assert_eq!(g.wait_ms("ctrl+z", false, 1000), 0);
        assert_eq!(g.wait_ms("ctrl+z", false, 1010), 190);
        // Второй повтор считается от момента фактической отправки первого (1200).
        assert_eq!(g.wait_ms("ctrl+z", false, 1200), 200);
        assert_eq!(g.wait_ms("ctrl+y", false, 1200), 0);
        assert_eq!(g.wait_ms("ctrl+z", false, 5000), 0);
        // Стрелка только водит курсором.
        assert_eq!(g.wait_ms("down", true, 5000), 0);
        assert_eq!(g.wait_ms("down", true, 5000), 30);
    }

    #[test]
    fn fake_slow_window_drives_the_pacer_to_stop() {
        let desk = FakeDesktop::new();
        let slow = WindowRef { handle: 7, pid: 1 };
        let fine = WindowRef { handle: 8, pid: 1 };
        desk.set_responsiveness(slow, 100, true);
        let (mut a, mut b) = (Pacer::new(), Pacer::new());
        let mut chunks = 0;
        while a.verdict() == Verdict::Ok && chunks < 1000 {
            a.feed(desk.responsiveness(slow).unwrap_or_default());
            b.feed(desk.responsiveness(fine).unwrap_or_default());
            chunks += 1;
        }
        assert_eq!(a.verdict(), Verdict::Stop(STALL_MSG));
        assert_eq!(b.verdict(), Verdict::Ok);
        assert_eq!(b.pause_ms(), MIN_PAUSE_MS);
    }
}
