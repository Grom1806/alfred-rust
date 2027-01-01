//! Фоновая запись банка: цикл голоса передаёт буфер и идёт дальше, диск пишет свой поток.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, channel, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::error::BankError;
use crate::label::Source;
use crate::store::{Caps, Stats, Store};

/// Короче этого — щелчок или шум, а не фраза.
pub const MIN_MS: u32 = 300;
/// Длиннее этого слух не отдаёт (диктовка, а не команда).
pub const MAX_MS: u32 = 20_000;
/// Фраз в очереди на запись; полная очередь теряет новую запись, а не держит цикл.
const QUEUE: usize = 16;
/// Сколько ждать, пока очередь дойдёт до диска.
const FLUSH_WAIT: Duration = Duration::from_secs(5);
/// Отметка в папке банка: хозяин сказал «не записывай мой голос».
const PAUSED: &str = "paused";

/// Что сохранить. Буфер переходит банку без копирования.
#[derive(Debug)]
pub struct Save {
    /// PCM 16 бит, моно, 16 кГц.
    pub audio: Box<[i16]>,
    /// Подпись (для неразмеченного — догадка слуха).
    pub text: Box<str>,
    /// Откуда подпись.
    pub source: Source,
}

/// Какие подписи забыть.
type Pick = Box<dyn Fn(&str) -> bool + Send>;

enum Msg {
    Save(Save),
    Forget(Pick, std::sync::mpsc::Sender<Result<usize, BankError>>),
    Clear,
    Barrier(std::sync::mpsc::Sender<()>),
}

