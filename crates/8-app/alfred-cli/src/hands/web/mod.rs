//! Руки в браузеры Альфреда: `WebHands` поверх `alfred_web::Browser`.
//!
//! Правило одно, для всех рук сайтов:
//! - что хозяин хочет видеть (сайт, поиск, выбранный результат), открывается вкладкой в его
//!   собственном браузере: по умолчанию или в том, который он назвал («в эдже» → `use_browser`);
//! - что Альфред читает сам (`walk`), открывается без окна ([`Room::Silent`]). Не открылось так или
//!   сайт просит подтвердить, что пришёл человек: проверку не обходим, показываем сайт хозяину;
//! - видимое окно Альфреда ([`Room::Window`]) поднимает только [`WebHands::work_on`]: сайт
//!   управления, который Альфред изучает, ищет в его таблицах и заполняет формы, а входит в него
//!   хозяин сам. Остальные руки берут открытое окно, но ради них оно не поднимается.
//!
//! Браузеров несколько (Chrome, Edge, Brave, Opera, Vivaldi, Яндекс, Firefox), у каждого свой профиль
//! Альфреда и одно постоянное соединение. Оборванную связь пересоздаём и повторяем просьбу один
//! раз. Браузер без окна закрывается, когда долго не нужен, и вместе с Альфредом.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};

use alfred_domain::{Reversibility, WebBrowser, WebEngine, WebScroll, WebTabOp};
#[cfg(feature = "brain")]
use alfred_exec::Fact;
use alfred_exec::{HandsError, Opened, WebHands};
use alfred_web::{BrowserKind, ForeignText, LiveBrowser, Room, WebError};

/// Сколько символов подписей страницы из карты сайта кладём в контекст мозга.
const LABELS_BUDGET: usize = 360;
/// Сколько символов справки об изученном сайте кладём в контекст мозга.
const SITE_BUDGET: usize = 500;
/// Ответа нет: хозяин видит выдачу сам.
const OPENED_INSTEAD: &str = "Сам ответа не нашёл, открыл поиск.";
/// Столько браузер без окна ждёт следующей страницы, потом закрывается: память нужнее хозяину.
const IDLE: Duration = Duration::from_mins(3);
const IDLE_STEP: Duration = Duration::from_secs(30);

/// Подключиться к браузеру; `true`: если он не открыт, запустить.
type Connect<B> = Box<dyn Fn(BrowserKind, Room, bool) -> Result<B, WebError> + Send + Sync>;
type Resolve = Box<dyn Fn() -> BrowserKind + Send + Sync>;

/// Выбранный браузер и открытые соединения: по одному на браузер.
struct State<B> {
    active: Option<BrowserKind>,
    /// Где идёт работа этой просьбы: новая начинается с окна.
    room: Room,
    conns: HashMap<(BrowserKind, Room), B>,
    /// Когда последний раз читали без окна. `None`: такой браузер не открыт.
    silent: Option<Instant>,
    /// Хозяин назвал браузер («в эдже»): сайты открываются в нём, а не в браузере по умолчанию.
    named: bool,
}

type ShowWindow = Box<dyn Fn(&str, bool) -> bool + Send + Sync>;
type ShowIn = Box<dyn Fn(BrowserKind, Option<&str>) -> bool + Send + Sync>;

/// Браузеры самого хозяина, с его профилем. Каждое открытие отвечает, принят ли адрес.
pub(crate) struct Owner {
    /// Вкладка в браузере по умолчанию.
    pub(crate) show: Box<dyn Fn(&str) -> bool + Send + Sync>,
    /// Новое окно; второе: частным ли.
    pub(crate) window: ShowWindow,
    /// Вкладка в названном браузере; без адреса пустая.
    pub(crate) show_in: ShowIn,
    /// Стоит ли такой браузер.
    pub(crate) has: Box<dyn Fn(BrowserKind) -> bool + Send + Sync>,
}

/// Чем кончилось чтение без окна.
enum Silent {
    Read,
    /// Сайт просит подтвердить, что его открыл человек. Адрес, если он известен.
    AsksHuman(Option<String>),
    /// Страница не ответила вовремя.
    Stuck,
}

