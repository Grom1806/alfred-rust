//! Рабочие потоки для рук: вызов UI Automation может повиснуть, поэтому он идёт не в
//! потоке хода, а в отдельном, а вызывающий ждёт ответ с пределом времени.
//!
//! Правила:
//! - у каждого потока своё состояние `S` (для COM — объект UI Automation), создаваемое
//!   прямо в нём: COM-объекты не гуляют между потоками;
//! - зависший вызов не отменить, поэтому по истечении срока он просто остаётся доделываться,
//!   а следующие команды получают другой поток (лениво создаётся);
//! - брошенный по сроку поток рабочим не считается: вместо него встаёт запасной, поэтому два
//!   зависших нажатия не останавливают остальное. Рабочих не больше [`MAX_WORKERS`], всех вместе
//!   не больше [`CEILING`]; отвис и оказался лишним, поток кончается;
//! - поток резервируется до отправки задачи, так что задача никогда не встаёт в очередь
//!   за зависшей и не выполнится «потом», когда хозяин уже закрыл диалог;
//! - рабочие заняты или потолок достигнут — команда не начинается вовсе ([`PoolFail::Busy`]).
//!
//! Модуль без COM и `unsafe`, поэтому проверяется тестами на любой ОС.

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Сколько потоков рук максимум: один рабочий и один запасной на случай зависания.
pub(crate) const MAX_WORKERS: usize = 2;

/// Сколько потоков вместе с зависшими: дальше виснет сама программа, и новые вызовы ей не помогут.
const CEILING: usize = 6;

/// Поток ждёт задачу.
const FREE: u8 = 0;
/// Идёт задача, ответа которой ждут.
const BUSY: u8 = 1;
/// Срок задачи вышел, а она ещё идёт.
const LATE: u8 = 2;

/// Как часто спрашивать живую программу, пока ждём её дольше обычного.
const MORE: Duration = Duration::from_millis(250);

/// Почему задача не дала ответа.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PoolFail {
    /// Срок вышел, задача ещё выполняется в фоне.
    Timeout,
    /// Все потоки заняты, задача не начата.
    Busy,
    /// Поток не смог подготовиться или умер.
    Dead,
}

/// Отправка ответа: выполняется после того, как поток уже объявлен свободным, чтобы
/// следующий вызов сразу после ответа не получил ложное «занято».
type Reply = Box<dyn FnOnce()>;
type Job<S> = Box<dyn FnOnce(&S) -> Reply + Send>;
/// Чем занята одна задача. Своя на каждую: опоздавший вызывающий не тронет следующую.
type Stage = Arc<AtomicU8>;

struct Worker<S> {
    tx: Sender<(Job<S>, Stage)>,
    stage: Stage,
}

impl<S> Worker<S> {
    fn is(&self, stage: u8) -> bool {
        self.stage.load(Ordering::Acquire) == stage
    }
}

/// Набор рабочих потоков с состоянием `S`, которое создаёт `init` внутри потока.
pub(crate) struct Pool<S> {
    init: fn() -> Option<S>,
    workers: Mutex<Vec<Worker<S>>>,
    max: usize,
    ceiling: usize,
}