/// Банк голоса: ручка к фоновому потоку записи.
pub struct Bank {
    tx: Option<SyncSender<Msg>>,
    stats: Arc<Mutex<Stats>>,
    dir: PathBuf,
    paused: AtomicBool,
    /// Выключен переменной: только счёт и удаление прежних записей.
    off: bool,
    worker: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for Bank {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Bank").finish_non_exhaustive()
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

fn publish(shared: &Mutex<Stats>, stats: Stats) {
    *shared.lock().unwrap_or_else(PoisonError::into_inner) = stats;
}

fn work(mut store: Store, rx: &Receiver<Msg>, shared: &Mutex<Stats>) {
    // Поток спит на канале и кончается, когда ручку отпустили.
    while let Ok(msg) = rx.recv() {
        match msg {
            Msg::Save(s) => {
                // Сбой диска не должен ронять голос: фраза просто не сохранится.
                let _ = store.add(&s.audio, &s.text, s.source, now_ms());
            }
            Msg::Forget(gone, done) => {
                let forgot = store.forget(&*gone);
                // Счёт верен уже тогда, когда просивший узнал, что записи стёрты.
                publish(shared, store.stats());
                let _ = done.send(forgot);
            }
            Msg::Clear => {
                let _ = store.clear();
            }
            Msg::Barrier(ack) => {
                let _ = ack.send(());
            }
        }
        publish(shared, store.stats());
    }
}

/// Значение переменной «выключено».
fn is_off(v: &str) -> bool {
    matches!(
        v.trim().to_lowercase().as_str(),
        "0" | "off" | "false" | "no" | "нет"
    )
}

impl Bank {
    /// Открыть банк в `dir` и запустить поток записи.
    pub fn open(dir: &Path, caps: Caps) -> Result<Self, BankError> {
        let store = Store::open(dir, caps)?;
        let stats = Arc::new(Mutex::new(store.stats()));
        let (tx, rx) = sync_channel(QUEUE);
        let shared = Arc::clone(&stats);
        let worker = std::thread::Builder::new()
            .name("alfred-voice-records".into())
            .spawn(move || work(store, &rx, &shared))
            .map_err(|e| BankError::Io(e.kind()))?;
        Ok(Self {
            tx: Some(tx),
            stats,
            dir: dir.to_owned(),
            // Не прочиталась отметка: считаем, что она стоит, слово хозяина важнее записи.
            paused: AtomicBool::new(dir.join(PAUSED).try_exists().unwrap_or(true)),
            off: false,
            worker: Some(worker),
        })
    }

    /// Банк по окружению: `ALFRED_VOICEBANK=0` выключает, `ALFRED_VOICEBANK_GB` задаёт предел.
    /// Выключенный открывается, только если от него остались записи, и новых не берёт ([`Self::is_off`]).
    /// `None` — выключен и пуст или не открылся (голос без банка работает как раньше).
    #[must_use]
    pub fn from_env(dir: &Path) -> Option<Self> {
        Self::from_env_with(dir, &|k| std::env::var(k).ok())
    }

    /// То же с подменой окружения (для проверок).
    #[must_use]
    pub fn from_env_with(dir: &Path, env: &dyn Fn(&str) -> Option<String>) -> Option<Self> {
        if env("ALFRED_VOICEBANK").is_some_and(|v| is_off(&v)) {
            // Прежние записи остались на диске: хозяин вправе их сосчитать и удалить.
            if !dir.is_dir() {
                return None;
            }
            let mut old = Self::open(dir, Caps::default()).ok()?;
            old.off = true;
            return Some(old);
        }
        let caps = env("ALFRED_VOICEBANK_GB")
            .and_then(|v| v.trim().replace(',', ".").parse::<f64>().ok())
            .filter(|g| g.is_finite() && *g > 0.0)
            .map_or_else(Caps::default, |g| {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                Caps::new((g * 1_073_741_824.0) as u64)
            });
        Self::open(dir, caps).ok()
    }

    /// Папка банка.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Выключен переменной `ALFRED_VOICEBANK=0`: голосом не включается.
    #[must_use]
    pub const fn is_off(&self) -> bool {
        self.off
    }

    /// Записи не идут: банк выключен или хозяин велел не записывать. Прежние записи
    /// при этом целы, их можно сосчитать и удалить.
    #[must_use]
    pub fn is_paused(&self) -> bool {
        self.off || self.paused.load(Ordering::Relaxed)
    }

    /// Перестать записывать или начать снова. Выбор лежит в папке банка и переживает перезапуск;
    /// ошибка значит, что до перезапуска он действует, а дальше не сохранён.
    pub fn set_paused(&self, on: bool) -> Result<(), BankError> {
        self.paused.store(on, Ordering::Relaxed);
        let mark = self.dir.join(PAUSED);
        let done = if on {
            std::fs::write(mark, "")
        } else {
            std::fs::remove_file(mark)
        };
        match done {
            Err(e) if on || e.kind() != io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }

    /// Поставить фразу в очередь записи. `false`: фраза не годится (слишком короткая или
    /// длинная, пустая подпись), очередь полна или запись остановлена; цикл голоса при этом не ждёт.
    pub fn save(&self, s: Save) -> bool {
        let ms = crate::wav::duration_ms(s.audio.len());
        if self.is_paused() || !(MIN_MS..=MAX_MS).contains(&ms) || s.text.trim().is_empty() {
            return false;
        }
        self.tx
            .as_ref()
            .is_some_and(|tx| tx.try_send(Msg::Save(s)).is_ok())
    }

    /// Сводка по последнему состоянию диска.
    #[must_use]
    pub fn stats(&self) -> Stats {
        *self.stats.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Удалить записи, подпись которых выбрал `gone`, и дождаться диска. Сколько их было.
    pub fn forget(&self, gone: impl Fn(&str) -> bool + Send + 'static) -> Result<usize, BankError> {
        let late = || BankError::Io(std::io::ErrorKind::TimedOut);
        let tx = self.tx.as_ref().ok_or_else(late)?;
        let (done, wait) = channel();
        tx.send(Msg::Forget(Box::new(gone), done))
            .map_err(|_| late())?;
        wait.recv_timeout(FLUSH_WAIT).map_err(|_| late())?
    }

    /// Удалить все записи. Идёт в очередь за уже принятыми фразами и стирает их тоже.
    pub fn clear(&self) {
        if let Some(tx) = &self.tx {
            // Очистку терять нельзя, поэтому ждём место в очереди, а не бросаем.
            let _ = tx.send(Msg::Clear);
        }
    }

    /// Дождаться, пока всё принятое дойдёт до диска. Для выхода и проверок.
    pub fn flush(&self) {
        let Some(tx) = &self.tx else {
            return;
        };
        let (ack, wait) = channel();
        if tx.send(Msg::Barrier(ack)).is_ok() {
            let _ = wait.recv_timeout(FLUSH_WAIT);
        }
    }
}

impl Drop for Bank {
    fn drop(&mut self) {
        // Закрытый канал заканчивает поток после того, как он допишет очередь.
        drop(self.tx.take());
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::tests::tmp;

    fn clip(ms: usize, text: &str, source: Source) -> Save {
        Save {
            audio: vec![50; ms * 16].into(),
            text: text.into(),
            source,
        }
    }

    #[test]
    fn saved_phrase_reaches_disk_and_stats() {
        let d = tmp("bank-save");
        let b = Bank::open(&d, Caps::default()).unwrap();
        assert!(b.save(clip(1200, "открой блокнот", Source::Code)));
        assert!(b.save(clip(900, "хм", Source::Unlabeled)));
        b.flush();
        let st = b.stats();
        assert_eq!((st.labeled, st.unlabeled, st.labeled_ms), (1, 1, 1200));
        drop(b);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn junk_is_refused_without_touching_the_queue() {
        let d = tmp("bank-junk");
        let b = Bank::open(&d, Caps::default()).unwrap();
        assert!(
            !b.save(clip(100, "щелчок", Source::Code)),
            "слишком коротко"
        );
        assert!(
            !b.save(clip(30_000, "лекция", Source::Code)),
            "слишком длинно"
        );
        assert!(!b.save(clip(1000, "   ", Source::Code)), "пустая подпись");
        b.flush();
        assert_eq!(b.stats().total(), 0);
        drop(b);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn clear_wipes_queued_and_stored() {
        let d = tmp("bank-clear");
        let b = Bank::open(&d, Caps::default()).unwrap();
        b.save(clip(1000, "раз", Source::Skill));
        b.clear();
        b.flush();
        assert_eq!(b.stats().total(), 0);
        b.save(clip(1000, "два", Source::Skill));
        b.flush();
        assert_eq!(b.stats().labeled, 1);
        drop(b);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn env_switch_and_cap() {
        let d = tmp("bank-env");
        let off = |k: &str| (k == "ALFRED_VOICEBANK").then(|| "0".to_owned());
        assert!(Bank::from_env_with(&d, &off).is_none());
        assert!(!d.exists(), "выключенный банк не создаёт папок");
        let gb = |k: &str| (k == "ALFRED_VOICEBANK_GB").then(|| "0,5".to_owned());
        assert!(Bank::from_env_with(&d, &gb).is_some());
        assert!(Bank::from_env_with(&d, &|_| None).is_some());
        let old = Bank::from_env_with(&d, &off).unwrap();
        assert!(
            !old.save(clip(500, "да", Source::Code)),
            "выключенный не пишет"
        );
        drop(old);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn drop_flushes_pending_writes() {
        let d = tmp("bank-drop");
        let b = Bank::open(&d, Caps::default()).unwrap();
        b.save(clip(1000, "до выхода", Source::Code));
        drop(b);
        let s = Store::open(&d, Caps::default()).unwrap();
        assert_eq!(s.stats().labeled, 1);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
