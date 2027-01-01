//! Фоновое обучение карт программ, без таймеров.
//!
//! Автообучение по смене окна: хук `EVENT_SYSTEM_FOREGROUND` будит поток обучения только когда
//! впереди оказалась другая программа; через [`SETTLE`] тишины (короткие перебросы Alt+Tab не
//! в счёт) окно читается пассивно. Ни опроса, ни таймеров: поток спит на канале, единственные
//! ожидания — [`SETTLE`] и пауза перед изучением. Тот же поток ведёт уроки без хозяина (`solo.rs`).
//!
//! Сам Альфред меню не раскрывает: мигающие в чужой программе меню хозяин принял бы за сбой.
//! Раскрывать их в тишине разрешает `ALFRED_AUTOLEARN=1`; любое событие фокуса или ввода это
//! останавливает. `ALFRED_AUTOLEARN=0` выключает всё: окна даже не читаются. Личные программы и
//! окна (почта, переписка, банк, браузер) не читаются и не раскрываются никогда.
//!
//! Спящий Альфред не делает ничего: ни опроса, ни таймера. Окно впереди смотрится только когда
//! цикл бодрствует (слышна речь или идёт ход) и не чаще раза в [`POLL_EVERY`], а ещё один раз
//! после каждого хода. Если впереди другая программа, спрашивается [`MapScheduler`]; читать окно
//! он разрешает лишь когда хозяин молчал [`QUIET_FOR`], то есть в первый миг пробуждения после
//! паузы. Во время хода тишины нет, и расписание отвечает дёшево: окно не читается.

use std::cell::Cell;
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

#[cfg(windows)]
use alfred_app_maps::AfterExplore;
use alfred_app_maps::{Foreground, MapScheduler, Tick};
use alfred_desktop::{UiExplore, UiSnapshot};
use alfred_domain::{AppId, WindowRef};

/// Окно впереди смотрится не чаще этого, пока цикл бодрствует.
pub(crate) const POLL_EVERY: Duration = Duration::from_secs(2);
/// Столько хозяин молчит, прежде чем разрешено читать окно.
pub(crate) const QUIET_FOR: Duration = Duration::from_secs(30);
/// Одно чтение окна занимает не дольше этого.
pub(crate) const READ_BUDGET: Duration = Duration::from_millis(1500);
/// Изучение с раскрытием меню начинается через столько после конца хода, если хозяин молчит.
/// Единственный сон на всё изучение: без таймеров и опроса.
pub(crate) const EXPLORE_AFTER: Duration = Duration::from_secs(45);

/// Столько фокус должен простоять на месте, прежде чем окно считается «рабочим»: переброс
/// Alt+Tab короче этого срока обучение не запускает.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) const SETTLE: Duration = Duration::from_millis(1500);
/// Изучение с раскрытием меню после смены окна начинается через столько: хозяин за это время
/// успевает «затихнуть» (нужна тишина [`alfred_app_maps::MIN_IDLE_SECS`], запас на чтение окна).
pub(crate) const FOCUS_EXPLORE_AFTER: Duration =
    Duration::from_secs(alfred_app_maps::MIN_IDLE_SECS + 5);

/// Как Альфред учится сам, без просьбы.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SelfStudy {
    /// Никак.
    Off,
    /// Читает окно впереди, ничего в нём не раскрывая.
    Reads,
    /// В тишине раскрывает и меню.
    OpensMenus,
}

impl SelfStudy {
    /// Из `ALFRED_AUTOLEARN`. Без переменной и при непонятном значении только чтение.
    pub(crate) fn from_var(var: Option<&OsString>) -> Self {
        let says =
            |words: [&str; 3]| var.is_some_and(|v| words.iter().any(|w| v.eq_ignore_ascii_case(w)));
        if says(["0", "false", "off"]) {
            Self::Off
        } else if says(["1", "true", "on"]) {
            Self::OpensMenus
        } else {
            Self::Reads
        }
    }
}

/// Что цикл сообщает обучению.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Beat {
    /// Цикл проснулся: началась речь или ход.
    Wake,
    /// Любое другое событие, пока цикл бодрствует.
    Activity,
    /// Ход закончен.
    Done,
}

/// Программа впереди.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Front {
    /// Какая.
    pub(crate) app: AppId,
    /// Подсказка версии.
    pub(crate) version: Box<str>,
    /// Её окно.
    pub(crate) window: WindowRef,
}

