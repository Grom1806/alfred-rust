//! Исполнитель: входная точка для всех действий.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use alfred_app_maps::MapStore;
use alfred_desktop::{Desktop, UiHands};
use alfred_domain::{ActionKind, ActionOutcome, ActionRequest, Evidence, Fingerprint, WebTabOp};
use alfred_health::CrashLog;

use crate::draft::Drafting;
use crate::drag;
use crate::front;
use crate::map_cache::MapCache;
use crate::screen::asked_file::ReadFor;
use crate::services::{Detail, DrawHands, FileHands, MemoryHands, TaskHands, WebHands};
use crate::settings::{SystemSettings, UndoStack};
use crate::window_cmd::Cmd;
use crate::{CancelToken, Clock, ExecConfig, IntentLog};
use crate::{
    app_cmd, close_app, hands, open_app, settings, tab_close, tab_many, ui_ops, window_cmd, world,
};

/// Единственный исполнитель настоящих действий.
///
/// Политику (можно ли) проверяет вызывающий: исполнитель ей доверяет и отвечает только за
/// «как»: журнал намерения, защиту от повтора, проверку результата, отмену.
pub struct Executor<D, C, L> {
    pub(crate) desktop: D,
    pub(crate) clock: C,
    pub(crate) log: L,
    pub(crate) cfg: ExecConfig,
    /// Руки внутри программ; без них нажатие, печать и меню отвечают отказом.
    pub(crate) hands: Option<Arc<dyn UiHands>>,
    /// Системные настройки (тема, громкость…); без них такие просьбы отвечают отказом.
    pub(crate) settings: Option<Arc<dyn SystemSettings>>,
    /// Записи отката настроек для «верни как было».
    pub(crate) undo: UndoStack,
    /// Секундомер хозяина.
    pub(crate) watch: Mutex<crate::watch::Stopwatch>,
    /// Последняя выдача поиска: «открой третий» после того, как открыт второй.
    pub(crate) found: Mutex<crate::found::Last>,
    /// Открытые ролики, которые ещё должны пойти.
    pub(crate) video: crate::video::Expected,
    /// Карты программ: горячие клавиши для нажатия «в программе с картой».
    pub(crate) maps: Option<MapCache>,
    /// Изучение интерфейса по просьбе «изучи программу».
    pub(crate) explorer: Option<Arc<dyn alfred_desktop::UiExplore>>,
    /// Chrome: сайты, поиск, чтение страницы; без него такие просьбы отвечают отказом.
    pub(crate) web: Option<Arc<dyn WebHands>>,
    /// Карман с кодами входа; без него «достань код» отвечает отказом.
    pub(crate) pocket: Option<Arc<std::sync::Mutex<alfred_pocket::Pocket>>>,
    /// Куда хозяин в этой просьбе разрешил вписать свои данные.
    pub(crate) form: Mutex<Option<alfred_pocket::Site>>,
    /// Файлы и папки.
    pub(crate) files: Option<Arc<dyn FileHands>>,
    /// Просьба, в которой слово о времени стало именем («удали папку завтра»): удалять и переносить
    /// можно только названное в ней и только при полном совпадении имени.
    pub(crate) exact_in: Option<Box<str>>,
    /// Выделенный текст, который хозяин просит записать: в файл он идёт как есть, мимо мозга.
    pub(crate) selected: Mutex<Option<Box<str>>>,
    /// Хозяин сам просил обновить страницу.
    pub(crate) refresh: bool,
    /// Таблица защиты: что хозяин открыл, о чём велел спрашивать.
    pub(crate) safety: alfred_domain::Safety,
    /// Просьба хозяина, и хватает ли на этом уровне защиты её слов для ответа на вопрос программы.
    pub(crate) told: Option<(Box<str>, bool)>,
    /// Откуда говорит хозяин: шаги мозга об этом сами не говорят.
    pub(crate) channel: alfred_domain::Channel,
    /// «Стоп» идущей просьбы: им прерывается долгое чтение того, что впереди.
    pub(crate) stop: CancelToken,
    /// Фраза, которую хозяин ещё договаривает, а начало её уже делается.
    pub(crate) phrase: Mutex<Option<crate::Phrase>>,
    /// Когда началось первое дело этой просьбы.
    pub(crate) first_deed: Mutex<Option<Duration>>,
    /// Мозг увидел переписку по просьбе только прочитать: до конца просьбы он лишь отвечает.
    pub(crate) reading: AtomicBool,
    /// Мозг сам попросил страницу впереди: слов о ней в просьбе не нужно.
    pub(crate) page_wanted: AtomicBool,
    /// Окно и заголовок, которые были перед хозяином, когда он говорил, если впереди уже другое.
    pub(crate) looked: Mutex<Option<(alfred_domain::WindowRef, Box<str>)>>,
    /// Поле, для которого мозг пишет черновик ответа, до того как его заберёт ход.
    pub(crate) draft: Mutex<Option<crate::DraftPlace>>,
    /// Мозг в этой просьбе видел переписку: её кнопки и ссылки называет хозяин.
    pub(crate) lettered: AtomicBool,
    /// Личное окно, которое открыла эта просьба.
    pub(crate) loan: Mutex<crate::screen::opened::Loan>,
    /// «Полный доступ» и тот, кто показывает красное.
    pub(crate) full: crate::full::Full,
    /// Память о хозяине.
    pub(crate) memory: Option<Arc<dyn MemoryHands>>,
    /// Напоминания и таймеры.
    pub(crate) tasks: Option<Arc<dyn TaskHands>>,
    pub(crate) system: Option<Arc<dyn crate::SystemHands>>,
    /// Окно своего плеера.
    pub(crate) own_player: Option<Arc<dyn crate::OwnPlayer>>,
    /// Окна Альфреда, которые он собирает сам.
    pub(crate) own_windows: Option<Arc<dyn crate::OwnWindows>>,
    /// Когда показали своё окно и что тогда было впереди.
    pub(crate) own_last: Mutex<Option<(Duration, Option<alfred_domain::WindowRef>)>>,
    /// Руки в каталог программ.
    pub(crate) packages: Option<Arc<dyn crate::PackageHands>>,
    /// Программа, найденная мозгом и ждущая «да».
    pub(crate) offer: crate::packages::Offer,
    /// Программы с сайтом того же имени и слова в заголовке его вкладки (`twin`).
    pub(crate) twins: Vec<crate::twin::SiteTwin>,
    /// Документы, которые прочитала эта просьба.
    pub(crate) papers: Mutex<Vec<crate::PaperText>>,
    /// Что из прочитанного мозг уже увидел: имя файла и его текст, если показан весь.
    pub(crate) seen: Mutex<Vec<(Box<str>, crate::Seen)>>,
    /// Какой просьбе принадлежит прочитанное.
    pub(crate) read_for: Mutex<ReadFor>,
    /// Документ, за который мозг макета берётся наперёд.
    pub(crate) drafting: Mutex<Drafting>,
    /// Рисование в Paint и векторные программы.
    pub(crate) draw: Option<Arc<dyn DrawHands>>,
    pub(crate) crashes: Option<Arc<dyn CrashLog>>,
    /// Подробность последнего действия «в мир» (см. [`Executor::take_detail`]).
    ///
    /// Слот у каждого потока свой: действия плана могут идти одновременно, и подробность одного
    /// не должна достаться другому.
    pub(crate) detail: Mutex<HashMap<std::thread::ThreadId, Detail>>,
    /// Кому рассказать подробность сразу, до конца действия.
    pub(crate) observer: Option<crate::Observer>,
    /// Таблица номеров элементов экрана для строк плана (`press #12`).
    pub(crate) screen: crate::screen::ScreenState,
    /// Чтение окна впереди, начатое, пока хозяин говорит.
    pub(crate) ahead: crate::screen::Ahead,
    /// Окно, в котором идёт дело.
    pub(crate) aim: crate::aim::Aim,
    /// Вид окна перед нажатием, действие которого ещё не видно.
    pub(crate) pressed: crate::after_press::Pressed,
    /// Вкладки браузера, из которых уходили свои шаги.
    pub(crate) way_back: crate::way_back::WayBack,
    /// Набор, которого в поле не видно: тот же текст следом не набирается.
    pub(crate) unseen: hands::Unseen,
    /// Недавние успехи по отпечатку: время (по часам исполнителя) и чем подтверждены.
    recent: Mutex<HashMap<Fingerprint, (Duration, Evidence)>>,
    /// Последний использованный элемент: опора для выбора среди одноимённых.
    pub(crate) anchor: crate::resolve::Anchor,
    /// Какой путь к шагу (кнопка или клавиши) в какой программе получался лучше.
    pub(crate) routes: crate::route_memory::RouteMemory,
    /// Последнее нажатие нашло цель на снимке окна, а не в дереве.
    pub(crate) sighted: AtomicBool,
    /// Освоенные умения программ: проверенные способы подсказываются мозгу.
    pub(crate) mastery: Option<crate::mastery::Experience>,
    /// Глаза: холст программы для мозга.
    pub(crate) eyes: Option<Arc<dyn alfred_desktop::WindowEyes>>,
    /// Мозг по картинке: называет, где нажать, когда код, имя и надпись не нашли (`look_press`).
    pub(crate) looker: Option<Arc<dyn crate::Looker>>,
    /// Можно ли показывать мозгу снимки окна.
    pub(crate) pictures: bool,
    /// Номера на снимке: мозг называет номер, а не точку (`numbered`).
    pub(crate) numbers: bool,
    /// Сколько раз мозг смотрел картинку в текущей просьбе (ход и счётчик): не больше двух.
    pub(crate) looks: std::sync::Mutex<Option<(alfred_domain::TurnId, u8)>>,
    /// В каком ходу мы открыли окно печати: `Enter` в нём там не нажимается.
    pub(crate) printing: std::sync::Mutex<Option<alfred_domain::TurnId>>,
    /// Кнопки «Печать», которые мозг уже нажал в этой просьбе.
    pub(crate) printed: std::sync::Mutex<Vec<Box<[i32]>>>,
    /// Вкладки, закрытые последней просьбой «закрой остальные»: столько же вернёт «верни вкладки».
    pub(crate) closed_tabs: std::sync::Mutex<tab_many::Closed>,
    /// Снимок, который мозг видел по `look image`: от него считаются точки `click x y`.
    pub(crate) shot: std::sync::Mutex<Option<crate::picture_act::Shot>>,
    /// Копии держат потоки, которые ещё смотрят на холст: пока они живы, новых нет.
    pub(crate) looking: Arc<()>,
    /// Свой предел ожидания холста и свойств вместо рабочих. Только для тестов: проверка защиты
    /// не должна зависеть от скорости отладочной сборки.
    pub(crate) look_wait: Option<std::time::Duration>,
}

