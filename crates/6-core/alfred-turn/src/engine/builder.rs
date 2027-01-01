//! Сборка движка: стол, руки, настройки, карты и обновления списка программ.

use super::{
    APPS_WAIT, AppListing, Arc, Clock, Desktop, EarlyState, Executor, FileHands, IdGen, Instant,
    IntentLog, MapStore, MemoryHands, Parser, Policy, Receiver, SystemSettings, TaskHands,
    TurnConfig, TurnEngine, UiHands, WebHands,
};

impl<D: Desktop, C: Clock, L: IntentLog> TurnEngine<D, C, L> {
    /// Собрать движок со встроенным каталогом программ.
    pub fn new(desktop: D, clock: C, log: L, cfg: TurnConfig) -> Self {
        let parser = Parser::default();
        let mut exec = Executor::new(desktop, clock, log, cfg.exec);
        exec.set_twins(parser.site_twins());
        Self {
            policy: Policy::new(cfg.protection),
            parser,
            exec,
            ids: IdGen::new(),
            cfg,
            early: EarlyState::default(),
            app_updates: None,
            apps_pending: false,
            smart: crate::smart::Smart::default(),
            lived: crate::experience::Lived::default(),
            kept: crate::pages::Kept::default(),
            check: None,
            judge: None,
            check_task: String::new(),
            answered: None,
            worked_in: None,
            told: None,
            remote_task: false,
            later: crate::later::Later::default(),
            base: Instant::now(),
            asked: None,
            packs: std::collections::VecDeque::new(),
            safety: crate::safety_cmd::Table::default(),
            checkpoint: std::sync::Mutex::default(),
            amend: crate::amend::Amend::default(),
            picture: Vec::new(),
            resumed: None,
            agreed: None,
            own_alone: std::cell::Cell::new(false),
            leaves: crate::leaves::Board::default(),
            code: None,
        }
    }

    /// Хранить контрольную точку долгого дела в файле: она переживёт перезапуск.
    #[must_use]
    pub fn with_checkpoint_file(mut self, path: impl AsRef<std::path::Path>) -> Self {
        self.checkpoint = std::sync::Mutex::new(crate::checkpoint::Store::at(path.as_ref()));
        self
    }

    /// Подключить руки внутри программ: без них «нажми …», «напечатай …» и меню отвечают отказом
    /// (печать клавишами работает, но набранное нельзя проверить чтением поля).
    #[must_use]
    pub fn with_hands(mut self, hands: Arc<dyn UiHands>) -> Self {
        self.exec = self.exec.with_hands(hands);
        self
    }

    /// Подключить изучение интерфейса: «изучи блокнот» раскрывает меню в фоне и учит карту.
    #[must_use]
    pub fn with_explorer(mut self, explorer: Arc<dyn alfred_desktop::UiExplore>) -> Self {
        self.exec = self.exec.with_explorer(explorer);
        self
    }

    /// Подключить глаза: холст программы виден мозгу вместе с кнопками.
    #[must_use]
    pub fn with_eyes(mut self, eyes: Arc<dyn alfred_desktop::WindowEyes>) -> Self {
        self.exec = self.exec.with_eyes(eyes);
        self
    }

    /// Подключить системные настройки («включи тёмную тему», «громче», «верни как было»).
    /// Без них такие просьбы отвечают отказом: исполнителю нечем менять систему.
    #[must_use]
    pub fn with_settings(mut self, settings: Arc<dyn SystemSettings>) -> Self {
        self.exec = self.exec.with_settings(settings);
        self
    }

    /// Подключить Chrome: «открой ютуб», «найди в гугле …», «прочитай страницу», «назад».
    #[must_use]
    pub fn with_web(mut self, web: Arc<dyn WebHands>) -> Self {
        self.exec = self.exec.with_web(web);
        self
    }

    /// Подключить карман: «достань код из почты».
    #[must_use]
    pub fn with_pocket(mut self, pocket: Arc<std::sync::Mutex<alfred_pocket::Pocket>>) -> Self {
        self.exec = self.exec.with_pocket(pocket);
        self
    }

    /// Подключить файлы: «найди файл …», «открой папку …», «удали файл …».
    #[must_use]
    pub fn with_files(mut self, files: Arc<dyn FileHands>) -> Self {
        self.exec = self.exec.with_files(files);
        self
    }

    /// Подключить память: «запомни …», «что ты помнишь про …», «забудь …».
    #[must_use]
    pub fn with_memory(mut self, memory: Arc<dyn MemoryHands>) -> Self {
        self.exec = self.exec.with_memory(memory);
        self.share_about();
        self
    }

    /// Подключить журнал падений: «почему закрылась игра».
    #[must_use]
    pub fn with_crashes(mut self, log: Arc<dyn alfred_exec::CrashLog>) -> Self {
        self.exec = self.exec.with_crashes(log);
        self
    }