/// Что обучению нужно знать о рабочем столе.
pub(crate) trait Probe {
    /// Программа впереди; `None` — окна нет, программа неизвестна или заголовок окна личный.
    fn foreground(&self) -> Option<Front>;
    /// Закрывает ли окно весь монитор (игра, видео на весь экран).
    fn fullscreen(&self, window: WindowRef) -> bool;
    /// Файл программы окна; `None`: не прочитать.
    fn exe(&self, _window: WindowRef) -> Option<PathBuf> {
        None
    }
    /// Проверка перед самым началом изучения (в его потоке): хозяин не трогает ввод, питание не от
    /// батареи, нет игры, и впереди всё то же окно.
    fn explore_gate(&self, window: WindowRef) -> Box<dyn Fn() -> bool + Send>;
}

/// Фоновый учитель карт на событиях цикла.
pub(crate) struct Learner<P, S, X> {
    sched: MapScheduler,
    probe: P,
    snapshot: S,
    explorer: X,
    /// Разрешено ли раскрывать меню без просьбы.
    opens_menus: bool,
    /// Через сколько после хода начинать изучение.
    explore_after: Duration,
    /// Через сколько после смены окна начинать изучение.
    focus_explore_after: Duration,
    awake: bool,
    last_poll: Option<Instant>,
    last_turn_end: Option<Instant>,
    /// Программы и версии, у которых паспорт в этом запуске уже проверен.
    passports: std::collections::HashSet<(AppId, Box<str>)>,
    /// Окно впереди при последнем осмотре: по нему после хода назначается изучение.
    front: Option<Front>,
    /// Что видели впереди в прошлый раз: пока то же самое, расписание не спрашиваем.
    last_seen: Option<(AppId, WindowRef)>,
    /// Прошлый ответ был «занят» или «игра»: на следующем осмотре спросим снова.
    retry: bool,
}

