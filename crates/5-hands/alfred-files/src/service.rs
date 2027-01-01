//! Индекс в фоне: кэш подхватывается сразу, обновление идёт в отдельном потоке,
//! запросы никогда не ждут обхода диска.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::error::FilesError;
use crate::index::{BuildOptions, FileIndex, RefreshStats, Reread};
use crate::query::{Clock, FileQuery, Found, Sort, TimeFilter};
use crate::watch::{self, Changes, Watch};

/// Столько снимок считается сегодняшним днём: одна просьба ищет несколько раз подряд.
const FRESH: Duration = Duration::from_millis(500);

/// Столько снимка хватает, чтобы найти по имени, если названное в нём есть: дело состоит из
/// нескольких поисков подряд, а обход всех папок перед каждым стоил до полутора секунд (25.12).
const RECENT: Duration = Duration::from_secs(4);

/// Столько присмотру Windows верят без сверки: промолчи она о чём-то, узнать об этом неоткуда.
const TRUSTED: Duration = Duration::from_secs(600);

/// Столько после полного перечитывания дольше срока ожидания хватает беглого просмотра.
const DEEP_KEEPS: Duration = Duration::from_secs(120);

/// Какую часть диска просмотреть.
#[derive(Clone)]
struct Walk {
    /// Только эта папка со всем, что внутри; `None`: все корни.
    within: Option<PathBuf>,
    /// Каким папкам прежнего снимка не верить.
    reread: Reread,
}

impl Walk {
    /// Что надо увидеть заново, чтобы ответить на `q`. Время и размер самих файлов по папкам не
    /// видны, поэтому «последний» и «самый большой» перечитываются.
    fn of(q: &FileQuery) -> Self {
        let by_name = q.time == TimeFilter::Any && q.sort == Sort::Relevance;
        Self {
            within: q.folder.clone(),
            reread: if by_name {
                Reread::Changed
            } else {
                Reread::All
            },
        }
    }

    /// Просмотренного по `self` хватает и для `other`.
    fn covers(&self, other: &Self) -> bool {
        (self.within.is_none() || self.within == other.within) && self.reread >= other.reread
    }

    /// То же место бегло: новые файлы видны по времени папок, правка «на месте» нет.
    fn light(&self) -> Self {
        Self {
            within: self.within.clone(),
            reread: Reread::Changed,
        }
    }
}

/// Законченный просмотр.
struct Seen {
    walk: Walk,
    at: Instant,
    took: Duration,
}

/// Просмотр в очереди или в работе и те, кто его ждёт.
struct Flight {
    walk: Walk,
    tell: Vec<Sender<()>>,
}

struct Shared {
    index: Mutex<Arc<FileIndex>>,
    ready: AtomicBool,
    stats: Mutex<Option<RefreshStats>>,
    last: Mutex<Option<Seen>>,
    /// Последний просмотр с перечитыванием.
    deep: Mutex<Option<Seen>>,
    /// Просмотры по очереди: впереди тот, что идёт.
    flights: Mutex<VecDeque<Flight>>,
    /// Что с начала идущего просмотра изменил сам Альфред.
    own: Mutex<Own>,
    /// Что по словам Windows изменилось в папках само.
    changes: Arc<Changes>,
    whole: Mutex<Whole>,
    /// Корни, кэш и настройки обхода: нужны, чтобы перестроить индекс после правок.
    job: Job,
}

/// Когда начат последний обход всех папок: снимок после него знает всё, что было раньше.
#[derive(Default)]
struct Whole {
    /// Любой: он видел имена.
    names: Option<Instant>,
    /// С перечитыванием: он видел и время, и размер каждого файла.
    files: Option<Instant>,
}

/// Правки самого Альфреда, о которых идущий просмотр мог не узнать.
#[derive(Default)]
struct Own {
    /// Перечитанные папки и когда.
    dirs: Vec<(PathBuf, Instant)>,
    /// Когда правок стало больше, чем стоит перечитывать по одной: просмотр, начатый раньше,
    /// свежим не считается.
    many: Option<Instant>,
}

impl Shared {
    fn own(&self) -> MutexGuard<'_, Own> {
        self.own.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn whole(&self) -> MutexGuard<'_, Whole> {
        self.whole.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Не идёт и не ждёт очереди ни один просмотр.
    fn idle(&self) -> bool {
        let flights = self.flights.lock();
        flights.unwrap_or_else(PoisonError::into_inner).is_empty()
    }
}