impl<S: 'static> Pool<S> {
    /// Пустой набор; потоки появятся по требованию.
    pub(crate) const fn new(init: fn() -> Option<S>) -> Self {
        Self {
            init,
            workers: Mutex::new(Vec::new()),
            max: MAX_WORKERS,
            ceiling: CEILING,
        }
    }

    /// Набор из одного потока: одна задача за раз, пока она идёт, следующая не начинается.
    pub(crate) const fn single(init: fn() -> Option<S>) -> Self {
        Self {
            init,
            workers: Mutex::new(Vec::new()),
            max: 1,
            ceiling: 1,
        }
    }

    /// Выполнить `job` в свободном потоке и ждать ответ не дольше `deadline`.
    pub(crate) fn run<R, F>(&self, deadline: Duration, job: F) -> Result<R, PoolFail>
    where
        R: Send + 'static,
        F: FnOnce(&S) -> R + Send + 'static,
    {
        self.run_while(deadline, deadline, || false, job)
    }

    /// То же, но живую программу ждём дольше: после `deadline` спрашиваем `alive` и, пока ответ
    /// «да», ждём ещё, всего не дольше `limit`. Большое окно читается долго, и бросить чтение на
    /// полпути значило бы начать его заново во втором потоке.
    pub(crate) fn run_while<R, F>(
        &self,
        deadline: Duration,
        limit: Duration,
        alive: impl Fn() -> bool,
        job: F,
    ) -> Result<R, PoolFail>
    where
        R: Send + 'static,
        F: FnOnce(&S) -> R + Send + 'static,
    {
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        let boxed: Job<S> = Box::new(move |state: &S| {
            let result = job(state);
            Box::new(move || {
                // Вызывающий мог уже уйти по сроку; ответ тогда никому не нужен.
                let _ = reply_tx.send(result);
            })
        });
        let stage = self.dispatch(boxed)?;
        let began = Instant::now();
        let mut wait = deadline;
        loop {
            match reply_rx.recv_timeout(wait) {
                Ok(r) => return Ok(r),
                Err(RecvTimeoutError::Disconnected) => return Err(PoolFail::Dead),
                Err(RecvTimeoutError::Timeout) => {
                    wait = MORE.min(limit.saturating_sub(began.elapsed()));
                    if wait.is_zero() || !alive() {
                        // Успела кончиться: поток уже свободен, и отметка ему не нужна.
                        let _ =
                            stage.compare_exchange(BUSY, LATE, Ordering::AcqRel, Ordering::Acquire);
                        return Err(PoolFail::Timeout);
                    }
                }
            }
        }
    }

    /// Занять свободный поток (или создать) и отправить ему задачу.
    fn dispatch(&self, job: Job<S>) -> Result<Stage, PoolFail> {
        // Занимают потоки только здесь, под замком; сами они лишь освобождаются.
        let mut workers = self.workers.lock().unwrap_or_else(PoisonError::into_inner);
        if workers.iter().filter(|w| w.is(BUSY)).count() >= self.max {
            return Err(PoolFail::Busy);
        }
        let idx = match workers.iter().position(|w| w.is(FREE)) {
            Some(i) => i,
            None if workers.len() < self.ceiling => {
                workers.push(self.spawn()?);
                workers.len() - 1
            }
            None => return Err(PoolFail::Busy),
        };
        let stage: Stage = Arc::new(AtomicU8::new(BUSY));
        workers[idx].stage = Arc::clone(&stage);
        let sent = workers[idx].tx.send((job, Arc::clone(&stage)));
        // Отвисшие сверх нужного: без отправителя поток кончается сам.
        let mut extra = workers.len().saturating_sub(self.max);
        workers.retain(|w| {
            let drop_it = extra > 0 && w.is(FREE);
            extra -= usize::from(drop_it);
            !drop_it
        });
        sent.map(|()| stage).map_err(|_| PoolFail::Dead)
    }

    fn spawn(&self) -> Result<Worker<S>, PoolFail> {
        let (tx, rx) = mpsc::channel::<(Job<S>, Stage)>();
        let init = self.init;
        std::thread::Builder::new()
            .name("alfred-hands".into())
            .spawn(move || {
                // Не получилось подготовиться — задачи отбрасываются (вызывающий увидит
                // `Dead`), а поток остаётся свободным и пробует снова на следующей.
                let mut state = init();
                while let Ok((job, stage)) = rx.recv() {
                    if state.is_none() {
                        state = init();
                    }
                    let reply = state.as_ref().map(job);
                    stage.store(FREE, Ordering::Release);
                    if let Some(reply) = reply {
                        reply();
                    }
                }
            })
            .map_err(|_| PoolFail::Dead)?;
        Ok(Worker {
            tx,
            stage: Arc::new(AtomicU8::new(FREE)),
        })
    }
}

/// Нажатия, которые ещё не вернулись. Такое же второй раз не отправляется: кнопка, открывшая
/// вопрос, держит вызов, и повтор нажал бы её снова, как только хозяин ответит.
pub(crate) struct Pending<K: 'static>(Mutex<Vec<K>>);

/// Отметка одного нажатия: уходит вместе с задачей и снимается, когда вызов вернулся.
pub(crate) struct Mark<K: PartialEq + 'static> {
    of: &'static Pending<K>,
    key: K,
}

impl<K: PartialEq + Clone> Pending<K> {
    pub(crate) const fn new() -> Self {
        Self(Mutex::new(Vec::new()))
    }

    /// `None`: такое же нажатие ещё идёт.
    pub(crate) fn begin(&'static self, key: &K) -> Option<Mark<K>> {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if all.contains(key) {
            return None;
        }
        all.push(key.clone());
        Some(Mark {
            of: self,
            key: key.clone(),
        })
    }
}

