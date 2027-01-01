//! Подписки на события окон в ходе: делаются в отдельном потоке и никого не ждут.
//!
//! Подписка UI Automation на окно занимает до секунды (измерено на Блокноте, Chrome,
//! Проводнике), а первый снимок без неё — десятки миллисекунд. Поэтому действие и снимок
//! сначала делают своё дело, а подписку заказывают у отдельного потока и идут дальше:
//! - пока подписка не подтверждена, снимок окна считается свежим [`UNCONFIRMED_TTL`];
//! - подтвердилась — поколение событий прибавляется (всё, что построено до подписки, могло
//!   пропустить событие), и дальше снимок живёт [`CONFIRMED_TTL`], пока события его не отменят;
//! - ход кончился — подписки снимаются тем же потоком, а позднее подтверждение прошлого хода
//!   отбрасывается по номеру эпохи.
//!
//! Модуль без COM и `unsafe`: настоящая подписка приходит как [`Backend`], в тестах — поддельная.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

/// Сколько живёт снимок окна, пока подписка не подтверждена (дешёвая проверка по времени).
pub(crate) const UNCONFIRMED_TTL: Duration = Duration::from_millis(250);
/// Сколько живёт снимок окна под подтверждённой подпиской (страховка на случай потерянного события).
pub(crate) const CONFIRMED_TTL: Duration = Duration::from_millis(1500);

/// Достоверен ли снимок: поколение то же и возраст в пределах срока своего режима.
pub(crate) fn cache_trusted(confirmed: bool, same_generation: bool, age: Duration) -> bool {
    let ttl = if confirmed {
        CONFIRMED_TTL
    } else {
        UNCONFIRMED_TTL
    };
    same_generation && age < ttl
}

/// Настоящая подписка: живёт и работает только в потоке подписок.
pub(crate) trait Backend {
    /// Подписаться на окно. Ложь — не вышло.
    fn watch(&mut self, hwnd: u64) -> bool;
    /// Снять все подписки.
    fn clear(&mut self);
}

enum Msg {
    Watch { hwnd: u64, epoch: u64 },
    Clear,
}

#[derive(Default)]
struct State {
    /// Номер хода (меняется на каждом начале и конце): отсеивает опоздавшие подтверждения.
    epoch: u64,
    on: bool,
    /// Окна, на которые подписка уже заказана в этом ходу.
    requested: Vec<u64>,
    /// Окна, на которые подписка подтверждена.
    confirmed: Vec<u64>,
    /// Поток подписок, если уже запущен.
    tx: Option<Sender<Msg>>,
}

/// Заказчик подписок: все методы быстрые и не ждут ни подписки, ни потока.
pub(crate) struct Watcher<B> {
    init: fn() -> Option<B>,
    /// Вызывается потоком подписок после подтверждения (прибавить поколение событий).
    on_confirm: fn(),
    state: Mutex<State>,
    /// Есть ли подписки, которые надо снять: покой не будит поток зря.
    live: AtomicBool,
}