struct Inner<B: Browser> {
    state: Mutex<State<B>>,
    connect: Connect<B>,
    default_kind: Resolve,
    /// Браузеры хозяина; нет (не Windows): так и говорим.
    owner: Option<Owner>,
    /// Карты сайтов-админок и книга способов (читаются с диска при первой нужде).
    app: Mutex<app::AppKit>,
    /// Адрес, который проверили перед шагом по сайту; годится на один шаг.
    page: Mutex<Option<String>>,
    /// Началась новая просьба, а браузер об этом ещё не знает.
    fresh: AtomicBool,
    /// Ответ из интернета, который ищется, пока мозг думает.
    #[cfg(feature = "brain")]
    ahead: crate::mind::web_ahead::WebAhead,
}

/// Руки в браузеры: соединение берётся при первой просьбе и живёт, пока браузер открыт.
pub(crate) struct ChromeHands<B: Browser> {
    inner: Arc<Inner<B>>,
}

impl ChromeHands<LiveBrowser> {
    /// Настоящие браузеры Альфреда: запускаются или подхватываются при первой просьбе.
    /// Не на Windows `launch_or_attach` честно отвечает «недоступно».
    pub(crate) fn live() -> Self {
        let hands = Self::with_connector(
            Box::new(|kind, room, start| {
                alfred_web::launch_or_attach(kind, room, start, &|pid| {
                    // Окно хозяин закроет сам, а невидимый браузер без Альфреда остался бы навсегда.
                    #[cfg(windows)]
                    if room == Room::Silent {
                        // Не привязался: его всё равно закроет сторож.
                        let _ = alfred_windows::die_with_me(pid);
                    }
                    let _ = pid;
                })
            }),
            Box::new(|| alfred_web::launch::resolve(None)),
        );
        #[cfg(windows)]
        let hands = hands.with_owner(Owner {
            show: Box::new(alfred_windows::open_in_owner_browser),
            window: Box::new(alfred_windows::open_in_new_window),
            show_in: Box::new(|kind, url| {
                alfred_web::launch::installed(kind)
                    .is_some_and(|exe| alfred_windows::open_in_browser(&exe, url))
            }),
            has: Box::new(|kind| alfred_web::launch::installed(kind).is_some()),
        });
        hands
    }
}

impl<B: Browser + 'static> ChromeHands<B> {
    /// Руки с заданным способом подключения и выбором браузера по умолчанию.
    pub(crate) fn with_connector(connect: Connect<B>, default_kind: Resolve) -> Self {
        Self {
            inner: Arc::new(Inner {
                state: Mutex::new(State {
                    active: None,
                    room: Room::Window,
                    conns: HashMap::new(),
                    silent: None,
                    named: false,
                }),
                connect,
                default_kind,
                owner: None,
                app: Mutex::new(app::AppKit::new(None)),
                page: Mutex::new(None),
                fresh: AtomicBool::new(false),
                #[cfg(feature = "brain")]
                ahead: crate::mind::web_ahead::WebAhead::default(),
            }),
        }
    }

    /// Папка карт сайтов-админок и книги способов; без неё умения на сайтах отвечают отказом.
    pub(crate) fn with_app_dir(mut self, dir: std::path::PathBuf) -> Self {
        if let Some(inner) = Arc::get_mut(&mut self.inner) {
            inner.app = Mutex::new(app::AppKit::new(Some(dir)));
        }
        self
    }

    /// Показывать хозяину сайты этим способом.
    #[cfg(any(windows, test))]
    pub(crate) fn with_owner(mut self, owner: Owner) -> Self {
        if let Some(inner) = Arc::get_mut(&mut self.inner) {
            inner.owner = Some(owner);
        }
        self
    }

    /// Выполнить просьбу там, где дело уже идёт. Закрытый браузер ради неё не поднимается.
    fn with<T>(&self, f: impl FnMut(&mut B) -> Result<T, WebError>) -> Result<T, HandsError> {
        self.inner.run(None, f)
    }

    /// Браузер, который хозяин назвал.
    fn named(&self) -> Option<BrowserKind> {
        let st = self.inner.lock();
        st.active.filter(|_| st.named)
    }
}

