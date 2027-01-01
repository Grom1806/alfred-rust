//! Тесты рук в браузеры.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use alfred_domain::Target;
use alfred_web::{ScrollDir, SearchEngine};

use super::*;

/// Подделка браузера: журнал вызовов и заготовленный сбой.
struct Fake {
    kind: BrowserKind,
    room: Room,
    log: Arc<Mutex<Vec<String>>>,
    fail_io_times: Arc<AtomicUsize>,
    page: &'static str,
}

impl Fake {
    fn note(&self, s: &str) -> Result<(), WebError> {
        self.log
            .lock()
            .unwrap()
            .push(format!("{:?} {:?}: {s}", self.kind, self.room));
        if self
            .fail_io_times
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
            .is_ok()
        {
            return Err(WebError::Io("сокет"));
        }
        Ok(())
    }
}

impl Browser for Fake {
    fn open(&mut self, url: &str) -> Result<Opened, WebError> {
        self.note(&format!("open {url}"))?;
        if url.ends_with("/slow") {
            return Err(WebError::Timeout("страница"));
        }
        Ok(Opened {
            already: url.ends_with("/same"),
            loaded: true,
        })
    }
    fn read_page(&mut self, max: usize) -> Result<ForeignText, WebError> {
        self.note(&format!("read {max}"))?;
        Ok(ForeignText::new(self.page))
    }
    fn back(&mut self) -> Result<(), WebError> {
        self.note("back")
    }
    fn scroll(&mut self, d: ScrollDir) -> Result<bool, WebError> {
        self.note(&format!("scroll {d:?}")).map(|()| true)
    }
    fn click_text(&mut self, t: &str, _limit: Reversibility) -> Result<(), WebError> {
        if t == "двое" {
            return Err(WebError::Ambiguous(2));
        }
        self.note(&format!("click {t}"))
    }
    fn pressable(&mut self, t: &str) -> Result<alfred_web::Pressable, WebError> {
        self.note(&format!("pressable {t}"))
            .map(|()| alfred_web::Pressable::default())
    }
    fn tab(&mut self, op: &WebTabOp) -> Result<(), WebError> {
        match op {
            WebTabOp::Close
            | WebTabOp::CloseSite(_)
            | WebTabOp::CloseAll(_)
            | WebTabOp::CloseMany(_)
            | WebTabOp::Reopen
            | WebTabOp::Swap
            | WebTabOp::List
            | WebTabOp::OpenIn { .. } => Err(WebError::LastTab),
            WebTabOp::Switch(q) => self.note(&format!("tab switch {}", q.as_str())),
            WebTabOp::New => self.note("tab new"),
        }
    }
    fn find_on_page(&mut self, text: &str) -> Result<usize, WebError> {
        self.note(&format!("find {text}"))?;
        Ok(3)
    }
    fn fill_field(&mut self, label: &str, value: &str) -> Result<(), WebError> {
        self.note(&format!("fill {label}={value}"))
    }
    fn download_link(&mut self, text: &str) -> Result<(), WebError> {
        self.note(&format!("download {text}"))
    }
    fn screenshot(&mut self) -> Result<ForeignText, WebError> {
        self.note("shot")?;
        Ok(ForeignText::new("UE5H"))
    }
    fn quit(&mut self) {
        let _ = self.note("quit");
    }
    fn active_tab(&mut self) -> Option<(String, String, String)> {
        Some((
            "Заголовок".into(),
            "https://a.com/".into(),
            "Войти | Поиск".into(),
        ))
    }
}

struct Rig {
    hands: ChromeHands<Fake>,
    log: Arc<Mutex<Vec<String>>>,
    connects: Arc<AtomicUsize>,
    fail: Arc<AtomicUsize>,
    /// Окно Альфреда уже открыто: к нему можно подключиться один раз.
    open: Arc<AtomicBool>,
    /// Что показано хозяину: в каком браузере и какой адрес.
    shown: Arc<Mutex<Vec<String>>>,
}

fn rig() -> Rig {
    let log = Arc::new(Mutex::new(Vec::new()));
    let connects = Arc::new(AtomicUsize::new(0));
    let fail = Arc::new(AtomicUsize::new(0));
    let open = Arc::new(AtomicBool::new(false));
    let shown = Arc::new(Mutex::new(Vec::new()));
    let (o, by_default, named) = (Arc::clone(&open), Arc::clone(&shown), Arc::clone(&shown));
    let (l, c, f) = (Arc::clone(&log), Arc::clone(&connects), Arc::clone(&fail));
    let hands = ChromeHands::with_connector(
        Box::new(move |kind, room, start| {
            // Закрытый браузер открывают только те руки, которым он нужен.
            if !start && !o.swap(false, Ordering::SeqCst) {
                return Err(WebError::NoTab);
            }
            c.fetch_add(1, Ordering::SeqCst);
            Ok(Fake {
                room,
                kind,
                log: Arc::clone(&l),
                fail_io_times: Arc::clone(&f),
                page: "Текст страницы.",
            })
        }),
        Box::new(|| BrowserKind::Chrome),
    )
    .with_owner(Owner {
        show: Box::new(move |u| {
            by_default.lock().unwrap().push(u.to_owned());
            true
        }),
        window: Box::new(|_, private| !private),
        show_in: Box::new(move |kind, u| {
            let at = u.unwrap_or("пустая");
            named.lock().unwrap().push(format!("{kind:?}: {at}"));
            true
        }),
        has: Box::new(|kind| kind != BrowserKind::Opera),
    });
    Rig {
        hands,
        log,
        connects,
        fail,
        open,
        shown,
    }
}

