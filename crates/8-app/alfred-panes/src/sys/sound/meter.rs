//! Узор записи меряется заранее и один раз: файл читается целиком в самом тихом потоке, а итог
//! остаётся на диске.

use std::collections::HashSet;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, UNIX_EPOCH};

use windows::Win32::System::Threading::{
    GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN,
};

use super::super::{Bell, Com, files};
use super::reader::{Media, Reader};
use crate::face::LOUD;
use crate::shelf::Tags;
use crate::sound::Loudness;

/// Что узнали о файле.
pub(crate) struct Measured {
    pub(crate) path: Arc<Path>,
    /// Что файл сказал о себе.
    pub(crate) tags: Option<Tags>,
    /// Громкость по времени; `None`: пока только слова.
    pub(crate) loud: Option<Vec<u8>>,
}

/// Очередь измерений.
pub(crate) struct Meter {
    wanted: Arc<Mutex<Vec<Arc<Path>>>>,
    /// Уже просили: второй раз файл не читается.
    asked: HashSet<Arc<Path>>,
    wake: Sender<()>,
    made: Receiver<Measured>,
}

impl Meter {
    /// Поднять поток. `home`: где лежат измеренные узоры.
    pub(crate) fn start(bell: &Bell, home: PathBuf) -> Self {
        let (wake, woken) = channel();
        let (tx, made) = channel();
        let wanted = Arc::new(Mutex::new(Vec::new()));
        let desk = Desk {
            home,
            wanted: Arc::clone(&wanted),
            tx,
            bell: bell.clone(),
        };
        // Не поднялся поток: узоры останутся ровными, плеер играет и без них.
        let _ = std::thread::Builder::new()
            .name("alfred-meter".to_owned())
            .spawn(move || desk.work(&woken));
        Self {
            wanted,
            asked: HashSet::new(),
            wake,
            made,
        }
    }

    /// Измерить файл. Попросили позже, значит нужнее: он встаёт первым.
    pub(crate) fn measure(&mut self, path: Arc<Path>) {
        if !self.asked.insert(Arc::clone(&path)) {
            return;
        }
        let mut wanted = self.wanted.lock().unwrap_or_else(PoisonError::into_inner);
        wanted.push(path);
        let _ = self.wake.send(());
    }

    /// Что готово.
    pub(crate) fn take(&self) -> impl Iterator<Item = Measured> + '_ {
        self.made.try_iter()
    }
}

struct Desk {
    home: PathBuf,
    wanted: Arc<Mutex<Vec<Arc<Path>>>>,
    tx: Sender<Measured>,
    bell: Bell,
}

impl Desk {
    fn work(&self, woken: &Receiver<()>) {
        // SAFETY: меняется только важность своего же потока: он уступает и процессор, и диск.
        let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN) };
        let _com = Com::open();
        let Ok(_media) = Media::open() else { return };
        while woken.recv().is_ok() {
            let next = {
                let mut wanted = self.wanted.lock().unwrap_or_else(PoisonError::into_inner);
                wanted.pop()
            };
            let Some(path) = next else { continue };
            if !self.one(&path) {
                return;
            }
        }
    }

    /// Измерить один файл; `false`: плеер закрыт, слушать некому.
    fn one(&self, path: &Arc<Path>) -> bool {
        let kept = self.home.join(format!("{:016x}.bin", mark(path)));
        let tags = files::tags(path);
        let known = std::fs::read(&kept).ok().filter(|b| b.len() == LOUD);
        let done = known.is_some();
        if !self.tell(path, tags, known) {
            return false;
        }
        if done {
            return true;
        }
        self.listen(path, &kept)
    }

    fn listen(&self, path: &Arc<Path>, kept: &Path) -> bool {
        const NEWS: Duration = Duration::from_millis(350);
        let Ok(mut reader) = Reader::open(path) else {
            return true;
        };
        // Длину файл не назвал: узор ляжет на первый час, а длинное соберётся в конце.
        let secs = if reader.secs > 0.0 {
            reader.secs
        } else {
            3_600.0
        };
        let mut loudness = Loudness::new(f64::from(secs) * f64::from(reader.rate));
        let mut frames = Vec::new();
        let mut said = Instant::now();
        loop {
            frames.clear();
            let more = reader.next(&mut frames);
            loudness.add(&frames);
            match more {
                Ok(true) => {}
                Ok(false) => break,
                // Испорченный файл: оставляем то, что успели услышать, на диск не пишем.
                Err(_) => return self.tell(path, None, Some(loudness.pattern())),
            }
            if said.elapsed() > NEWS {
                said = Instant::now();
                if !self.tell(path, None, Some(loudness.pattern())) {
                    return false;
                }
            }
        }
        let pattern = loudness.pattern();
        let saved =
            std::fs::create_dir_all(&self.home).and_then(|()| std::fs::write(kept, &pattern));
        if let Err(why) = saved {
            eprintln!("Плеер: узор не записался: {why}");
        }
        self.tell(path, None, Some(pattern))
    }

    fn tell(&self, path: &Arc<Path>, tags: Option<Tags>, loud: Option<Vec<u8>>) -> bool {
        let made = Measured {
            path: Arc::clone(path),
            tags,
            loud,
        };
        let heard = self.tx.send(made).is_ok();
        self.bell.ring();
        heard
    }
}

/// По чему узнать файл: где лежит, какой длины и когда менялся.
fn mark(path: &Path) -> u64 {
    let mut hasher = DefaultHasher::new();
    path.hash(&mut hasher);
    if let Ok(about) = std::fs::metadata(path) {
        about.len().hash(&mut hasher);
        let changed = about.modified().ok();
        let changed = changed.and_then(|at| at.duration_since(UNIX_EPOCH).ok());
        changed.map(|at| at.as_secs()).hash(&mut hasher);
    }
    hasher.finish()
}