impl<D: Desktop, C: Clock, L: IntentLog> Executor<D, C, L> {
    /// Собрать исполнитель из рабочего стола, часов, журнала и настроек.
    pub fn new(desktop: D, clock: C, log: L, cfg: ExecConfig) -> Self {
        Self {
            desktop,
            clock,
            log,
            cfg,
            hands: None,
            settings: None,
            undo: UndoStack::default(),
            watch: Mutex::default(),
            found: Mutex::default(),
            video: crate::video::Expected::default(),
            maps: None,
            explorer: None,
            web: None,
            pocket: None,
            form: Mutex::default(),
            files: None,
            exact_in: None,
            selected: Mutex::default(),
            refresh: false,
            told: None,
            channel: alfred_domain::Channel::Text,
            stop: CancelToken::new(),
            phrase: Mutex::new(None),
            first_deed: Mutex::new(None),
            reading: AtomicBool::new(false),
            page_wanted: AtomicBool::new(false),
            looked: Mutex::new(None),
            draft: Mutex::new(None),
            lettered: AtomicBool::new(false),
            loan: Mutex::default(),
            safety: alfred_domain::Safety::STANDARD,
            full: crate::full::Full::default(),
            memory: None,
            tasks: None,
            system: None,
            own_player: None,
            own_windows: None,
            own_last: Mutex::new(None),
            packages: None,
            offer: crate::packages::Offer::default(),
            twins: Vec::new(),
            papers: Mutex::default(),
            seen: Mutex::default(),
            read_for: Mutex::default(),
            drafting: Mutex::default(),
            draw: None,
            crashes: None,
            detail: Mutex::new(HashMap::new()),
            observer: None,
            screen: crate::screen::ScreenState::default(),
            ahead: crate::screen::Ahead::default(),
            aim: crate::aim::Aim::default(),
            pressed: crate::after_press::Pressed::default(),
            way_back: crate::way_back::WayBack::default(),
            unseen: hands::Unseen::default(),
            recent: Mutex::new(HashMap::new()),
            anchor: crate::resolve::Anchor::default(),
            routes: crate::route_memory::RouteMemory::default(),
            sighted: AtomicBool::new(false),
            mastery: None,
            eyes: None,
            looker: None,
            pictures: true,
            numbers: false,
            looks: std::sync::Mutex::new(None),
            printing: std::sync::Mutex::new(None),
            printed: std::sync::Mutex::new(Vec::new()),
            closed_tabs: std::sync::Mutex::new(None),
            shot: std::sync::Mutex::new(None),
            looking: Arc::new(()),
            look_wait: None,
        }
    }