fn browse(r: &Rig, url: &str) -> Result<(), HandsError> {
    r.hands.walk(&alfred_domain::WalkOp::Open(Target::new(url)))
}

/// Всё, что хозяин хочет видеть, открывается у него, и браузер Альфреда ради этого не поднимается.
#[test]
fn what_the_owner_wants_to_see_opens_in_his_browser() {
    let r = rig();
    let o = r.hands.show("https://youtube.com/").unwrap();
    assert!(!o.loaded && !o.already);
    r.hands.search(WebEngine::Google, "погода").unwrap();
    r.hands.show_blank().unwrap();
    // Браузер, названный хозяином, тоже его собственный.
    r.hands.use_browser(WebBrowser::Edge).unwrap();
    r.hands.search(WebEngine::YouTube, "кот").unwrap();
    {
        let shown = r.shown.lock().unwrap();
        assert_eq!(shown[0], "https://youtube.com/");
        assert!(shown[1].starts_with("https://www.google."), "{shown:?}");
        assert_eq!(shown[2], "Chrome: пустая");
        assert!(
            shown[3].starts_with("Edge: https://www.youtube."),
            "{shown:?}"
        );
    }
    // Не вышло частное окно: обычной вкладкой сайт не открывается.
    assert!(r.hands.show_window("https://a.com/", false).is_ok());
    assert!(r.hands.show_window("https://a.com/", true).is_err());
    // Небезопасный адрес не уходит ни в какой браузер.
    assert!(r.hands.show("javascript:alert(1)").is_err());
    assert!(r.hands.show_window("javascript:alert(1)", false).is_err());
    assert_eq!(r.shown.lock().unwrap().len(), 4);
    // Нет такого браузера: узнаём сразу, выбор прежний.
    assert_eq!(
        r.hands.use_browser(WebBrowser::Opera).unwrap_err(),
        HandsError::Unavailable
    );
    assert_eq!(r.connects.load(Ordering::SeqCst), 0);
    // Браузер хозяина не принял адрес: своё окно вместо него не открывается.
    let r = rig();
    let hands = r.hands.with_owner(Owner {
        show: Box::new(|_| false),
        window: Box::new(|_, _| false),
        show_in: Box::new(|_, _| false),
        has: Box::new(|_| true),
    });
    assert!(hands.show("https://a.com/").is_err());
    assert_eq!(r.connects.load(Ordering::SeqCst), 0);
}

/// Читать, листать и нажимать можно там, где страница уже есть. Закрытый браузер ради этого не
/// поднимается: раньше так и появлялись лишние окна.
#[test]
fn only_reading_and_admin_sites_start_a_browser() {
    let r = rig();
    assert_eq!(r.hands.active_tab(), None);
    assert_eq!(r.hands.back(), Err(HandsError::NotFound));
    assert_eq!(r.hands.read_page(9).unwrap_err(), HandsError::NotFound);
    assert_eq!(
        r.hands.click_text("Войти", Reversibility::Reversible),
        Err(HandsError::NotFound)
    );
    assert_eq!(r.hands.tab(&WebTabOp::New), Err(HandsError::NotFound));
    assert_eq!(r.connects.load(Ordering::SeqCst), 0);
    browse(&r, "https://a.com/").unwrap();
    r.hands.scroll(WebScroll::Down).unwrap();
    // Новая просьба о невидимой странице не говорит.
    r.hands.new_deed();
    assert_eq!(r.hands.active_tab(), None);
    r.hands.work_on("https://shop.example/admin", true).unwrap();
    assert_eq!(
        *r.log.lock().unwrap(),
        [
            "Chrome Silent: open https://a.com/",
            "Chrome Silent: scroll Down",
            "Chrome Window: open https://shop.example/admin",
        ]
    );
    // Долго не нужен: закрывается только невидимый.
    assert!(!r.hands.inner.close_silent(IDLE));
    assert!(r.hands.inner.close_silent(Duration::ZERO));
    assert_eq!(r.log.lock().unwrap().last().unwrap(), "Chrome Silent: quit");
    r.hands.back().unwrap();
    assert_eq!(r.connects.load(Ordering::SeqCst), 2);
}