impl<P: Probe, S: UiSnapshot, X: UiExplore + Clone + 'static> Learner<P, S, X> {
    /// Учитель над расписанием, столом, чтением окон и изучением.
    pub(crate) fn new(sched: MapScheduler, probe: P, snapshot: S, explorer: X) -> Self {
        Self {
            sched,
            probe,
            snapshot,
            explorer,
            opens_menus: false,
            explore_after: EXPLORE_AFTER,
            focus_explore_after: FOCUS_EXPLORE_AFTER,
            awake: false,
            last_poll: None,
            last_turn_end: None,
            passports: std::collections::HashSet::new(),
            front: None,
            last_seen: None,
            retry: false,
        }
    }

    /// Раскрывать ли меню в тишине.
    pub(crate) fn opening_menus(mut self, yes: bool) -> Self {
        self.opens_menus = yes;
        self
    }

    /// Программа впереди, если учиться в ней можно: в почте, переписке, банке и браузере подписи
    /// это данные хозяина.
    fn in_front(&self) -> Option<Front> {
        self.probe
            .foreground()
            .filter(|f| alfred_app_maps::teachable(&f.app))
    }

    /// Событие цикла. `now` — монотонное время, `unix` — секунды Unix для возраста карт.
    pub(crate) fn beat(&mut self, beat: Beat, now: Instant, unix: u64) -> Option<Tick> {
        // Хозяин заговорил или началось дело: изучение с раскрытым меню уступает сразу.
        if beat != Beat::Done {
            self.sched.cancel_explore();
        }
        match beat {
            Beat::Wake if self.awake => self.activity(now, unix),
            Beat::Wake => {
                let quiet = self
                    .last_turn_end
                    .is_none_or(|t| now.saturating_duration_since(t) >= QUIET_FOR);
                self.awake = true;
                self.poll(now, unix, quiet)
            }
            Beat::Activity => self.activity(now, unix),
            Beat::Done => {
                self.awake = false;
                self.last_turn_end = Some(now);
                let tick = self.poll(now, unix, false);
                self.plan_explore(self.explore_after, unix);
                tick
            }
        }
    }

    /// После хода назначить изучение программы впереди. Дёшево: одна проверка окна и таблица
    /// по версиям; если программу уже изучили, ничего не запускается.
    fn plan_explore(&mut self, after: Duration, unix: u64) {
        let Some(front) = self.front.clone().filter(|_| self.opens_menus) else {
            return;
        };
        if self.probe.fullscreen(front.window) {
            return;
        }
        let gate = self.probe.explore_gate(front.window);
        self.sched.explore_later(
            &Foreground {
                app: &front.app,
                version_hint: &front.version,
                window: front.window,
            },
            self.explorer.clone(),
            after,
            unix,
            gate,
        );
    }

    /// Хозяин сменил окно: назначенное или идущее изучение чужого окна останавливается сразу.
    pub(crate) fn interrupt(&self) {
        self.sched.cancel_explore();
    }

    /// Окно впереди простояло [`SETTLE`]: прочитать его пассивно (читать можно в любой миг:
    /// это только чтение) и назначить изучение, если карты версии ещё нет. Изучение само
    /// проверит перед началом тишину ввода, питание, игру и то, что окно всё ещё впереди.
    pub(crate) fn focus(&mut self, now: Instant, unix: u64) -> Option<Tick> {
        self.last_poll = Some(now);
        self.front = self.in_front();
        let front = self.front.clone()?;
        // Незнакомая версия: сначала команды и клавиши из файла, это доли секунды.
        if !self.probe.fullscreen(front.window)
            && let Some(exe) = self.probe.exe(front.window)
            && !on_network(&exe)
        {
            let store = self.sched.store();
            let _ = store.meet(&front.app, &front.version, &exe, || object_names(&exe));
            // Паспорт составляется сразу, до первой просьбы. Нет паспорта этой версии — значит
            // и прошлая попытка не удалась: повторяем, но раз за запуск.
            let seen = (front.app.clone(), front.version.clone());
            if !front.version.is_empty()
                && self.passports.insert(seen)
                && !store.has_passport(&front.app, &front.version)
            {
                let _ = crate::commands::passport::compose(store, &front.app, &front.version, &exe);
            }
        }
        let tick = self.read(&front, unix, true);
        self.plan_explore(self.focus_explore_after, unix);
        tick
    }

    /// Дождаться конца изучения (выход, тесты).
    #[cfg(test)]
    pub(crate) fn settle(&mut self, unix: u64) {
        self.sched.finish_explore(unix);
    }

    /// Событие посреди хода: осмотр не чаще раза в [`POLL_EVERY`], и только бодрствуя.
    fn activity(&mut self, now: Instant, unix: u64) -> Option<Tick> {
        if !self.awake
            || self
                .last_poll
                .is_some_and(|t| now.saturating_duration_since(t) < POLL_EVERY)
        {
            return None;
        }
        self.poll(now, unix, false)
    }

    fn poll(&mut self, now: Instant, unix: u64, idle: bool) -> Option<Tick> {
        self.last_poll = Some(now);
        self.front = self.in_front();
        let front = self.front.clone()?;
        self.read(&front, unix, idle)
    }

    /// Прочитать окно `front`, если расписание разрешает и его ещё не смотрели.
    fn read(&mut self, front: &Front, unix: u64, idle: bool) -> Option<Tick> {
        let seen = (front.app.clone(), front.window);
        if self.last_seen.as_ref() == Some(&seen) && !self.retry {
            return None;
        }
        let Self {
            sched,
            probe,
            snapshot,
            ..
        } = self;
        let tick = sched.tick(
            &Foreground {
                app: &front.app,
                version_hint: &front.version,
                window: front.window,
            },
            snapshot,
            unix,
            || idle,
            || probe.fullscreen(front.window),
        );
        self.retry = matches!(tick, Tick::NotIdle | Tick::GameForeground);
        self.last_seen = Some(seen);
        Some(tick)
    }
}

/// Что получает поток обучения.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Msg {
    /// Впереди другое окно (от хука системы).
    Focus,
    /// Событие цикла.
    #[cfg_attr(not(windows), allow(dead_code))]
    Beat(Beat),
}

/// Когда снова подумать об уроке без хозяина.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) enum Rest {
    /// Учиться нечему: ждать следующей смены окна.
    Idle,
    /// Через столько.
    For(Duration),
}

/// Урок без хозяина; спрашивает, не позвали ли Альфреда.
pub(crate) type SoloStep = Box<dyn FnMut(&dyn Fn() -> bool) -> Rest + Send>;