/// Что обходить и куда сохранять.
struct Job {
    roots: Vec<PathBuf>,
    cache: Option<PathBuf>,
    opts: BuildOptions,
}

impl Shared {
    /// Одно обновление. `save`: записать и кэш на диск (просмотр ради одного поиска его не пишет).
    fn refresh(&self, walk: Walk, save: bool) {
        let began = Instant::now();
        let old = Arc::clone(&self.index.lock().unwrap_or_else(PoisonError::into_inner));
        let within = walk.within.as_deref();
        let (fresh, stats) = old.walked(&self.job.roots, self.job.opts, within, walk.reread);
        let fresh = {
            let mut index = self.index.lock().unwrap_or_else(PoisonError::into_inner);
            let mut own = self.own();
            own.dirs.retain(|(_, at)| *at >= began);
            let missed: Vec<PathBuf> = own.dirs.iter().map(|(dir, _)| dir.clone()).collect();
            let fresh = if missed.is_empty() {
                fresh
            } else {
                fresh.reread(&self.job.roots, self.job.opts, &missed)
            };
            *index = Arc::new(fresh);
            Arc::clone(&index)
        };
        *self.stats.lock().unwrap_or_else(PoisonError::into_inner) = Some(stats);
        // Первый снимок целиком: просмотр одной папки готовностью не считается.
        if walk.within.is_none() {
            self.ready.store(true, Ordering::Release);
        }
        let seen = |walk| {
            Some(Seen {
                walk,
                at: Instant::now(),
                took: began.elapsed(),
            })
        };
        if walk.reread == Reread::All {
            *self.deep.lock().unwrap_or_else(PoisonError::into_inner) = seen(walk.clone());
        }
        self.seen(seen(walk), began);
        let landed = self
            .flights
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop_front();
        for waiting in landed.iter().flat_map(|f| &f.tell) {
            let _ = waiting.send(());
        }
        // Ничего не изменилось, а кэш на месте: писать нечего.
        let known = |p: &&Path| p.is_file() && fresh.same_as(&old);
        let cache = self.job.cache.as_deref().filter(|p| save && !known(p));
        if let Some(path) = cache {
            // Не удалось сохранить кэш - не беда: индекс в памяти уже готов.
            let _ = fresh.save(path);
        }
    }
}

impl Shared {
    /// Запомнить законченный просмотр. Недавний просмотр всего диска не меняется на просмотр одной
    /// папки: он отвечает и за неё.
    fn seen(&self, now: Option<Seen>, began: Instant) {
        if self.own().many.is_some_and(|at| began < at) {
            return;
        }
        if let Some(Walk {
            within: None,
            reread,
        }) = now.as_ref().map(|s| &s.walk)
        {
            let mut whole = self.whole();
            whole.names = Some(began);
            if *reread == Reread::All {
                whole.files = whole.names;
            }
        }
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        let wider = |was: &Seen| {
            let one = now.as_ref().is_some_and(|s| s.walk.within.is_some());
            one && was.walk.within.is_none() && was.at.elapsed() < RECENT
        };
        if !last.as_ref().is_some_and(wider) {
            *last = now;
        }
    }
}

/// Фоновый индекс.
pub struct IndexService {
    shared: Arc<Shared>,
    worker: Mutex<Option<JoinHandle<()>>>,
    /// Пока служба жива, Windows следит за папками.
    _watch: Option<Watch>,
}

impl std::fmt::Debug for IndexService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IndexService")
            .field("ready", &self.is_ready())
            .finish_non_exhaustive()
    }
}

impl IndexService {
    /// Запускает построение. Если есть кэш, поиск работает по нему сразу, пока идёт обновление.
    pub fn spawn(
        roots: Vec<PathBuf>,
        cache: Option<PathBuf>,
        opts: BuildOptions,
    ) -> Result<Self, FilesError> {
        let changes = Arc::default();
        let watch = watch::follow(&roots, &changes);
        Self::watched(roots, cache, opts, changes, watch)
    }