impl<B: Browser> Inner<B> {
    fn lock(&self) -> MutexGuard<'_, State<B>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Сказать о новой просьбе всем браузерам: дело может перейти из одного в другой.
    fn tell_new_deed(&self, st: &mut State<B>) {
        if self.fresh.swap(false, Ordering::AcqRel) {
            st.room = Room::Window;
            st.conns.values_mut().for_each(Browser::new_deed);
        }
    }

    /// `to`: перейти туда и, если надо, запустить браузер. Без него работа идёт там, где шла, и
    /// закрытый браузер не поднимается. Оборванная связь пересоздаётся, просьба повторяется раз.
    fn run<T>(
        &self,
        to: Option<Room>,
        mut f: impl FnMut(&mut B) -> Result<T, WebError>,
    ) -> Result<T, HandsError> {
        let mut st = self.lock();
        self.tell_new_deed(&mut st);
        if let Some(room) = to {
            st.room = room;
        }
        let kind = *st.active.get_or_insert_with(|| (self.default_kind)());
        let which = (kind, st.room);
        for attempt in 0..2 {
            let reused = st.conns.contains_key(&which);
            if !reused {
                let b = (self.connect)(kind, st.room, to.is_some()).map_err(|e| map_err(&e))?;
                st.conns.insert(which, b);
            }
            if st.room == Room::Silent {
                st.silent = Some(Instant::now());
            }
            let Some(browser) = st.conns.get_mut(&which) else {
                return Err(HandsError::Unavailable);
            };
            match f(browser) {
                Ok(v) => return Ok(v),
                Err(WebError::Io(_)) => {
                    st.conns.remove(&which);
                    // Свежее соединение тоже оборвалось или это уже повтор: сдаёмся.
                    if !reused || attempt == 1 {
                        return Err(map_err(&WebError::Io("связь")));
                    }
                }
                Err(e) => return Err(map_err(&e)),
            }
        }
        Err(HandsError::Failed("сбой связи с браузером"))
    }

    /// Дело, которое второй раз делать нельзя: нажать, отправить, закрыть. Связь проверяется до него,
    /// а оборвалась посреди, повтора нет и исход неясен.
    fn once<T>(&self, mut f: impl FnMut(&mut B) -> Result<T, WebError>) -> Result<T, HandsError> {
        self.run(None, Browser::alive)?;
        let mut st = self.lock();
        let which = (st.active.ok_or(HandsError::Unavailable)?, st.room);
        let browser = st.conns.get_mut(&which).ok_or(HandsError::Unavailable)?;
        f(browser).map_err(|e| {
            if matches!(e, WebError::Io(_)) {
                st.conns.remove(&which);
            }
            match e {
                WebError::Io(_)
                | WebError::Timeout(_)
                | WebError::Cdp(_)
                | WebError::Protocol(_) => HandsError::Unclear,
                e => map_err(&e),
            }
        })
    }

    /// Закрыть браузеры без окна, если `idle` их никто не просил. `true`: сторож больше не нужен.
    fn close_silent(&self, idle: Duration) -> bool {
        let mut st = self.lock();
        if st.silent.is_some_and(|at| at.elapsed() < idle) {
            return false;
        }
        st.silent = None;
        st.conns.retain(|(_, room), browser| {
            if *room == Room::Silent {
                browser.quit();
            }
            *room == Room::Window
        });
        true
    }
}

impl<B: Browser + 'static> ChromeHands<B> {
    /// Работа без окна. Первая за простой заводит сторожа, который потом закроет браузер.
    fn silently<T>(&self, f: impl FnMut(&mut B) -> Result<T, WebError>) -> Result<T, HandsError> {
        let idle = self.inner.lock().silent.is_none();
        let done = self.inner.run(Some(Room::Silent), f);
        if idle && self.inner.lock().silent.is_some() {
            let inner = Arc::downgrade(&self.inner);
            std::thread::spawn(move || watch_silent(&inner));
        }
        done
    }
}

fn watch_silent<B: Browser>(inner: &Weak<Inner<B>>) {
    loop {
        std::thread::sleep(IDLE_STEP);
        if inner.upgrade().is_none_or(|i| i.close_silent(IDLE)) {
            return;
        }
    }
}