/// Чего ждёт поток обучения, кроме событий.
#[derive(Clone, Copy)]
enum Wait {
    Nothing,
    /// Окно впереди должно простоять.
    Settle,
    /// Время подумать об уроке.
    Solo(Duration),
}

/// Поток обучения: спит на канале; после смены окна ждёт `settle` без новых событий
/// фокуса (одно ожидание с продлением следующим событием), и только тогда читает окно.
/// Потом, если есть `solo`, один раз просыпается подумать об уроке; учиться нечему — спит до
/// следующей смены окна. Возвращается, когда канал закрыт.
pub(crate) fn drive<P: Probe, S: UiSnapshot, X: UiExplore + Clone + 'static>(
    rx: &Receiver<Msg>,
    learner: &mut Learner<P, S, X>,
    settle: Duration,
    unix: fn() -> u64,
    mut solo: Option<(Duration, SoloStep)>,
) {
    let mut wait = Wait::Nothing;
    loop {
        let limit = match wait {
            Wait::Nothing => None,
            Wait::Settle => Some(settle),
            Wait::Solo(after) => Some(after),
        };
        let msg = match limit {
            None => match rx.recv() {
                Ok(m) => Some(m),
                Err(_) => return,
            },
            Some(limit) => match rx.recv_timeout(limit) {
                Ok(m) => Some(m),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            },
        };
        match (msg, wait) {
            (Some(Msg::Focus), _) => {
                learner.interrupt();
                wait = Wait::Settle;
            }
            (Some(Msg::Beat(b)), _) => {
                learner.beat(b, Instant::now(), unix());
                // Просьба «научись …» могла прийти без смены окна: подумать об уроке ещё раз.
                if b == Beat::Done
                    && matches!(wait, Wait::Nothing)
                    && let Some((first, _)) = &solo
                {
                    wait = Wait::Solo(*first);
                }
            }
            (None, Wait::Solo(after)) => {
                let Some((_, step)) = solo.as_mut().filter(|_| !learner.awake) else {
                    wait = Wait::Solo(after);
                    continue;
                };
                learner.interrupt();
                // Смена окон во время урока своя; голос хозяина урок останавливает.
                let heard = Cell::new(None);
                let rest = step(&|| {
                    while heard.get().is_none()
                        && let Ok(m) = rx.try_recv()
                    {
                        if let Msg::Beat(b) = m {
                            heard.set(Some(b));
                        }
                    }
                    heard.get().is_some()
                });
                if let Some(b) = heard.get() {
                    learner.beat(b, Instant::now(), unix());
                }
                wait = match rest {
                    Rest::Idle => Wait::Nothing,
                    Rest::For(after) => Wait::Solo(after),
                };
            }
            (None, _) => {
                learner.focus(Instant::now(), unix());
                wait = solo
                    .as_ref()
                    .map_or(Wait::Nothing, |(first, _)| Wait::Solo(*first));
            }
        }
    }
}

/// Папка карт: `%LOCALAPPDATA%\alfred\maps`. Без переменной обучения нет.
pub(crate) fn maps_dir(local_app_data: Option<OsString>) -> Option<PathBuf> {
    let base = PathBuf::from(local_app_data.filter(|v| !v.is_empty())?);
    Some(base.join("alfred").join("maps"))
}

/// Секунды Unix сейчас.
#[cfg(windows)]
pub(crate) fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Настоящий стол Windows как источник сведений для обучения.
#[cfg(windows)]
pub(crate) struct WinProbe(pub(crate) alfred_windows::WindowsDesktop);

#[cfg(windows)]
impl Probe for WinProbe {
    fn foreground(&self) -> Option<Front> {
        use alfred_desktop::Desktop;
        let window = self.0.foreground().ok().flatten()?;
        // Свои окна и окна с повышенными правами (интерфейс не прочитать) не учим.
        if window.pid == std::process::id() || self.0.is_elevated(window) {
            return None;
        }
        if !plain_title(&self.0, window) {
            return None;
        }
        let app = self.0.observe(window).ok()?.app;
        // Окна неизвестных программ карте не отдать: у них нет имени.
        (app.as_str() != "unknown").then(|| Front {
            app,
            version: self.0.version_hint(window),
            window,
        })
    }

    fn fullscreen(&self, window: WindowRef) -> bool {
        self.0.is_fullscreen(window)
    }