    /// Подключить руки внутри программ (UI Automation). Печать работает и без них, но тогда
    /// набранное нельзя проверить чтением поля.
    #[must_use]
    pub fn with_hands(mut self, hands: Arc<dyn UiHands>) -> Self {
        self.hands = Some(hands);
        self
    }

    /// Подключить системные настройки: тему, курсор, шрифт, мышь, громкость, обои.
    #[must_use]
    pub fn with_settings(mut self, settings: Arc<dyn SystemSettings>) -> Self {
        self.settings = Some(settings);
        self
    }

    /// Хранилище карт, если подключено.
    pub fn map_store(&self) -> Option<&MapStore> {
        self.maps.as_ref().map(MapCache::store)
    }

    /// Подключить карты программ из папки хранилища: нажатие кнопки, у которой в карте есть
    /// горячая клавиша, идёт этой клавишей (если есть руки, умеющие их отправлять).
    #[must_use]
    pub fn with_maps(mut self, store: MapStore) -> Self {
        self.routes.attach(store.dir().join("routes.txt"));
        self.mastery = Some(crate::mastery::Experience::open(store.dir()));
        self.maps = Some(MapCache::new(store));
        self
    }

    /// Подключить Chrome: «открой ютуб», «найди в гугле …», «прочитай страницу».
    #[must_use]
    pub fn with_web(mut self, web: Arc<dyn WebHands>) -> Self {
        self.web = Some(web);
        self
    }