impl<K: PartialEq> Drop for Mark<K> {
    fn drop(&mut self) {
        let mut all = self.of.0.lock().unwrap_or_else(PoisonError::into_inner);
        all.retain(|k| *k != self.key);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// Подпись под `FnOnce(&S)`: состояние здесь пустое.
    #[allow(clippy::trivially_copy_pass_by_ref)]
    fn slow(_: &()) {
        std::thread::sleep(Duration::from_millis(200));
    }

    fn pool() -> Pool<()> {
        Pool::new(|| Some(()))
    }

    #[test]
    fn hung_job_times_out_and_next_one_uses_second_worker() {
        let p = pool();
        let t = Instant::now();
        let r = p.run(Duration::from_millis(30), |()| {
            std::thread::sleep(Duration::from_millis(300));
        });
        assert_eq!(r, Err(PoolFail::Timeout));
        assert!(t.elapsed() < Duration::from_millis(150));
        // Первый поток ещё спит, команда идёт во втором.
        assert_eq!(p.run(Duration::from_millis(100), |()| 7), Ok(7));
    }

    #[test]
    fn a_live_program_is_waited_for_and_a_hung_one_is_not() {
        let p = pool();
        let (short, long) = (Duration::from_millis(20), Duration::from_secs(2));
        assert_eq!(p.run_while(short, long, || true, slow), Ok(()));
        assert_eq!(
            p.run_while(short, long, || false, slow),
            Err(PoolFail::Timeout)
        );
    }

    /// Старая ошибка: два зависших нажатия занимали обе руки, и дальше всё отвечало «занято».
    #[test]
    fn hung_jobs_get_spares_up_to_the_ceiling_and_leave_no_threads() {
        static HUNG: Mutex<()> = Mutex::new(());
        let p = pool();
        let short = Duration::from_millis(10);
        let question = HUNG.lock().unwrap();
        for _ in 0..CEILING {
            assert_eq!(p.run(Duration::from_secs(5), |()| 7), Ok(7));
            let hung = p.run(short, |()| drop(HUNG.lock()));
            assert_eq!(hung, Err(PoolFail::Timeout));
        }
        assert_eq!(p.run(short, |()| 1), Err(PoolFail::Busy));
        // Хозяин ответил на вопрос: руки снова рабочие, лишние потоки ушли.
        drop(question);
        let until = Instant::now() + Duration::from_secs(5);
        while p.workers.lock().unwrap().iter().any(|w| !w.is(FREE)) {
            assert!(Instant::now() < until);
            std::thread::sleep(short);
        }
        assert_eq!(p.run(Duration::from_secs(5), |()| 7), Ok(7));
        assert_eq!(p.workers.lock().unwrap().len(), MAX_WORKERS);
    }

    /// Пока ответа обеих задач ещё ждут, третья не начинается.
    #[test]
    fn both_awaited_means_not_started() {
        let p = pool();
        std::thread::scope(|s| {
            let two = [(); 2].map(|()| s.spawn(|| p.run(Duration::from_secs(5), slow)));
            while p
                .workers
                .lock()
                .unwrap()
                .iter()
                .filter(|w| w.is(BUSY))
                .count()
                < 2
            {
                std::thread::yield_now();
            }
            assert_eq!(p.run(Duration::from_secs(5), |()| 1), Err(PoolFail::Busy));
            for t in two {
                assert_eq!(t.join().unwrap(), Ok(()));
            }
        });
    }

    #[test]
    fn a_press_still_hanging_is_not_sent_again() {
        static PRESSED: Pending<u32> = Pending::new();
        let first = PRESSED.begin(&1);
        assert!(first.is_some());
        assert!(PRESSED.begin(&1).is_none());
        assert!(PRESSED.begin(&2).is_some());
        drop(first);
        assert!(PRESSED.begin(&1).is_some());
    }

    #[test]
    fn single_pool_takes_one_job_at_a_time() {
        let p: Pool<()> = Pool::single(|| Some(()));
        // Подряд после ответа «занято» быть не должно.
        for i in 0..100 {
            assert_eq!(p.run(Duration::from_millis(100), move |()| i), Ok(i));
        }
        assert_eq!(
            p.run(Duration::from_millis(10), slow),
            Err(PoolFail::Timeout)
        );
        assert_eq!(
            p.run(Duration::from_millis(10), |()| 1),
            Err(PoolFail::Busy)
        );
    }

    #[test]
    fn failed_init_is_dead() {
        let p: Pool<()> = Pool::new(|| None);
        assert_eq!(
            p.run(Duration::from_millis(50), |()| 1),
            Err(PoolFail::Dead)
        );
    }
}