    /// Служба, которой об изменениях в папках говорит `changes`.
    fn watched(
        roots: Vec<PathBuf>,
        cache: Option<PathBuf>,
        opts: BuildOptions,
        changes: Arc<Changes>,
        watch: Option<Watch>,
    ) -> Result<Self, FilesError> {
        let initial = cache
            .as_deref()
            .and_then(|p| FileIndex::load(p).ok())
            .unwrap_or_default();
        let shared = Arc::new(Shared {
            index: Mutex::new(Arc::new(initial)),
            ready: AtomicBool::new(false),
            stats: Mutex::new(None),
            last: Mutex::new(None),
            deep: Mutex::new(None),
            flights: Mutex::new(VecDeque::new()),
            own: Mutex::default(),
            changes,
            whole: Mutex::default(),
            job: Job { roots, cache, opts },
        });
        let service = Self {
            shared,
            worker: Mutex::new(None),
            _watch: watch,
        };
        let all = Walk {
            within: None,
            reread: Reread::Changed,
        };
        service.queue(all, true)?;
        Ok(service)
    }

    /// Служба, чей первый снимок не построен и не будет: для проверок состояния «индекс ещё
    /// собирается».
    #[doc(hidden)]
    #[must_use]
    pub fn never_ready() -> Self {
        Self {
            shared: Arc::new(Shared {
                index: Mutex::new(Arc::new(FileIndex::default())),
                ready: AtomicBool::new(false),
                stats: Mutex::new(None),
                last: Mutex::new(None),
                deep: Mutex::new(None),
                flights: Mutex::new(VecDeque::new()),
                own: Mutex::default(),
                changes: Arc::default(),
                whole: Mutex::default(),
                job: Job {
                    roots: Vec::new(),
                    cache: None,
                    opts: BuildOptions::default(),
                },
            }),
            worker: Mutex::new(None),
            _watch: None,
        }
    }

    /// Закончено ли первое обновление.
    #[must_use]
    pub fn is_ready(&self) -> bool {
        self.shared.ready.load(Ordering::Acquire)
    }