    fn exe(&self, window: WindowRef) -> Option<PathBuf> {
        self.0.exe_path(window)
    }

    fn explore_gate(&self, window: WindowRef) -> Box<dyn Fn() -> bool + Send> {
        let desk = self.0.clone();
        Box::new(move || {
            use alfred_desktop::Desktop;
            let m = alfred_windows::machine_state();
            alfred_app_maps::may_explore(m.idle_secs, m.on_ac, m.fullscreen)
                && desk.foreground().ok().flatten() == Some(window)
                && plain_title(&desk, window)
        })
    }
}

/// Прочитался ли заголовок окна и не личный ли он.
#[cfg(windows)]
fn plain_title(desk: &alfred_windows::WindowsDesktop, window: WindowRef) -> bool {
    use alfred_desktop::Desktop;
    let title = desk.window_title(window).ok().flatten();
    title.is_some_and(|t| !alfred_app_maps::private_title(&t))
}

/// Учитель над настоящим столом Windows.
#[cfg(windows)]
pub(crate) type WinLearner =
    Learner<WinProbe, alfred_windows::WindowsDesktop, alfred_windows::WindowsDesktop>;

/// Учитель, который хранит карты в `dir`.
#[cfg(windows)]
pub(crate) fn windows_learner(dir: &std::path::Path, after: Option<AfterExplore>) -> WinLearner {
    let mut sched = MapScheduler::new(alfred_app_maps::MapStore::new(dir), READ_BUDGET);
    if let Some(after) = after {
        sched = sched.with_after_explore(after);
    }
    Learner::new(
        sched,
        WinProbe(alfred_windows::WindowsDesktop::new()),
        alfred_windows::WindowsDesktop::new(),
        alfred_windows::WindowsDesktop::new(),
    )
}

/// Ручка потока обучения: события цикла уходят ему по каналу, смену окна он ловит сам.
#[cfg(windows)]
pub(crate) struct Teacher {
    /// `None`: самообучение выключено, и потока нет.
    tx: Option<std::sync::mpsc::Sender<Msg>>,
}

#[cfg(windows)]
impl Teacher {
    /// Запустить обучение с картами в `dir`; как учиться, говорит `ALFRED_AUTOLEARN`
    /// ([`SelfStudy`]). `after` — урок «Школы программ» после изучения.
    pub(crate) fn start_from_env(
        dir: &std::path::Path,
        after: Option<AfterExplore>,
        solo: Option<SoloStep>,
    ) -> Option<Self> {
        let how = SelfStudy::from_var(std::env::var_os("ALFRED_AUTOLEARN").as_ref());
        if how == SelfStudy::Off {
            return Some(Self { tx: None });
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let mut learner = windows_learner(dir, after).opening_menus(how == SelfStudy::OpensMenus);
        let solo = solo.map(|step| (alfred_lessons::SOLO_IDLE, step));
        std::thread::Builder::new()
            .name("alfred-learn".into())
            .spawn(move || drive(&rx, &mut learner, SETTLE, unix_now, solo))
            .ok()?;
        let hook = tx.clone();
        // Окно, что уже впереди, событий не даст: первый осмотр заказываем сами.
        let _ = tx.send(Msg::Focus);
        let _ = alfred_windows::watch_foreground(move || hook.send(Msg::Focus).is_ok());
        Some(Self { tx: Some(tx) })
    }

    /// Событие цикла (не ждёт).
    pub(crate) fn beat(&self, beat: Beat) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(Msg::Beat(beat));
        }
        // После отправки: урок, начавшийся между ними, найдёт зов в очереди.
        #[cfg(feature = "brain")]
        if beat != Beat::Done {
            crate::lessons::working::call();
        }
    }
}

/// Программу с сетевого диска не читаем.
pub(crate) fn on_network(exe: &std::path::Path) -> bool {
    #[cfg(windows)]
    {
        alfred_windows::on_network(exe)
    }
    #[cfg(not(windows))]
    {
        let _ = exe;
        false
    }
}

/// Имена объектов программы из её библиотеки типов; вне Windows их неоткуда взять.
fn object_names(exe: &std::path::Path) -> Vec<String> {
    #[cfg(windows)]
    {
        alfred_windows::object_names(exe)
    }
    #[cfg(not(windows))]
    {
        let _ = exe;
        Vec::new()
    }
}

#[cfg(test)]
mod tests;