impl<B: Backend + 'static> Watcher<B> {
    /// Пустой заказчик; поток появится при первом заказе.
    pub(crate) const fn new(init: fn() -> Option<B>, on_confirm: fn()) -> Self {
        Self {
            init,
            on_confirm,
            state: Mutex::new(State {
                epoch: 0,
                on: false,
                requested: Vec::new(),
                confirmed: Vec::new(),
                tx: None,
            }),
            live: AtomicBool::new(false),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Начался ход: заказы и подтверждения прошлого хода недействительны.
    pub(crate) fn begin_turn(&self) {
        let mut s = self.lock();
        s.epoch += 1;
        s.on = true;
        s.requested.clear();
        s.confirmed.clear();
    }

    /// Кончился ход: подписки снимает поток, здесь только заказ (без ожидания).
    pub(crate) fn end_turn(&self) {
        let mut s = self.lock();
        s.epoch += 1;
        s.on = false;
        s.requested.clear();
        s.confirmed.clear();
        if self.live.swap(false, Ordering::AcqRel)
            && let Some(tx) = &s.tx
        {
            let _ = tx.send(Msg::Clear);
        }
    }

    /// Идёт ли ход.
    #[cfg(test)]
    pub(crate) fn turn_on(&self) -> bool {
        self.lock().on
    }

    /// Подтверждена ли подписка на окно в этом ходу.
    pub(crate) fn confirmed(&self, hwnd: u64) -> bool {
        let s = self.lock();
        s.on && s.confirmed.contains(&hwnd)
    }

    /// Заказать подписку на окно: один раз за ход на окно, без ожидания. Ничего не делает
    /// вне хода.
    pub(crate) fn request(&'static self, hwnd: u64) {
        let mut s = self.lock();
        if !s.on || s.requested.contains(&hwnd) {
            return;
        }
        if s.tx.is_none() {
            let (tx, rx) = mpsc::channel();
            // Поток живёт до конца процесса и спит на канале: покой ничего не стоит.
            if std::thread::Builder::new()
                .name("uia-events".into())
                .spawn(move || self.run(&rx))
                .is_err()
            {
                return;
            }
            s.tx = Some(tx);
        }
        let epoch = s.epoch;
        if let Some(tx) = &s.tx
            && tx.send(Msg::Watch { hwnd, epoch }).is_ok()
        {
            s.requested.push(hwnd);
            self.live.store(true, Ordering::Release);
        }
    }

    fn run(&self, rx: &mpsc::Receiver<Msg>) {
        let Some(mut backend) = (self.init)() else {
            return;
        };
        while let Ok(msg) = rx.recv() {
            match msg {
                Msg::Clear => backend.clear(),
                Msg::Watch { hwnd, epoch } => {
                    if self.lock().epoch != epoch {
                        continue;
                    }
                    // Долгий вызов: замок не держим.
                    if !backend.watch(hwnd) {
                        continue;
                    }
                    let mut s = self.lock();
                    if s.epoch == epoch {
                        // Сначала новое поколение: иначе старый снимок на миг сошёл бы за верный.
                        (self.on_confirm)();
                        s.confirmed.push(hwnd);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU32;
    use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
    use std::time::Instant;

    static CONFIRMS: AtomicU32 = AtomicU32::new(0);
    fn count_confirm() {
        CONFIRMS.fetch_add(1, Ordering::SeqCst);
    }

    /// Поддельная подписка: каждый вызов ждёт «разрешения» из канала, как настоящая секунду.
    struct Slow {
        gate: Receiver<()>,
        done: SyncSender<u64>,
    }
    impl Backend for Slow {
        fn watch(&mut self, hwnd: u64) -> bool {
            let _ = self.gate.recv();
            let _ = self.done.send(hwnd);
            true
        }
        fn clear(&mut self) {}
    }

    fn leak(init: fn() -> Option<Slow>) -> &'static Watcher<Slow> {
        Box::leak(Box::new(Watcher::new(init, count_confirm)))
    }

    #[test]
    fn trust_depends_on_confirmation_generation_and_age() {
        let ms = Duration::from_millis;
        assert!(cache_trusted(false, true, ms(100)));
        assert!(!cache_trusted(false, true, ms(260)));
        assert!(cache_trusted(true, true, ms(1000)));
        assert!(!cache_trusted(true, true, ms(1600)));
        assert!(!cache_trusted(true, false, ms(0)));
        assert!(!cache_trusted(false, false, ms(0)));
    }

    #[test]
    fn request_never_waits_for_the_subscription() {
        static GATE: Mutex<Option<Slow>> = Mutex::new(None);
        let (gate_tx, gate_rx) = sync_channel::<()>(4);
        let (done_tx, done_rx) = sync_channel::<u64>(4);
        *GATE.lock().unwrap_or_else(PoisonError::into_inner) = Some(Slow {
            gate: gate_rx,
            done: done_tx,
        });
        let w = leak(|| GATE.lock().ok()?.take());
        w.begin_turn();
        let t = Instant::now();
        w.request(7);
        w.request(7);
        assert!(t.elapsed() < Duration::from_millis(100), "заказ не ждёт");
        assert!(
            !w.confirmed(7),
            "пока подписка не прошла, она не подтверждена"
        );
        // Подписка проходит в своём потоке; после неё окно подтверждено, поколение прибавлено.
        let before = CONFIRMS.load(Ordering::SeqCst);
        gate_tx.send(()).unwrap_or(());
        assert_eq!(done_rx.recv_timeout(Duration::from_secs(5)), Ok(7));
        let t = Instant::now();
        while !w.confirmed(7) && t.elapsed() < Duration::from_secs(5) {
            std::thread::yield_now();
        }
        assert!(w.confirmed(7));
        assert!(CONFIRMS.load(Ordering::SeqCst) > before);
        // Повторный заказ того же окна в том же ходу подписку не повторяет.
        w.request(7);
        assert!(done_rx.recv_timeout(Duration::from_millis(100)).is_err());
        // Конец хода сбрасывает подтверждение.
        w.end_turn();
        assert!(!w.confirmed(7));
        assert!(!w.turn_on());
    }

    #[test]
    fn late_confirmation_of_a_finished_turn_is_dropped() {
        static GATE: Mutex<Option<Slow>> = Mutex::new(None);
        let (gate_tx, gate_rx) = sync_channel::<()>(4);
        let (done_tx, done_rx) = sync_channel::<u64>(4);
        *GATE.lock().unwrap_or_else(PoisonError::into_inner) = Some(Slow {
            gate: gate_rx,
            done: done_tx,
        });
        let w = leak(|| GATE.lock().ok()?.take());
        w.begin_turn();
        w.request(9);
        w.end_turn();
        w.begin_turn();
        gate_tx.send(()).unwrap_or(());
        // Поток заказ прошлого хода отбросил ещё до подписки или после — подтверждения нет.
        let _ = done_rx.recv_timeout(Duration::from_millis(300));
        std::thread::sleep(Duration::from_millis(50));
        assert!(
            !w.confirmed(9),
            "подтверждение прошлого хода не засчитывается"
        );
    }

    #[test]
    fn request_outside_a_turn_does_nothing() {
        let w = leak(|| None);
        w.request(1);
        assert!(!w.confirmed(1));
        assert!(!w.turn_on());
    }
}