    /// Подключить карман: «достань код из почты».
    #[must_use]
    pub fn with_pocket(mut self, pocket: Arc<std::sync::Mutex<alfred_pocket::Pocket>>) -> Self {
        self.pocket = Some(pocket);
        self
    }

    /// Подключить файлы: поиск, открытие, копия, перенос, переименование, Корзина.
    #[must_use]
    pub fn with_files(mut self, files: Arc<dyn FileHands>) -> Self {
        self.files = Some(files);
        self
    }

    /// Просьба, где слово о времени входит в имя: удаление и перенос только по полному имени.
    /// `None`: обычный поиск по имени.
    pub fn set_exact_in(&mut self, request: Option<&str>) {
        self.exact_in = request.map(Into::into);
    }

    /// Программы, у которых есть сайт с тем же именем: сама программа, названия сайта через
    /// запятую и его адрес. «Закрой X» закроет то, что открыто.
    pub fn set_twins(&mut self, twins: Vec<(alfred_domain::AppId, String, &'static str)>) {
        let twin = |(app, names, url)| crate::twin::SiteTwin { app, names, url };
        self.twins = twins.into_iter().map(twin).collect();
    }

    /// Просил ли хозяин обновить страницу: без этого `f5` в браузере не нажимается.
    pub const fn set_refresh(&mut self, asked: bool) {
        self.refresh = asked;
    }

    /// Таблица защиты, которую выбрал хозяин.
    pub const fn set_safety(&mut self, safety: alfred_domain::Safety) {
        self.safety = safety;
    }

    /// Откуда пришла нынешняя просьба хозяина.
    pub const fn set_channel(&mut self, channel: alfred_domain::Channel) {
        self.channel = channel;
    }

    /// Мозг уже видел переписку, а просили её только прочитать.
    pub fn only_reading(&self) -> bool {
        self.reading.load(Ordering::Relaxed)
    }

    /// Видел ли мозг переписку с тех пор, как хозяин начал эту просьбу.
    pub fn letters_seen(&self) -> bool {
        self.lettered.load(Ordering::Relaxed)
    }

    /// Начинается новая просьба `wish` с нового экрана: увиденное в прошлой её не держит. Переписку на
    /// самом экране отметит его сборка.
    pub fn new_screen_begins(&self, wish: &str) {
        self.read_begins(wish);
        *self.selected_slot() = None;
        self.reading.store(false, Ordering::Relaxed);
        self.lettered.store(false, Ordering::Relaxed);
        self.page_wanted.store(false, Ordering::Relaxed);
        self.end_loan();
    }

    /// Мозг отвечает по переписке, которую ему показали ещё до конца фразы.
    pub fn letters_were_seen(&self) {
        self.lettered.store(true, Ordering::Relaxed);
    }

    /// Просьба хозяина. `settles`: слова «удали», «замени», «не сохраняй» в ней уже отвечают на такой
    /// же вопрос программы; иначе отвечает только названная хозяином кнопка («нажми Да»).
    pub fn set_told(&mut self, request: Option<&str>, settles: bool) {
        self.told = request.map(|r| (r.into(), settles));
        self.keep_read_for(request);
        self.reading.store(false, Ordering::Relaxed);
        self.lettered.store(false, Ordering::Relaxed);
        self.page_wanted.store(false, Ordering::Relaxed);
        self.end_loan();
    }

    /// Подключить память: «запомни», «что ты помнишь», «забудь».
    #[must_use]
    pub fn with_memory(mut self, memory: Arc<dyn MemoryHands>) -> Self {
        self.memory = Some(memory);
        self
    }

    /// Подключённая память.
    #[must_use]
    pub fn memory(&self) -> Option<&dyn MemoryHands> {
        self.memory.as_deref()
    }

    /// Подключить дела: напоминания и таймеры.
    #[must_use]
    pub fn with_tasks(mut self, tasks: Arc<dyn TaskHands>) -> Self {
        self.tasks = Some(tasks);
        self
    }

    /// Дата и время хозяина строкой для мозга; без дел часов нет.
    #[must_use]
    pub fn clock_line(&self) -> Option<String> {
        let (now, offset) = self.tasks.as_ref()?.now();
        Some(crate::clock::local_line(now, offset))
    }

    /// Что стоит на время, ближайшее первым; без дел пусто.
    #[must_use]
    pub fn agenda(&self) -> Vec<Box<str>> {
        let agenda = self.tasks.as_ref().map(|t| t.agenda());
        agenda.and_then(Result::ok).unwrap_or_default()
    }

    /// Минут от начала 1970 года по часам хозяина; без дел часов нет.
    #[must_use]
    pub fn local_minutes(&self) -> Option<i64> {
        let (now, offset) = self.tasks.as_ref()?.now();
        Some(now.div_euclid(60) + i64::from(offset))
    }

    /// Сведения о компьютере строкой для мозга.
    #[must_use]
    pub fn machine_line(&self) -> Option<String> {
        self.system.as_ref()?.facts().filter(|l| !l.is_empty())
    }

    /// Подключить каталог программ: «установи X».
    #[must_use]
    pub fn with_packages(mut self, packages: Arc<dyn crate::PackageHands>) -> Self {
        self.packages = Some(packages);
        self
    }

    /// Подключить руки в систему: настройки, Корзина, блокировка, выключение.
    #[must_use]
    pub fn with_system(mut self, system: Arc<dyn crate::SystemHands>) -> Self {
        self.system = Some(system);
        self
    }

    /// Когда наступит названное время (см. [`crate::TaskHands::soonest`]).
    pub fn soonest(
        &self,
        minute: u16,
        either_half: bool,
        tomorrow: bool,
    ) -> Option<crate::Reminded> {
        let tasks = self.tasks.as_ref()?;
        tasks.soonest(minute, either_half, tomorrow)
    }

    /// Нажимал ли по снимку окна с прошлого вопроса (ступень «экран без мозга»).
    pub fn take_sighted(&self) -> bool {
        self.sighted
            .swap(false, std::sync::atomic::Ordering::Relaxed)
    }

    /// Построится ли просьба объектами программы: см. [`DrawHands::can_build`].
    pub fn can_build(&self, app: &alfred_domain::AppId, phrase: &str) -> bool {
        self.draw.as_ref().is_some_and(|d| d.can_build(app, phrase))
    }

    /// См. [`crate::WebHands::look_ahead`]: вопрос о мире ищется, пока мозг думает. Перед документом
    /// или перепиской и о том, что хозяин рассказывал сам, спрашивают, скорее всего, о своём.
    pub fn look_ahead(&self, phrase: &str) {
        use crate::screen::about_world::{about_world, told};
        let Some(web) = self.web.as_ref().filter(|_| about_world(phrase)) else {
            return;
        };
        let front = self.desktop.foreground().ok().flatten();
        let facts = self.memory.as_ref().and_then(|m| m.recall(phrase).ok());
        let known = facts.is_some_and(|facts| facts.iter().any(|fact| told(fact, phrase)));
        if !known && front.is_none_or(|w| self.apart_from(w)) {
            web.look_ahead(phrase);
        }
    }

    /// Вопрос хозяина едва ли об этом окне: в нём не документ, не письмо и не переписка.
    fn apart_from(&self, window: alfred_domain::WindowRef) -> bool {
        use crate::screen::document::{about, holds};
        let title = self.desktop.window_title(window).ok().flatten();
        let Some((state, title)) = self.desktop.observe(window).ok().zip(title) else {
            return false;
        };
        let app = state.app.as_str();
        let open = alfred_domain::is_browser(app) || alfred_app_maps::may_capture(app);
        open && !holds(app) && !about(&title) && !alfred_app_maps::private_title(&title)
    }

    /// См. [`crate::WebHands::answer_ready`].
    pub fn answer_ready(&self, kind: &alfred_domain::ActionKind) -> bool {
        let alfred_domain::ActionKind::WebApp { op } = kind else {
            return false;
        };
        let alfred_domain::WebAppOp::Lookup(asked) = &**op else {
            return false;
        };
        let web = self.web.as_ref();
        web.is_some_and(|w| w.answer_ready(asked.as_str()))
    }

    /// Программа впереди, если заголовок её окна прочитан и он не личный («Пароли.xlsx»).
    pub(crate) fn open_front(&self) -> Option<alfred_domain::AppId> {
        let front = self.desktop.foreground().ok().flatten()?;
        let title = self.desktop.window_title(front).ok().flatten()?;
        (!alfred_app_maps::surely_private(&title))
            .then(|| self.foreground_app())
            .flatten()
    }

    /// См. [`DrawHands::about_open`]. Личный документ сам, без слов о нём, мозгу не уходит.
    pub fn about_open(&self) {
        if let Some(d) = &self.draw
            && self.open_front().is_some()
        {
            d.about_open();
        }
    }

    /// См. [`DrawHands::forget_ahead`] и [`crate::WebHands::forget_ahead`].
    pub fn forget_ahead(&self) {
        *self.drafting.lock().unwrap_or_else(PoisonError::into_inner) = Drafting::default();
        if let Some(d) = &self.draw {
            d.forget_ahead();
        }
        if let Some(w) = &self.web {
            w.forget_ahead();
        }
    }

    /// См. [`DrawHands::has_left`].
    pub fn has_left(&self) -> bool {
        self.draw.as_ref().is_some_and(|d| d.has_left())
    }

    /// См. [`DrawHands::forget_left`].
    pub fn forget_left(&self) {
        if let Some(d) = &self.draw {
            d.forget_left();
        }
    }

    /// Подключить журнал падений: «почему закрылась игра».
    #[must_use]
    pub fn with_crashes(mut self, log: Arc<dyn CrashLog>) -> Self {
        self.crashes = Some(log);
        self
    }

    /// Подключить рисование: «нарисуй в Paint», «сделай в Figma …».
    #[must_use]
    pub fn with_draw(mut self, draw: Arc<dyn DrawHands>) -> Self {
        self.draw = Some(draw);
        self
    }

    /// Начало (`true`) и конец (`false`) хода для рук: пока ход идёт, они слушают события окон,
    /// чтобы снимки окон не устаревали. Без рук ничего не делает.
    pub fn turn_events(&self, on: bool) {
        // Сорвавшийся способ мозг доделывает в том же ходу: память о наборе ему ещё нужна.
        if on {
            self.unseen.forget();
        }
        self.hand_events(on);
        self.aim_turn(on);
    }

    /// Только события окон для рук, без окна дела.
    pub(crate) fn hand_events(&self, on: bool) {
        if let Some(h) = self.hands.as_deref() {
            h.turn_events(on);
        }
    }

    /// Сколько записей отката (настроек и файлов) сейчас помнится.
    pub fn undo_depth(&self) -> usize {
        self.undo.len()
    }

    /// Каким «стоп» хозяин прервёт эту просьбу, пока для неё собирается экран.
    pub fn stop_with(&mut self, cancel: &CancelToken) {
        self.stop = cancel.clone();
    }

    /// Хозяин начал новую просьбу: «верни как было» возвращает только последнюю.
    pub fn new_request(&self) {
        self.undo.new_request();
        if let Some(files) = &self.files {
            files.new_request();
        }
        self.no_deed_yet();
        self.printed
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
    }

    /// Отметка «сейчас» в записях отката (см. [`Self::undo_since`]).
    pub fn undo_mark(&self) -> u64 {
        self.undo.mark()
    }

    /// Сколько сделанного после отметки ещё можно откатить.
    pub fn undo_since(&self, mark: u64) -> usize {
        self.undo.since(mark)
    }

    /// Выполнить действие. Всегда возвращает итог, паники и ошибки наружу не идут. Шаг внутри
    /// программы, не получившийся кнопкой, идёт запасным путём (см. `route`).
    pub fn execute(&self, req: &ActionRequest, cancel: &CancelToken) -> ActionOutcome {
        if !self.may_start(&req.kind, cancel) {
            return ActionOutcome::Cancelled {
                before_start: true,
                observed: None,
            };
        }
        match self.warn_first(req, cancel) {
            Ok(()) => self.execute_agreed(req, cancel),
            Err(stopped) => stopped,
        }
    }

    /// То же после «да» хозяина на это самое дело: красная строка уже не нужна.
    pub fn execute_agreed(&self, req: &ActionRequest, cancel: &CancelToken) -> ActionOutcome {
        let Some(_started) = crate::leaving::begin(&req.kind) else {
            return ActionOutcome::Cancelled {
                before_start: true,
                observed: None,
            };
        };
        self.note_deed(&req.kind);
        self.ahead.forget();
        // Любое другое действие могло изменить документ, над которым уже думает мозг макета.
        if !matches!(req.kind, ActionKind::Draw { .. })
            && let Some(d) = &self.draw
        {
            d.drop_ahead();
        }
        if let Err(no_window) = self.await_press(&req.kind, cancel) {
            return no_window;
        }
        self.await_file(&req.kind);
        let hand = match self.aim_before(&req.kind) {
            Ok(hand) => hand,
            Err(stopped) => return stopped,
        };
        self.note_way_back(&req.kind);
        if let Err(hung) = self.wait_ready(&req.kind, cancel) {
            return hung;
        }
        if let Err(uncovered) = self.may_write(&req.kind) {
            return uncovered;
        }
        let seen = self.look_before(&req.kind);
        let mark = self.undo.mark();
        let outcome = self.why_off(self.execute_routed(req, cancel));
        self.note_done(&req.kind, &outcome, mark);
        self.after_step(&req.kind, seen, &outcome);
        self.unseen.after(req, &outcome);
        if crate::aim::in_windows(&req.kind) {
            self.leave_own_window();
        }
        self.aim_after(req, &outcome, hand);
        // Чтение, начатое посреди действия, видело окно до конца перемен.
        self.ahead.forget();
        crate::video::settle(self, cancel, outcome)
    }

    fn app_command(
        &self,
        req: &ActionRequest,
        cmd: &alfred_domain::AppCmd,
        cancel: &CancelToken,
    ) -> ActionOutcome {
        let arg = cmd.arg.as_ref().map(alfred_domain::Target::as_str);
        app_cmd::run(self, req, cmd.app.as_deref(), &cmd.command, arg, cancel)
    }

    /// Одна попытка действия, без запасного пути.
    pub(crate) fn execute_once(&self, req: &ActionRequest, cancel: &CancelToken) -> ActionOutcome {
        let window = |app, cmd| window_cmd::run(self, req, app, cmd, cancel);
        if let Some(outcome) = tab_many::other_browser(self, req) {
            return outcome;
        }
        match &req.kind {
            ActionKind::OpenApp { app } => open_app::run(self, req, app, cancel),
            ActionKind::CloseApp { app } => match crate::twin::tab_instead(self, app, cancel) {
                Some(Ok(tab)) => tab_close::close_logged(self, req, &tab, cancel),
                Some(Err(unsure)) => unsure,
                None => close_app::run(self, req, app, cancel),
            },
            ActionKind::MinimizeApp { app } => window(app, Cmd::Minimize),
            ActionKind::MaximizeApp { app } => window(app, Cmd::Maximize),
            ActionKind::FocusApp { app } => window(app, Cmd::Focus),
            ActionKind::FrontWindow { op } => front::run(self, req, *op, cancel),
            ActionKind::Press { app, target } => {
                hands::press(self, req, app.as_ref(), target.as_str(), cancel)
            }
            ActionKind::LookImage
            | ActionKind::ClickPoint { .. }
            | ActionKind::ClickNumber { .. } => crate::picture_act::run(self, req, cancel),
            ActionKind::TypeText { text } => hands::type_text(self, req, text.as_str(), cancel),
            ActionKind::EditText { edit } => crate::text_edit::run(self, req, edit, cancel),
            ActionKind::AppCommand { cmd } => self.app_command(req, cmd, cancel),
            ActionKind::MenuSelect { app, path } => {
                hands::menu(self, req, app.as_ref(), path.as_str(), cancel)
            }
            ActionKind::Toggle { .. }
            | ActionKind::Select { .. }
            | ActionKind::Expand { .. }
            | ActionKind::SetValue { .. }
            | ActionKind::ReadValue { .. }
            | ActionKind::Scroll { .. } => ui_ops::run(self, req, cancel),
            ActionKind::Key { key } => crate::key::run(self, req, *key, cancel),
            ActionKind::Drag { app, path } => drag::run(self, req, app.as_ref(), path, cancel),
            ActionKind::Mouse { act } => crate::free_mouse::run(self, req, act, cancel),
            ActionKind::SetSetting(cmd) => settings::set(self, req, cmd, cancel),
            ActionKind::WebTab { op } if let Some((names, many)) = tab_close::by_words(op) => {
                tab_close::run(self, req, names, many, cancel)
            }
            ActionKind::WebTab { op } if let Some(job) = tab_many::job(op, self.on_site()) => {
                tab_many::run(self, req, job, cancel)
            }
            ActionKind::WebTab { op: WebTabOp::List } => tab_many::list(self, req, cancel),
            // То же со страницей: без дела на сайте хозяин говорит о той, что перед ним.
            ActionKind::WebBack | ActionKind::WebScroll { .. } | ActionKind::FindOnPage { .. }
                if !self.on_site() =>
            {
                crate::browse::run(self, req, cancel)
            }
            ActionKind::UndoLast => settings::undo_last(self, req, cancel),
            ActionKind::OpenSite { .. }
            | ActionKind::WebSearch { .. }
            | ActionKind::OpenResult { .. }
            | ActionKind::ReadPage
            | ActionKind::WebBack
            | ActionKind::WebScroll { .. }
            | ActionKind::ClickText { .. }
            | ActionKind::UseBrowser { .. }
            | ActionKind::WebTab { .. }
            | ActionKind::FindOnPage { .. }
            | ActionKind::WebApp { .. }
            | ActionKind::FindFile { .. }
            | ActionKind::OpenFile { .. }
            | ActionKind::CopyFile { .. }
            | ActionKind::MoveFile { .. }
            | ActionKind::RenameFile { .. }
            | ActionKind::DeleteFile { .. }
            | ActionKind::RunFile { .. }
            | ActionKind::FindPackage { .. }
            | ActionKind::InstallPackage { .. }
            | ActionKind::FindInstalled { .. }
            | ActionKind::RemovePackage { .. }
            | ActionKind::RestoreFile { .. }
            | ActionKind::CreateFolder { .. }
            | ActionKind::SortFiles { .. }
            | ActionKind::EachFile { .. }
            | ActionKind::AskFolder { .. }
            | ActionKind::WriteFile { .. }
            | ActionKind::Pdf { .. }
            | ActionKind::Remember { .. }
            | ActionKind::Recall { .. }
            | ActionKind::Forget { .. }
            | ActionKind::Remind { .. }
            | ActionKind::RemindAt { .. }
            | ActionKind::Draw { .. }
            | ActionKind::Timers { .. }
            | ActionKind::Wait { .. }
            | ActionKind::Timer { .. } => world::run(self, req, cancel),
            ActionKind::System { .. } => crate::system_hands::run(self, req),
            ActionKind::OwnPlayer { .. } => crate::own_player::run(self, req),
            ActionKind::OwnWindow { .. } => crate::own_window::run(self, req),
        }
    }

    /// Разобрать действия, начатые до сбоя: сверить с рабочим столом БЕЗ повторного запуска.
    pub fn recover(&self) -> Vec<(ActionRequest, ActionOutcome)> {
        self.log
            .pending()
            .into_iter()
            .map(|req| {
                let outcome = match &req.kind {
                    ActionKind::OpenApp { app } => open_app::reconcile(self, app),
                    ActionKind::CloseApp { app } => close_app::reconcile(self, app),
                    ActionKind::MinimizeApp { app } => {
                        window_cmd::reconcile(self, app, Cmd::Minimize)
                    }
                    ActionKind::MaximizeApp { app } => {
                        window_cmd::reconcile(self, app, Cmd::Maximize)
                    }
                    ActionKind::FocusApp { app } => window_cmd::reconcile(self, app, Cmd::Focus),
                    // Нажатое и напечатанное по окнам не проверить, а повторять вслепую нельзя.
                    ActionKind::Press { .. }
                    | ActionKind::LookImage
                    | ActionKind::ClickPoint { .. }
                    | ActionKind::ClickNumber { .. }
                    | ActionKind::TypeText { .. }
                    | ActionKind::EditText { .. }
                    | ActionKind::AppCommand { .. }
                    | ActionKind::MenuSelect { .. }
                    | ActionKind::Toggle { .. }
                    | ActionKind::Select { .. }
                    | ActionKind::Expand { .. }
                    | ActionKind::SetValue { .. }
                    | ActionKind::ReadValue { .. }
                    | ActionKind::Scroll { .. }
                    | ActionKind::Drag { .. }
                    | ActionKind::Mouse { .. }
                    | ActionKind::Key { .. }
                    | ActionKind::SetSetting(_)
                    // Окно впереди к моменту сверки другое: что осталось, неизвестно.
                    | ActionKind::FrontWindow { .. }
                    | ActionKind::UndoLast
                    // Сайты, файлы, память и дела повторять вслепую нельзя: Unknown, хозяин решит.
                    | ActionKind::OpenSite { .. }
                    | ActionKind::WebSearch { .. }
                    | ActionKind::OpenResult { .. }
                    | ActionKind::ReadPage
                    | ActionKind::WebBack
                    | ActionKind::WebScroll { .. }
                    | ActionKind::ClickText { .. }
                    | ActionKind::UseBrowser { .. }
                    | ActionKind::WebTab { .. }
                    | ActionKind::FindOnPage { .. }
                    | ActionKind::WebApp { .. }
                    | ActionKind::FindFile { .. }
                    | ActionKind::OpenFile { .. }
                    | ActionKind::CopyFile { .. }
                    | ActionKind::MoveFile { .. }
                    | ActionKind::RenameFile { .. }
                    | ActionKind::DeleteFile { .. }
                    | ActionKind::RunFile { .. }
                    | ActionKind::FindPackage { .. }
                    | ActionKind::InstallPackage { .. }
                    | ActionKind::FindInstalled { .. }
                    | ActionKind::RemovePackage { .. }
                    | ActionKind::RestoreFile { .. }
                    | ActionKind::CreateFolder { .. }
                    | ActionKind::SortFiles { .. }
                    | ActionKind::EachFile { .. }
                    | ActionKind::AskFolder { .. }
                    | ActionKind::WriteFile { .. }
                    | ActionKind::Pdf { .. }
                    | ActionKind::Remember { .. }
                    | ActionKind::Recall { .. }
                    | ActionKind::Forget { .. }
                    | ActionKind::Remind { .. }
                    | ActionKind::RemindAt { .. }
                    | ActionKind::Draw { .. }
                    | ActionKind::Timers { .. }
                    | ActionKind::Wait { .. }
                    | ActionKind::System { .. }
                    | ActionKind::OwnPlayer { .. }
                    | ActionKind::OwnWindow { .. }
                    | ActionKind::Timer { .. } => ActionOutcome::Unknown,
                };
                self.log.finish(req.id, &outcome);
                (req, outcome)
            })
            .collect()
    }

    /// Рабочий стол (для проверок в тестах).
    pub const fn desktop(&self) -> &D {
        &self.desktop
    }

    /// Журнал намерений.
    pub const fn log(&self) -> &L {
        &self.log
    }

    /// Часы исполнителя.
    pub const fn clock(&self) -> &C {
        &self.clock
    }

    /// Окно свежего успеха для этого отпечатка, если он ещё в пределах окна дедупликации.
    pub(crate) fn fresh_window(&self, fp: &Fingerprint) -> Option<alfred_domain::WindowRef> {
        self.fresh_evidence(fp).map(|ev| ev.window)
    }

    /// Доказательство свежего успеха для этого отпечатка (в пределах окна дедупликации).
    pub(crate) fn fresh_evidence(&self, fp: &Fingerprint) -> Option<Evidence> {
        let now = self.clock.now();
        self.lock_recent()
            .get(fp)
            .filter(|(at, _)| now.saturating_sub(*at) < self.cfg.dedupe_window)
            .map(|(_, ev)| ev.clone())
    }

    /// Запомнить успех; заодно выбросить протухшие записи, чтобы карта не росла.
    pub(crate) fn remember(&self, fp: Fingerprint, evidence: Evidence) {
        let now = self.clock.now();
        let ttl = self.cfg.dedupe_window;
        let mut map = self.lock_recent();
        map.retain(|_, (at, _)| now.saturating_sub(*at) < ttl);
        map.insert(fp, (now, evidence));
    }

    fn lock_recent(&self) -> MutexGuard<'_, HashMap<Fingerprint, (Duration, Evidence)>> {
        self.recent.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