/// Не прочиталось без окна: хозяин видит сайт у себя и слышит почему.
#[test]
fn a_site_that_cannot_be_read_silently_is_shown_to_the_owner() {
    let r = rig();
    let slow = "https://a.com/slow";
    let Err(HandsError::Failed(why)) = browse(&r, slow) else {
        panic!("страница не прочитана");
    };
    assert!(why.contains("в вашем браузере"), "{why}");
    assert_eq!(*r.shown.lock().unwrap(), [slow]);
}

#[test]
fn dropped_connection_is_rebuilt_and_retried_once() {
    let r = rig();
    r.open.store(true, Ordering::SeqCst);
    r.hands.back().unwrap();
    // Chrome закрыли: следующая просьба рвётся, связь пересоздаётся, просьба повторяется.
    r.fail.store(1, Ordering::SeqCst);
    r.open.store(true, Ordering::SeqCst);
    r.hands.scroll(WebScroll::Down).unwrap();
    assert_eq!(r.connects.load(Ordering::SeqCst), 2);
    // Свежая связь тоже рвётся: сдаёмся, не крутимся.
    r.fail.store(5, Ordering::SeqCst);
    r.open.store(true, Ordering::SeqCst);
    assert!(r.hands.back().is_err());
    assert_eq!(r.connects.load(Ordering::SeqCst), 3);
}

#[test]
fn errors_are_short_and_typed() {
    let r = rig();
    r.open.store(true, Ordering::SeqCst);
    assert_eq!(
        r.hands
            .click_text("двое", Reversibility::Reversible)
            .unwrap_err(),
        HandsError::Ambiguous(2)
    );
    assert_eq!(
        map_err(&WebError::UnsafeUrl("x")),
        HandsError::Refused("адрес отклонён защитой")
    );
    assert_eq!(map_err(&WebError::NoTab), HandsError::NotFound);
    assert_eq!(map_err(&WebError::ElementNotFound), HandsError::NotFound);
    assert_eq!(
        map_err(&WebError::Unavailable("нет")),
        HandsError::Unavailable
    );
    assert_eq!(
        map_err(&WebError::Refused("скачивание")),
        HandsError::Refused("скачивание")
    );
    // Ошибка подключения не оставляет соединения и не прячется.
    let dead: ChromeHands<Fake> = ChromeHands::with_connector(
        Box::new(|_, _, _| Err(WebError::Unavailable("браузер не установлен"))),
        Box::new(|| BrowserKind::Chrome),
    );
    assert_eq!(dead.back().unwrap_err(), HandsError::Unavailable);
}

#[test]
fn tabs_find_fill_download_and_screenshot_pass_through() {
    let r = rig();
    r.open.store(true, Ordering::SeqCst);
    r.hands
        .tab(&WebTabOp::Switch(Target::new("почта")))
        .unwrap();
    r.hands.tab(&WebTabOp::New).unwrap();
    assert_eq!(
        r.hands.tab(&WebTabOp::Close).unwrap_err(),
        HandsError::Failed("последнюю вкладку не закрываю")
    );
    assert_eq!(r.hands.find_on_page("цена").unwrap(), 3);
    r.hands.fill_field("Имя", "Аня").unwrap();
    r.hands.download_link("Скачать").unwrap();
    assert_eq!(r.hands.screenshot().unwrap().expose(), "UE5H");
    assert_eq!(
        *r.log.lock().unwrap(),
        [
            "Chrome Window: tab switch почта",
            "Chrome Window: tab new",
            "Chrome Window: find цена",
            "Chrome Window: fill Имя=Аня",
            "Chrome Window: download Скачать",
            "Chrome Window: shot"
        ]
    );
}

#[test]
fn engines_and_directions_map_one_to_one() {
    assert_eq!(engine(WebEngine::Yandex), SearchEngine::Yandex);
    assert_eq!(scroll_dir(WebScroll::Top), ScrollDir::Top);
    assert_eq!(kind(WebBrowser::Yandex), BrowserKind::Yandex);
    assert_eq!(kind(WebBrowser::Firefox), BrowserKind::Firefox);
}

/// Связь оборвалась посреди нажатия: кнопка «Отправить» второй раз не нажимается, а чтение
/// повторяется, как и раньше.
#[test]
fn a_press_is_not_repeated_after_a_broken_connection() {
    let r = rig();
    r.hands.work_on("https://a.com/", true).unwrap();
    let presses = || {
        let log = r.log.lock().unwrap();
        log.iter().filter(|l| l.contains("click")).count()
    };
    r.fail.store(1, Ordering::SeqCst);
    let out = r.hands.click_text("Отправить", Reversibility::Reversible);
    assert_eq!((out, presses()), (Err(HandsError::Unclear), 1));
    r.open.store(true, Ordering::SeqCst);
    // Связь поднялась заново. Чтение при новом обрыве повторяется само.
    assert!(r.hands.read_page(100).is_ok());
    r.fail.store(1, Ordering::SeqCst);
    r.open.store(true, Ordering::SeqCst);
    assert!(r.hands.read_page(100).is_ok());
}