    /// Подключить рисование: «нарисуй в Paint …», «сделай в Figma …».
    #[must_use]
    pub fn with_draw(mut self, draw: Arc<dyn alfred_exec::DrawHands>) -> Self {
        self.exec = self.exec.with_draw(draw);
        self
    }

    /// Подключить руки в систему: настройки, Корзина, блокировка, выключение.
    #[must_use]
    pub fn with_system(mut self, system: Arc<dyn alfred_exec::SystemHands>) -> Self {
        self.exec = self.exec.with_system(system);
        self
    }

    /// Подключить свой плеер: «открой плеер», «включи нашиды».
    #[must_use]
    pub fn with_own_player(mut self, player: Arc<dyn alfred_exec::OwnPlayer>) -> Self {
        self.exec = self.exec.with_own_player(player);
        self
    }

    /// Подключить окна Альфреда: «создай окно с покупками», «закрой его».
    #[must_use]
    pub fn with_own_windows(mut self, windows: Arc<dyn alfred_exec::OwnWindows>) -> Self {
        self.exec = self.exec.with_own_windows(windows);
        self
    }

    /// Подключить того, кто показывает красное: без него «Полный доступ» не включается.
    #[must_use]
    pub fn with_alarm(mut self, alarm: Arc<dyn alfred_exec::Alarm>) -> Self {
        self.exec = self.exec.with_alarm(alarm);
        self
    }

    /// Подключить того, кто показывает дела на экране, см. [`alfred_exec::Observer`].
    #[must_use]
    pub fn with_observer(mut self, observer: alfred_exec::Observer) -> Self {
        self.exec = self.exec.with_observer(observer);
        self
    }

    /// Подключить каталог программ: «установи X».
    #[must_use]
    pub fn with_packages(mut self, packages: Arc<dyn alfred_exec::PackageHands>) -> Self {
        self.exec = self.exec.with_packages(packages);
        self
    }

    /// Подключить дела: «напомни через 10 минут …», «поставь таймер».
    #[must_use]
    pub fn with_tasks(mut self, tasks: Arc<dyn TaskHands>) -> Self {
        self.exec = self.exec.with_tasks(tasks);
        self
    }

    /// Подключить карты программ: «нажми …» в программе с картой идёт горячей клавишей,
    /// если она есть в карте (самый быстрый путь).
    #[must_use]
    pub fn with_maps(mut self, store: MapStore) -> Self {
        self.exec = self.exec.with_maps(store);
        self
    }

    /// Подключить источник программ из индекса установленных: каждый присланный список
    /// подменяет расширение каталога на границе следующего хода (не посреди разбора фразы).
    #[must_use]
    pub fn with_app_updates(mut self, updates: Receiver<Vec<AppListing>>) -> Self {
        self.app_updates = Some(updates);
        self
    }

    /// Сразу подменить программы из индекса установленных ([`Parser::extend`]).
    pub fn extend_apps(&mut self, apps: impl IntoIterator<Item = AppListing>) {
        self.parser.extend(apps);
        self.exec.set_twins(self.parser.site_twins());
    }

    /// Применить присланные списки программ; из очереди берётся самый свежий. Без ожидания.
    pub(crate) fn sync_apps(&mut self) {
        let Some(rx) = &self.app_updates else {
            return;
        };
        // Первый индекс без кэша собирается секунды: один раз ждём его, дальше без ожидания.
        let first = std::mem::take(&mut self.apps_pending)
            .then(|| rx.recv_timeout(APPS_WAIT).ok())
            .flatten();
        let latest = rx.try_iter().last().or(first);
        if let Some(apps) = latest {
            self.extend_apps(apps);
        }
    }

    /// Подключить мозг по картинке: последняя ступень нажатия, когда код, имя и надпись не нашли.
    #[must_use]
    pub fn with_looker(mut self, looker: Arc<dyn alfred_exec::Looker>) -> Self {
        self.exec = self.exec.with_looker(looker);
        self
    }

    /// Показывать ли мозгу снимки окна по его просьбе.
    #[must_use]
    pub fn with_pictures(mut self, on: bool) -> Self {
        self.exec = self.exec.with_pictures(on);
        self
    }

    /// Нумеровать нажимаемое на снимках для мозга.
    #[must_use]
    pub fn with_numbers(mut self, on: bool) -> Self {
        self.exec = self.exec.with_numbers(on);
        self
    }

    /// Подключить самопроверку шагов.
    #[must_use]
    pub fn with_check(mut self, check: Box<dyn crate::StepCheck>) -> Self {
        self.check = Some(std::sync::Mutex::new(check));
        self
    }

    /// Подключить того, кто по словам хозяина решает, просил ли он о шаге сам. Без него после чужого
    /// текста можно только то, что видно по самим словам.
    #[must_use]
    pub fn with_judge(mut self, judge: Box<dyn crate::AskedJudge>) -> Self {
        self.judge = Some(std::sync::Mutex::new(crate::judge::Judge::new(judge)));
        self
    }
}