    /// Итог последнего обновления.
    #[must_use]
    pub fn stats(&self) -> Option<RefreshStats> {
        *self
            .shared
            .stats
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Обновить индекс в фоне после правок (копия, перенос, переименование, удаление): читаются
    /// только папки, изменённые в последнюю минуту. Раньше после каждого файла заново читался весь
    /// диск и переписывался весь кэш. Пока идёт обновление, поиск работает по прежнему снимку.
    /// Обновления идут по очереди: новое ждёт конца предыдущего.
    ///
    /// # Errors
    /// [`FilesError::Io`], если поток не запустился.
    pub fn rebuild(&self) -> Result<(), FilesError> {
        let all = Walk {
            within: None,
            reread: Reread::Fresh,
        };
        self.shared.own().many = Some(Instant::now());
        *self.shared.whole() = Whole::default();
        *self
            .shared
            .last
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = None;
        self.queue(all, true).map(drop)
    }

    /// В этих папках только что что-то сделал сам Альфред: снимок узнаёт об этом сразу, а не после
    /// обхода всего диска.
    pub fn touched(&self, dirs: &[PathBuf]) {
        let sh = &self.shared;
        let now = Instant::now();
        // Просмотр, который уже идёт, мог пройти эти папки до правки.
        let under_way = !sh.idle();
        let noted = dirs.iter().filter(|_| under_way);
        let mut own = sh.own();
        own.dirs.retain(|_| under_way);
        own.dirs.extend(noted.map(|dir| (dir.clone(), now)));
        drop(own);
        let mut index = sh.index.lock().unwrap_or_else(PoisonError::into_inner);
        *index = Arc::new(index.reread(&sh.job.roots, sh.job.opts, dirs));
    }

    /// Снимок и есть сегодняшний диск: с последнего обхода Windows называла каждую папку, где что-то
    /// изменилось, и они перечитаны. `false`: следить некому или часть изменений пропала.
    #[must_use]
    pub fn current(&self, q: &FileQuery) -> bool {
        let Some((dirs, since)) = self.shared.changes.take() else {
            return false;
        };
        if !dirs.is_empty() {
            self.touched(&dirs);
        }
        let (seen, at) = {
            let whole = self.shared.whole();
            let seen = match Walk::of(q).reread {
                Reread::All => whole.files,
                Reread::Changed | Reread::Fresh => whole.names,
            };
            (seen, whole.names)
        };
        if at.is_some_and(|at| at.elapsed() > TRUSTED) {
            self.look_behind();
        }
        seen >= Some(since)
    }

    /// Обойти диск бегло в фоне, если его ещё не обходят: этого никто не ждёт.
    fn look_behind(&self) {
        if self.shared.idle() {
            let all = Walk {
                within: None,
                reread: Reread::Changed,
            };
            let _ = self.queue(all, false);
        }
    }

    /// Хватит ли для вопроса об имени снимка, которому несколько секунд. Следующий начинается тут же
    /// в фоне, его никто не ждёт.
    #[must_use]
    pub fn recent(&self, q: &FileQuery) -> bool {
        let walk = Walk::of(q);
        let last = self.shared.last.lock();
        let age = last
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .filter(|s| s.walk.covers(&walk) && s.at.elapsed() < RECENT.max(s.took * 3))
            .map(|s| s.at.elapsed());
        let Some(age) = age.filter(|_| walk.reread == Reread::Changed) else {
            return false;
        };
        if age >= FRESH {
            self.look_behind();
        }
        true
    }

    /// Увидеть диск таким, какой он сейчас, для вопроса `q`: пока Альфред работал, хозяин скачивал и
    /// правил файлы сам. Ждёт не дольше `limit`; `false`: не успел, снимок старый. Просмотр идёт
    /// дальше в фоне, и повторный вопрос ждёт его же, а не начинает заново.
    #[must_use]
    pub fn catch_up(&self, q: &FileQuery, limit: Duration) -> bool {
        if self.shared.job.roots.is_empty() {
            return self.is_ready();
        }
        let walk = Walk::of(q);
        let last = self.shared.last.lock();
        if last
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .is_some_and(|s| s.at.elapsed() < FRESH.max(s.took) && s.walk.covers(&walk))
        {
            return true;
        }
        if let Some(done) = self.join(&walk) {
            let began = Instant::now();
            if done.recv_timeout(limit).is_err() {
                return false;
            }
            // Он начался раньше вопроса: появившееся с тех пор досматриваем, насколько хватит срока.
            if let Ok(done) = self.queue(walk.light(), false) {
                let _ = done.recv_timeout(limit.saturating_sub(began.elapsed()));
            }
            return true;
        }
        // Большой диск целиком в срок не перечитать: после недавнего полного просмотра хватит
        // беглого, иначе ответа не было бы никогда.
        let deep = self.shared.deep.lock();
        let known = deep
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .is_some_and(|s| s.took > limit && s.at.elapsed() < DEEP_KEEPS && s.walk.covers(&walk));
        let walk = if known { walk.light() } else { walk };
        self.queue(walk, false)
            .is_ok_and(|done| done.recv_timeout(limit).is_ok())
    }

    /// Дождаться просмотра, который уже идёт или стоит в очереди и покажет всё нужное.
    fn join(&self, walk: &Walk) -> Option<Receiver<()>> {
        let flights = self.shared.flights.lock();
        let mut flights = flights.unwrap_or_else(PoisonError::into_inner);
        let flight = flights.iter_mut().find(|f| f.walk.covers(walk))?;
        let (tx, done) = channel();
        flight.tell.push(tx);
        Some(done)
    }

    /// Поставить просмотр в очередь; канал отзовётся, когда снимок обновится.
    fn queue(&self, walk: Walk, save: bool) -> Result<Receiver<()>, FilesError> {
        let (tx, done) = channel();
        let mut slot = self.worker.lock().unwrap_or_else(PoisonError::into_inner);
        let prev = slot.take();
        let sh = Arc::clone(&self.shared);
        let flights = || {
            let all = self.shared.flights.lock();
            all.unwrap_or_else(PoisonError::into_inner)
        };
        flights().push_back(Flight {
            walk: walk.clone(),
            tell: vec![tx],
        });
        let next = std::thread::Builder::new()
            .name("alfred-files-index".into())
            .spawn(move || {
                if let Some(p) = prev {
                    let _ = p.join();
                }
                sh.refresh(walk, save);
            })
            .map_err(|e| {
                flights().pop_back();
                FilesError::io("spawn_index")(e)
            })?;
        *slot = Some(next);
        Ok(done)
    }

    /// Ждёт конца обновления (для тестов и завершения работы).
    pub fn wait(&self) {
        let handle = self
            .worker
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(h) = handle {
            let _ = h.join();
        }
    }

    /// Поиск по текущему снимку индекса.
    #[must_use]
    pub fn find(&self, q: &FileQuery, clock: Clock) -> Found {
        self.snapshot().find(q, clock)
    }

    /// Похожие имена, когда поиск не нашёл ничего, лучшие `limit`.
    #[must_use]
    pub fn near(&self, name: &str, only_folders: bool, limit: usize) -> Vec<crate::Hit> {
        self.snapshot().near(name, only_folders, limit)
    }

    /// Сколько первых слов называют папку, которая есть на диске; ноль: такой нет.
    #[must_use]
    pub fn folder_words(&self, words: &[&str]) -> usize {
        self.snapshot().folder_words(words)
    }

    /// Файлы, чьим именем начинается `said`, а с `folders` папки, по снимку, какой есть: обхода диска здесь
    /// не ждут.
    #[must_use]
    pub fn named_by(&self, said: &str, folders: bool) -> Vec<PathBuf> {
        // Папки, о которых Windows уже сказала, перечитываются тут же.
        let _ = self.current(&FileQuery::named(said));
        self.snapshot().named_by(said, folders)
    }

    fn snapshot(&self) -> Arc<FileIndex> {
        let index = self.shared.index.lock();
        Arc::clone(&index.unwrap_or_else(PoisonError::into_inner))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// 25.12: после каждого своего дела код обходил все папки хозяина, и следующий поиск имени ждал.
    #[test]
    fn own_changes_are_known_at_once_even_while_a_walk_is_under_way() {
        let dir = std::env::temp_dir().join(format!("alfred-files-own-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("старая/глубже")).unwrap();
        std::fs::write(dir.join("старая/глубже/смета.txt"), "x").unwrap();
        let svc = IndexService::spawn(vec![dir.clone()], None, BuildOptions::default()).unwrap();
        svc.wait();
        let count = |name: &str| {
            let found = svc.find(&FileQuery::named(name), Clock::system());
            found.hits.iter().filter(|h| h.path.exists()).count()
        };
        assert!(svc.recent(&FileQuery::named("смета")));
        svc.wait();
        std::fs::write(dir.join("отчёт.txt"), "x").unwrap();
        svc.touched(std::slice::from_ref(&dir));
        assert_eq!(count("отчёт"), 1);
        // Просмотр уже прошёл папку, а записать снимок ещё не успел.
        let mut own = svc.shared.own();
        svc.queue(Walk::of(&FileQuery::named("смета")), false)
            .unwrap();
        std::thread::sleep(Duration::from_millis(100));
        std::fs::rename(dir.join("старая"), dir.join("новая")).unwrap();
        own.dirs.push((dir.clone(), Instant::now()));
        drop(own);
        svc.wait();
        let found = svc.find(&FileQuery::named("смета"), Clock::system());
        assert_eq!((found.hits.len(), count("смета")), (1, 1));
        // Папка создана вместе с файлом: о ней снимок ещё не слышал.
        std::fs::create_dir_all(dir.join("поездка/билеты")).unwrap();
        std::fs::write(dir.join("поездка/билеты/посадочный.txt"), "x").unwrap();
        svc.touched(&[dir.join("поездка/билеты")]);
        assert_eq!(count("посадочный"), 1);
        // Правок много: недавним снимок не считается, пока его не обошли заново.
        svc.rebuild().unwrap();
        svc.wait();
        assert!(svc.recent(&FileQuery::named("смета")));
        let last = FileQuery {
            time: TimeFilter::Latest,
            ..FileQuery::default()
        };
        assert!(!svc.recent(&last));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 25.12: поиск имени после паузы ждал обхода 80 тысяч папок хозяина. Пока Windows называет каждую,
    /// где что-то изменилось, снимок и есть сегодняшний диск; пропустила часть, ждём обхода снова.
    #[test]
    fn a_watched_disk_is_known_without_a_walk() {
        let dir = std::env::temp_dir().join(format!("alfred-files-seen-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("Дача")).unwrap();
        std::fs::write(dir.join("Дача/смета.txt"), "x").unwrap();
        let changes = Arc::new(Changes::default());
        let opts = BuildOptions::default();
        let (roots, told) = (vec![dir.clone()], Arc::clone(&changes));
        let svc = IndexService::watched(roots, None, opts, told, None).unwrap();
        svc.wait();
        let name = FileQuery::named("смета");
        let last = FileQuery {
            time: TimeFilter::Latest,
            ..FileQuery::default()
        };
        let count = |q: &FileQuery| svc.find(q, Clock::system()).hits.len();
        assert!(!svc.current(&name), "следить некому");
        changes.begin();
        assert!(!svc.current(&name), "обход был раньше присмотра");
        svc.queue(Walk::of(&name), false).unwrap();
        svc.wait();
        assert!(svc.current(&name) && !svc.current(&last));

        // Другая программа переименовала папку и положила в неё ещё один файл.
        std::fs::rename(dir.join("Дача"), dir.join("Дом")).unwrap();
        std::fs::write(dir.join("Дом/смета на забор.txt"), "x").unwrap();
        assert_eq!(count(&name), 1);
        changes.note(dir.join("Дом"));
        changes.note(dir.clone());
        assert!(svc.current(&name) && svc.shared.idle());
        assert_eq!(count(&name), 2);
        assert_eq!(count(&FileQuery::named("дача")), 0);

        // Время и размер файлов известны после подробного обхода, беглый их не забывает.
        assert!(svc.catch_up(&last, Duration::from_secs(20)));
        assert!(svc.current(&last) && svc.current(&name));
        svc.queue(Walk::of(&name), false).unwrap();
        svc.wait();
        assert!(svc.current(&last));
        changes.miss();
        assert!(!svc.current(&name) && !svc.current(&last));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// То же с настоящей Windows: файл сохранила не наша рука, а снимок о нём знает.
    #[cfg(windows)]
    #[test]
    fn windows_names_the_folder_where_a_file_was_saved() {
        let dir = std::env::temp_dir().join(format!("alfred-files-eye-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("Дача")).unwrap();
        let svc = IndexService::spawn(vec![dir.clone()], None, BuildOptions::default()).unwrap();
        svc.wait();
        let name = FileQuery::named("смета");
        let seen = |wanted: usize| {
            (0..100).any(|_| {
                std::thread::sleep(Duration::from_millis(20));
                svc.current(&name) && svc.find(&name, Clock::system()).hits.len() == wanted
            })
        };
        assert!(seen(0));
        std::fs::write(dir.join("Дача/смета.txt"), "x").unwrap();
        assert!(seen(1), "новый файл");
        std::fs::create_dir_all(dir.join("Дом/низ")).unwrap();
        std::fs::write(dir.join("Дом/низ/смета 2.txt"), "x").unwrap();
        assert!(seen(2), "новая папка со всем, что внутри");
        std::fs::remove_dir_all(dir.join("Дом")).unwrap();
        assert!(seen(1), "папку удалили");
        assert!(svc.shared.idle() && svc.stats().unwrap().dirs_read <= 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Обход диска дольше срока: повторный вопрос ждёт его же, а не начинает заново.
    #[test]
    fn a_repeated_question_joins_the_walk_under_way() {
        let dir = std::env::temp_dir().join(format!("alfred-files-join-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let svc = IndexService::spawn(vec![dir.clone()], None, BuildOptions::default()).unwrap();
        svc.wait();
        let last = FileQuery {
            time: TimeFilter::Latest,
            ..FileQuery::default()
        };
        let short = Duration::from_millis(20);
        // Пока снимок занят, просмотр стоит на месте, как на большом диске.
        let busy = svc.shared.index.lock().unwrap();
        assert!(!svc.catch_up(&last, short));
        assert!(!svc.catch_up(&last, short));
        assert_eq!(svc.shared.flights.lock().unwrap().len(), 1);
        std::fs::write(dir.join("новый.txt"), "x").unwrap();
        drop(busy);
        assert!(svc.catch_up(&last, Duration::from_secs(20)));
        assert_eq!(svc.find(&last, Clock::system()).hits.len(), 1);
        svc.wait();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Папку переименовали, на её место встала другая: Windows называет только ту, где они лежат.
    #[test]
    fn a_folder_swapped_under_the_same_name_is_read_again() {
        let dir = std::env::temp_dir().join(format!("alfred-files-swap-{}", std::process::id()));
        for file in ["А/отчёт.txt", "Б/письмо.txt"] {
            let file = dir.join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "x").unwrap();
            std::thread::sleep(Duration::from_millis(30));
        }
        let changes = Arc::new(Changes::default());
        changes.begin();
        let opts = BuildOptions::default();
        let (roots, told) = (vec![dir.clone()], Arc::clone(&changes));
        let svc = IndexService::watched(roots, None, opts, told, None).unwrap();
        svc.wait();
        std::fs::rename(dir.join("А"), dir.join("В")).unwrap();
        std::fs::rename(dir.join("Б"), dir.join("А")).unwrap();
        changes.note(dir.clone());
        for name in ["письмо", "отчёт"] {
            let q = FileQuery::named(name);
            assert!(svc.current(&q));
            let hits = svc.find(&q, Clock::system()).hits;
            assert!(hits.len() == 1 && hits[0].path.exists(), "{name}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