/// Не просит ли страница, открытая без окна, подтвердить, что пришёл человек.
fn silent_end<B: Browser>(b: &mut B) -> Silent {
    let here = b
        .webapp()
        .and_then(|v| alfred_webapp::walk::here(v.browser, &v.tab).ok());
    match here {
        Some(h) if alfred_web::asks_human(&h.url, &h.title) => Silent::AsksHuman(Some(h.url)),
        _ => Silent::Read,
    }
}

/// Оболочка приняла адрес, но дождаться страницы мы не можем: честно «ещё грузится».
const SHOWN: Opened = Opened {
    already: false,
    loaded: false,
};

impl<B: Browser + 'static> WebHands for ChromeHands<B> {
    fn show(&self, url: &str) -> Result<Opened, HandsError> {
        // Адрес проверяется так же, как перед открытием в браузере Альфреда.
        alfred_web::parse_http(url).map_err(|e| map_err(&e))?;
        let url = url.trim();
        let owner = self.inner.owner.as_ref().ok_or(HandsError::Unavailable)?;
        let shown = match self.named() {
            Some(kind) => (owner.show_in)(kind, Some(url)),
            None => (owner.show)(url),
        };
        // Своё окно вместо браузера хозяина не открываем: в нём нет его входов.
        shown.then_some(SHOWN).ok_or(HandsError::Unavailable)
    }
    fn show_owner(&self, url: &str) -> Result<(), HandsError> {
        alfred_web::parse_http(url).map_err(|e| map_err(&e))?;
        match &self.inner.owner {
            Some(owner) if (owner.show)(url) => Ok(()),
            _ => Err(HandsError::Unavailable),
        }
    }
    fn show_window(&self, url: &str, private: bool) -> Result<(), HandsError> {
        alfred_web::parse_http(url).map_err(|e| map_err(&e))?;
        match &self.inner.owner {
            Some(owner) if (owner.window)(url.trim(), private) => Ok(()),
            Some(_) => Err(HandsError::Failed("новое окно не открылось")),
            None => Err(HandsError::Unavailable),
        }
    }
    fn show_blank(&self) -> Result<(), HandsError> {
        let owner = self.inner.owner.as_ref().ok_or(HandsError::Unavailable)?;
        let kind = self.named().unwrap_or_else(|| (self.inner.default_kind)());
        (owner.show_in)(kind, None)
            .then_some(())
            .ok_or(HandsError::Unavailable)
    }
    fn search(&self, e: WebEngine, query: &str) -> Result<Opened, HandsError> {
        let url = alfred_web::search_url(engine(e), query).map_err(|e| map_err(&e))?;
        self.show(&url)
    }
    fn visited(&self, words: &str) -> Option<String> {
        let kind = self.inner.lock().active;
        alfred_web::launch::visited(kind.unwrap_or_else(|| (self.inner.default_kind)()), words)
    }
    fn work_on(&self, url: &str, here: bool) -> Result<(), HandsError> {
        // Замки в том же порядке, что у формы и изучения: сперва этот, потом браузер.
        let kit = self.inner.app.lock();
        let mut kit = kit.unwrap_or_else(PoisonError::into_inner);
        self.inner.run(Some(Room::Window), |b| {
            let mut stays = |now: &str| now == url || !here && kit.knows(now) && !kit.knows(url);
            if b.webapp().is_some_and(|v| stays(&v.url)) {
                return Ok(());
            }
            b.open(url).map(drop)
        })
    }
    fn read_page(&self, max_chars: usize) -> Result<ForeignText, HandsError> {
        self.with(|b| b.read_page(max_chars))
    }
    fn back(&self) -> Result<(), HandsError> {
        self.with(Browser::back)
    }
    fn scroll(&self, dir: WebScroll) -> Result<bool, HandsError> {
        self.with(|b| b.scroll(scroll_dir(dir)))
    }
    fn click_text(&self, text: &str, limit: Reversibility) -> Result<(), HandsError> {
        self.inner.once(|b| b.click_text(text, limit))
    }
    fn pressable(&self, text: &str) -> Result<alfred_web::Pressable, HandsError> {
        self.with(|b| b.pressable(text))
    }
    fn use_browser(&self, browser: WebBrowser) -> Result<(), HandsError> {
        let which = kind(browser);
        // Браузера нет: хозяин узнает об этом сейчас, а не на сайте.
        let has = self.inner.owner.as_ref().is_some_and(|o| (o.has)(which));
        if !has {
            return Err(HandsError::Unavailable);
        }
        let mut st = self.inner.lock();
        st.active = Some(which);
        st.named = true;
        Ok(())
    }
    fn tab(&self, op: &WebTabOp) -> Result<(), HandsError> {
        self.inner.once(|b| b.tab(op))
    }
    fn find_on_page(&self, text: &str) -> Result<usize, HandsError> {
        self.with(|b| b.find_on_page(text))
    }
    fn fill_field(&self, label: &str, value: &str) -> Result<(), HandsError> {
        self.with(|b| b.fill_field(label, value))
    }
    fn app_learn(
        &self,
        practice: bool,
        stop: &dyn Fn() -> bool,
    ) -> Result<ForeignText, HandsError> {
        let mut kit = self
            .inner
            .app
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let said = self.with(|b| {
            let v = b.webapp().ok_or(WebError::NoTab)?;
            kit.learn(v.browser, &v.url, practice, stop)
        })?;
        Ok(ForeignText::new(said))
    }
    fn walk(&self, op: &alfred_domain::WalkOp) -> Result<(), HandsError> {
        use alfred_domain::WalkOp;
        use alfred_webapp::walk;
        let checked = self
            .inner
            .page
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        let from = checked.as_deref().unwrap_or("");
        let (end, asked) = match op {
            // Не в браузере хозяина: дальше Альфред сам читает эту вкладку.
            WalkOp::Open(url) => {
                let end = self.silently(|b| match b.open(url.as_str()) {
                    Ok(_) => Ok(silent_end(b)),
                    Err(WebError::Timeout(_)) => Ok(Silent::Stuck),
                    Err(e) => Err(e),
                });
                (end, Some(url.as_str()))
            }
            WalkOp::Follow(label) => {
                let end = self.with(|b| {
                    let v = b.webapp().ok_or(WebError::NoTab)?;
                    walk::follow(v.browser, &v.tab, from, label.as_str())?;
                    Ok(silent_end(b))
                });
                (end, None)
            }
            WalkOp::Search(words) => {
                let end = self.with(|b| {
                    let v = b.webapp().ok_or(WebError::NoTab)?;
                    walk::search(v.browser, &v.tab, from, words.as_str())?;
                    Ok(silent_end(b))
                });
                (end, None)
            }
        };
        let (at, shown, unseen) = match end {
            Ok(Silent::Read) => return Ok(()),
            Ok(Silent::AsksHuman(at)) => (
                asked.map(str::to_owned).or(at),
                "сайт просит проверку, открыл его в вашем браузере",
                "сайт просит проверку, а её проходите вы",
            ),
            Ok(Silent::Stuck) | Err(HandsError::Unavailable) if asked.is_some() => (
                asked.map(str::to_owned),
                "прочитать сайт сам не смог, открыл его в вашем браузере",
                "прочитать сайт не смог",
            ),
            Ok(Silent::Stuck) => return Err(HandsError::Failed("браузер не ответил вовремя")),
            Err(e) => return Err(e),
        };
        let seen = at.is_some_and(|url| self.show(&url).is_ok());
        Err(HandsError::Failed(if seen { shown } else { unseen }))
    }
    #[cfg(feature = "brain")]
    fn fact(&self, question: &str, cancelled: &dyn Fn() -> bool) -> Option<Fact> {
        if crate::mind::web_answer::is_off() {
            return None;
        }
        crate::mind::quick_facts::ask(question, cancelled)
    }
    fn answer(
        &self,
        question: &str,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<ForeignText, HandsError> {
        #[cfg(feature = "brain")]
        {
            let early = self.inner.ahead.take(question, cancelled);
            let ask = || crate::mind::web_answer::ask(question, cancelled);
            if let Some(said) = early.or_else(ask) {
                return Ok(ForeignText::new(said));
            }
        }
        if cancelled() {
            return Err(HandsError::Failed("остановлено"));
        }
        self.search(WebEngine::Google, question)
            .map(|_| ForeignText::new(OPENED_INSTEAD))
    }
    #[cfg(feature = "brain")]
    fn look_ahead(&self, phrase: &str) {
        self.inner.ahead.start(phrase);
    }
    #[cfg(feature = "brain")]
    fn answer_ready(&self, question: &str) -> bool {
        self.inner.ahead.ready(question)
    }
    #[cfg(feature = "brain")]
    fn forget_ahead(&self) {
        self.inner.ahead.forget();
    }
    fn page_view(&self, about: &str) -> Result<alfred_exec::PageView, HandsError> {
        let v = self.with(|b| {
            let v = b.webapp().ok_or(WebError::NoTab)?;
            alfred_webapp::walk::view(v.browser, &v.tab, about)
        })?;
        Ok(alfred_exec::PageView {
            url: v.url.into(),
            title: v.title.into(),
            text: ForeignText::new(v.text),
            cut: v.cut,
            links: v.links.into_iter().map(Into::into).collect(),
            search: v.search,
            login: v.login,
        })
    }
    fn page_at(&self) -> Result<alfred_exec::PageAt, HandsError> {
        let h = self.with(|b| {
            let v = b.webapp().ok_or(WebError::NoTab)?;
            alfred_webapp::walk::here(v.browser, &v.tab)
        })?;
        *self
            .inner
            .page
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(h.url.clone());
        Ok(alfred_exec::PageAt {
            url: h.url.into(),
            title: h.title.into(),
            login: h.login,
        })
    }
    fn app_table(&self, op: &alfred_domain::TableOp) -> Result<ForeignText, HandsError> {
        let said = self.with(|b| {
            let v = b.webapp().ok_or(WebError::NoTab)?;
            app::table(v.browser, &v.tab, op)
        })?;
        Ok(ForeignText::new(said))
    }
    fn form_fields(&self) -> Vec<ForeignText> {
        let names = self.with(|b| {
            let v = b.webapp().ok_or(WebError::NoTab)?;
            app::field_names(v.browser, &v.tab)
        });
        let names = names.unwrap_or_default();
        names.into_iter().map(ForeignText::new).collect()
    }
    fn app_form(
        &self,
        page: &str,
        fields: &[(&str, &str)],
        save: bool,
        stop: &dyn Fn() -> bool,
    ) -> Result<ForeignText, HandsError> {
        let mut kit = self
            .inner
            .app
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let said = self.inner.once(|b| {
            let v = b.webapp().ok_or(WebError::NoTab)?;
            kit.form(v.browser, (v.tab, &v.url), page, fields, save, stop)
        })?;
        Ok(ForeignText::new(said))
    }
    fn download_link(&self, text: &str) -> Result<(), HandsError> {
        self.inner.once(|b| b.download_link(text))
    }
    fn screenshot(&self) -> Result<ForeignText, HandsError> {
        self.with(Browser::screenshot)
    }
    fn active_tab(&self) -> Option<alfred_exec::ActiveTab> {
        // Браузер не поднимаем и не ждём: нет соединения или оно занято - вкладки в контексте нет.
        let mut st = self.inner.state.try_lock().ok()?;
        self.inner.tell_new_deed(&mut st);
        let which = (st.active?, st.room);
        let browser = st.conns.get_mut(&which)?;
        let (title, url, labels) = browser.active_tab()?;
        // Справка про изученный сайт: только если он уже в книге; занятая книга - без справки.
        let site = self
            .inner
            .app
            .try_lock()
            .map_or_else(|_| String::new(), |mut k| k.brief_for(&url, SITE_BUDGET));
        Some(alfred_exec::ActiveTab {
            title: title.into(),
            url: url.into(),
            labels: labels.into(),
            site: site.into(),
        })
    }
    fn new_deed(&self) {
        self.inner.fresh.store(true, Ordering::Release);
    }
    fn prelaunch(&self) {
        let hands = Self {
            inner: Arc::clone(&self.inner),
        };
        // Фоновый поток живёт, пока поднимается браузер; ошибка не нужна: первая просьба скажет сама.
        std::thread::spawn(move || {
            let _ = hands.silently(|_| Ok(()));
        });
    }
}

mod app;
mod browser;
pub(crate) use browser::{Browser, map_err};
use browser::{engine, kind, scroll_dir};

#[cfg(test)]
mod tests;
