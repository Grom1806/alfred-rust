//! Сайты-админки: изучить, заполнить форму, короткая справка для мозга.
//!
//! Связка рук Chrome с `alfred-webapp`. Состояние (карты сайтов, книга способов, признаки
//! платформ) читается с диска при первой нужде и только если есть папка данных; обычная просьба
//! про незнакомый сайт сюда не заходит и ничего не ждёт. Чужие подписи страниц в журнал и в
//! ответы хозяину не идут: ответ собирается из счётчиков и короткого сообщения самого сайта, а
//! сообщение сайта уходит дальше как чужой текст.

use std::path::PathBuf;

use alfred_lessons::Book;
use alfred_lessons::practice::Learned;
use alfred_web::{Browser, TabId, WebError};
use alfred_webapp::{
    Guard, Hands, Miss, Platforms, Refusal, SiteBook, Watch, Way, best_way, brief,
    guard::origin_of, host_of, learn_site, mastered,
};

/// Страницу учебной формы называют так: слова хозяина целиком в ответ не идут, только счётчики.
const NO_DIR: &str = "нет папки данных для карт сайтов";

/// Карты сайтов и книга способов: на диске, читаются лениво.
pub(crate) struct AppKit {
    dir: Option<PathBuf>,
    loaded: Option<Loaded>,
}

struct Loaded {
    plats: Platforms,
    sites: SiteBook,
    book: Book,
}

impl AppKit {
    pub(crate) const fn new(dir: Option<PathBuf>) -> Self {
        Self { dir, loaded: None }
    }

    fn load(&mut self) -> Result<&mut Loaded, WebError> {
        if self.loaded.is_none() {
            let dir = self.dir.clone().ok_or(WebError::Refused(NO_DIR))?;
            // Папка нужна до первой записи; нет прав - карты живут в памяти до конца работы.
            let _ = std::fs::create_dir_all(&dir);
            self.loaded = Some(Loaded {
                plats: Platforms::builtin(),
                sites: SiteBook::open(dir.join("sites.json")),
                // Банк знаний один на всё выученное: он лежит рядом с картами программ.
                book: Book::default(),
            });
        }
        let l = self.loaded.as_mut().ok_or(WebError::Refused(NO_DIR))?;
        // Банк мог быть занят другим Альфредом: без него работаем, но в следующий раз пробуем снова.
        if !l.book.kept()
            && let Some(dir) = &self.dir
            && let Ok(book) = Book::open_in(&dir.with_file_name("maps"), &dir.join("mastery.jsonl"))
        {
            l.book = book;
        }
        Ok(l)
    }

    /// Справка о сайте для мозга: только про уже изученный сайт. Нет папки, файла или сайта в
    /// книге - пусто и без обращения к странице.
    pub(crate) fn brief_for(&mut self, url: &str, budget: usize) -> String {
        if self.dir.is_none() {
            return String::new();
        }
        let Some(host) = host_of(url) else {
            return String::new();
        };
        let Ok(l) = self.load() else {
            return String::new();
        };
        l.sites
            .get(&host)
            .map_or_else(String::new, |s| brief(s, &l.book, budget))
    }

    /// Изучен ли этот сайт.
    pub(crate) fn knows(&mut self, url: &str) -> bool {
        self.dir.is_some()
            && host_of(url)
                .is_some_and(|host| self.load().is_ok_and(|l| l.sites.get(&host).is_some()))
    }

    /// Изучить сайт на открытой вкладке. Читать можно только то, что хозяин просил словом
    /// (просьба дошла сюда через проверку слов хозяина); учиться на формах - только на своей
    /// машине: для чужого адреса охрана `practice` не признаёт.
    pub(crate) fn learn(
        &mut self,
        b: &mut dyn Browser,
        url: &str,
        practice: bool,
        stop: &dyn Fn() -> bool,
    ) -> Result<String, WebError> {
        let host = host_of(url).ok_or(WebError::Refused("это не сайт"))?;
        let hostname = host.rsplit_once(':').map_or(host.as_str(), |h| {
            if h.1.bytes().all(|c| c.is_ascii_digit()) {
                h.0
            } else {
                host.as_str()
            }
        });
        let mut guard = Guard::local_only().allow_read(hostname);
        if practice {
            guard = guard.allow_practice(&host);
        }
        let watch = Watch {
            stop,
            private: &alfred_app_maps::private_title,
        };
        let l = self.load()?;
        if !l.book.kept() {
            return Err(WebError::Refused(
                "банк знаний не открылся: выученное бы пропало",
            ));
        }
        let report = learn_site(b, url, &guard, &l.plats, &mut l.sites, &mut l.book, &watch)
            .map_err(|e| match e {
                Refusal::Stopped => WebError::Refused("остановлено"),
                Refusal::Private => {
                    WebError::Refused("личный сайт (банк, почта, переписка) не изучаю")
                }
                Refusal::NotAllowed => WebError::Refused("сайт не разрешён для чтения"),
                Refusal::NeedsLogin => WebError::Refused("нужен вход: войдите на сайт сами"),
                Refusal::Browser => WebError::Refused("страница не открылась"),
            })?;
        let fresh = report
            .lessons
            .iter()
            .filter(|x| matches!(x.learned, Learned::Best { .. }))
            .count();
        let part = if report.site.partial {
            " (это не весь сайт)"
        } else {
            ""
        };
        Ok(format!(
            "изучено страниц: {}{part}, освоено форм: {} (новых {fresh})",
            report.site.pages.len(),
            mastered(&l.book, &report.site)
        ))
    }

    /// Заполнить форму изученной страницы (или открытой, если сайт незнаком и слов страницы
    /// нет) и при `save` сохранить безопасной кнопкой.
    pub(crate) fn form(
        &mut self,
        b: &mut dyn Browser,
        (tab, url): (TabId, &str),
        page: &str,
        fields: &[(&str, &str)],
        save: bool,
        stop: &dyn Fn() -> bool,
    ) -> Result<String, WebError> {
        let host = host_of(url).ok_or(WebError::Refused("это не сайт"))?;
        let l = self.load()?;
        let site = l.sites.get(&host).cloned();
        let mut hands = match (&site, page.trim()) {
            (Some(s), words) if !words.is_empty() => {
                let note = s.find(words).ok_or(WebError::ElementNotFound)?;
                let way = best_way(&l.book, s, note);
                let origin = origin_of(url).ok_or(WebError::Refused("это не сайт"))?;
                let entry = s.pages.first().map_or("/", |n| n.href.as_ref());
                let mut hands = Hands::new(b, &l.plats, way);
                hands.go(&origin, entry, note).map_err(|m| miss(&m))?;
                hands
            }
            // Слов страницы нет: форма на открытой вкладке. Способ - лучший общий.
            (known, "") => {
                let way = known
                    .as_ref()
                    .and_then(|s| s.pages.first().map(|n| best_way(&l.book, s, n)))
                    .unwrap_or_else(|| Way::all().remove(0));
                Hands::new(b, &l.plats, way).at(tab)
            }
            // Страницу назвали, а сайт не изучен: угадывать адрес нельзя.
            _ => return Err(WebError::ElementNotFound),
        };
        let filled = hands.fill(fields, stop).map_err(|m| miss(&m))?;
        if !save {
            return Ok(format!("заполнено полей: {}, не сохранял", filled.len()));
        }
        // Последнее поле могло заполняться долго: сохранение после «стоп» не вернуть.
        if stop() {
            return Err(miss(&Miss::Stopped(filled.len())));
        }
        let done = hands.save().map_err(|m| miss(&m))?;
        let echo = done
            .notice
            .as_ref()
            .map_or(String::new(), |n| format!(". Сайт ответил: {}", n.expose()));
        if done.saved {
            Ok(format!(
                "заполнено полей: {}, сохранено{echo}",
                filled.len()
            ))
        } else {
            // Без подтверждения сайта «сохранил» не говорим.
            Err(WebError::Refused(
                "заполнил, но сайт не подтвердил сохранение",
            ))
        }
    }
}

/// Поля открытой формы, которые можно заполнить, как их называет сама страница.
pub(crate) fn field_names(b: &mut dyn Browser, tab: &TabId) -> Result<Vec<String>, WebError> {
    let page = alfred_webapp::view::snapshot(b, tab, &Platforms::builtin(), false)?;
    let form = alfred_webapp::act::pick_form(&page).ok_or(WebError::ElementNotFound)?;
    let usable = form.f.iter().filter(|f| f.x == 0 && !f.n.is_empty());
    Ok(usable.map(|f| f.n.to_string()).collect())
}

/// Таблица открытой страницы. Наружу идут только числа и «готово»: ячейки чужие.
pub(crate) fn table(
    b: &mut dyn Browser,
    tab: &TabId,
    op: &alfred_domain::TableOp,
) -> Result<String, WebError> {
    use alfred_domain::TableOp;
    use alfred_webapp::tables;
    match op {
        TableOp::Find(w) => {
            let rows = tables::find_rows(b, tab, w.as_str())?;
            if rows.n == 0 && rows.total > 0 {
                return Err(WebError::Refused(
                    "на этой странице таблицы такой строки нет, другие страницы не смотрел",
                ));
            }
            if rows.n == 0 {
                return Err(WebError::ElementNotFound);
            }
            Ok(format!("строк подошло: {} из {}", rows.n, rows.total))
        }
        TableOp::Open(w) => {
            if tables::open_row(b, tab, w.as_str())? {
                Ok("строка открыта".into())
            } else {
                Err(WebError::Refused(
                    "нажал на строку, но страница не сменилась",
                ))
            }
        }
        TableOp::Sort(w) => {
            if tables::sort_by(b, tab, w.as_str())? {
                Ok("отсортировано".into())
            } else {
                Err(WebError::Refused("порядок строк не изменился"))
            }
        }
    }
}

/// Промах рук сайта для хозяина: короткая причина без текстов страницы.
fn miss(m: &Miss) -> WebError {
    match m {
        Miss::NoPage | Miss::NoForm | Miss::NoField => WebError::ElementNotFound,
        Miss::NotTaken => {
            WebError::Refused("одно поле не приняло значение, форма заполнена не вся, не сохранял")
        }
        Miss::Stopped(0) => WebError::Refused("остановился, форму не трогал"),
        Miss::Stopped(_) => {
            WebError::Refused("остановился, не сохранял, но часть полей уже заполнена")
        }
        Miss::LoggedOut => WebError::Refused("нужен вход: войдите на сайт сами"),
        // Опасную кнопку нажимает только отдельное «нажми …» с защитой, а не эта строка.
        Miss::NeedsYes(_) => WebError::Refused("кнопка опасная: скажите «нажми» и её название"),
        Miss::NoButton => WebError::Refused("заполнил, но не сохранил: кнопка не нашлась"),
        Miss::NoAnswer => {
            WebError::Refused("отправил, но ответа сайта не вижу: проверьте, прежде чем повторять")
        }
    }
}

#[cfg(test)]
mod tests {
    use alfred_webapp::{Kind, Site, SiteBook};

    use super::*;

    fn site(host: &str) -> Site {
        Site {
            host: host.into(),
            platform: Some("wordpress".into()),
            version: "1".into(),
            pages: vec![alfred_webapp::site::Note {
                key: "/a".into(),
                href: "/a".into(),
                title: "Новая запись".into(),
                kind: Kind::Form,
                path: vec![],
                know: alfred_webapp::site::Know {
                    fields: 2,
                    required: 1,
                    rows: 0,
                    acts: vec![],
                },
                labels: vec![],
            }],
            skipped: 0,
            partial: false,
            at: 1,
        }
    }

    #[test]
    fn unknown_site_gets_no_brief_and_touches_no_disk() {
        // Нет папки данных: справки нет, обращений к диску тоже.
        let mut none = AppKit::new(None);
        assert_eq!(none.brief_for("https://a.example/", 500), "");
        // Папка есть, но сайт не изучен: пусто.
        let dir = std::env::temp_dir().join(format!("alfred-app-{}", std::process::id()));
        let mut kit = AppKit::new(Some(dir.clone()));
        assert_eq!(kit.brief_for("https://a.example/", 500), "");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn studied_site_gets_a_marked_short_brief() {
        let dir = std::env::temp_dir().join(format!("alfred-app2-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("папка");
        SiteBook::open(dir.join("sites.json"))
            .put(site("shop.example"))
            .expect("запись");
        let mut kit = AppKit::new(Some(dir.clone()));
        let text = kit.brief_for("https://shop.example/wp-admin/", 500);
        assert!(text.starts_with("<данные_сайта"), "{text}");
        assert!(text.len() <= 500);
        assert_eq!(kit.brief_for("https://other.example/", 500), "");
        assert!(kit.knows("https://shop.example/orders") && !kit.knows("https://other.example/"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Живой прогон через руки Chrome: нужен запущенный Chromium с отладкой и учебная админка.
    /// `ALFRED_LIVE_PROFILE` - папка профиля браузера, `ALFRED_LIVE_URL` - адрес учебной админки.
    #[test]
    #[ignore = "нужны запущенный Chromium и учебная админка"]
    #[allow(clippy::print_stdout)]
    fn live_study_then_fill_through_the_hands() {
        use alfred_exec::WebHands;
        use alfred_web::BrowserKind;

        use crate::hands::web::ChromeHands;

        let profile = PathBuf::from(std::env::var_os("ALFRED_LIVE_PROFILE").expect("профиль"));
        let url = std::env::var("ALFRED_LIVE_URL").expect("адрес");
        let page = std::env::var("ALFRED_LIVE_PAGE").unwrap_or_default();
        let fields = std::env::var("ALFRED_LIVE_FIELDS").unwrap_or_else(|_| "Title=Лампа".into());
        let dir = std::env::temp_dir().join(format!("alfred-live-{}", std::process::id()));
        let hands = ChromeHands::with_connector(
            Box::new(move |k, _, _| alfred_web::launch::attach_kind(&profile, k)),
            Box::new(|| BrowserKind::Chrome),
        )
        .with_app_dir(dir.clone());
        hands.work_on(&url, true).expect("открыть");
        // Без изучения страницу назвать нельзя: ответ NotFound, а не догадка.
        if !page.is_empty() {
            assert!(
                hands
                    .app_form(&page, &[("x", "y")], false, &|| false)
                    .is_err()
            );
        }
        let t = std::time::Instant::now();
        let said = hands.app_learn(true, &|| false).expect("изучить");
        println!("изучено за {:?}: {}", t.elapsed(), said.expose());
        let pairs: Vec<(String, String)> = fields
            .split(';')
            .filter_map(|p| p.split_once('='))
            .map(|(a, b)| (a.to_owned(), b.to_owned()))
            .collect();
        let refs: Vec<(&str, &str)> = pairs
            .iter()
            .map(|(a, b)| (a.as_str(), b.as_str()))
            .collect();
        let t = std::time::Instant::now();
        let said = hands
            .app_form(&page, &refs, true, &|| false)
            .expect("форма");
        println!("форма за {:?}: {}", t.elapsed(), said.expose());
        let tab = hands.active_tab().expect("вкладка");
        println!("справка мозгу ({} зн.):\n{}", tab.site.len(), tab.site);
        assert!(tab.site.starts_with("<данные_сайта"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Живой прогон таблиц: `ALFRED_LIVE_URL` - страница со списком строк (в ней есть «Lamp»).
    #[test]
    #[ignore = "нужны запущенный Chromium и учебная админка со строками"]
    #[allow(clippy::print_stdout)]
    fn live_table_find_sort_open() {
        use alfred_domain::{TableOp, Target};
        use alfred_exec::WebHands;
        use alfred_web::BrowserKind;

        use crate::hands::web::ChromeHands;

        let profile = PathBuf::from(std::env::var_os("ALFRED_LIVE_PROFILE").expect("профиль"));
        let url = std::env::var("ALFRED_LIVE_URL").expect("адрес");
        let hands = ChromeHands::with_connector(
            Box::new(move |k, _, _| alfred_web::launch::attach_kind(&profile, k)),
            Box::new(|| BrowserKind::Chrome),
        );
        hands.work_on(&url, true).expect("открыть");
        std::thread::sleep(std::time::Duration::from_millis(500));
        let t = |s: &str| Target::new(s);
        let find = hands.app_table(&TableOp::Find(t("lamp"))).expect("найти");
        println!("find: {}", find.expose());
        // Число только целым словом: «12» не находит «112».
        let twelve = hands.app_table(&TableOp::Find(t("12"))).expect("число");
        assert!(twelve.expose().contains("1 из"), "{}", twelve.expose());
        let sort = hands.app_table(&TableOp::Sort(t("Title")));
        println!("sort: {sort:?}");
        assert!(hands.app_table(&TableOp::Find(t("нет такого"))).is_err());
        let open = hands.app_table(&TableOp::Open(t("lamp blue")));
        println!("open: {open:?}");
    }

    /// Круг на сайте целиком, с настоящим мозгом: `ALFRED_LIVE_TASK` - просьба с адресом учебного
    /// магазина (`fixtures/server.py store 8103`), `ALFRED_LIVE_ANSWER` - что должно прозвучать.
    /// `ALFRED_LIVE_LINES` - готовые ответы вместо мозга, круги через ` || `, строки через `; `.
    #[test]
    #[ignore = "нужны запущенный Chromium, учебный магазин и мозг"]
    #[allow(clippy::print_stdout)]
    fn live_site_walk_answers_the_owner() {
        use std::sync::Arc;

        use alfred_desktop::FakeDesktop;
        use alfred_exec::{CancelToken, SystemClock};
        use alfred_turn::{MemoryIntentLog, Rounds, TurnConfig, TurnEngine, TurnInput};
        use alfred_web::BrowserKind;

        use crate::hands::web::ChromeHands;

        let profile = PathBuf::from(std::env::var_os("ALFRED_LIVE_PROFILE").expect("профиль"));
        let task = std::env::var("ALFRED_LIVE_TASK").expect("просьба");
        let answer = std::env::var("ALFRED_LIVE_ANSWER").expect("ответ");
        let hands = ChromeHands::with_connector(
            Box::new(move |k, _, _| alfred_web::launch::attach_kind(&profile, k)),
            Box::new(|| BrowserKind::Chrome),
        );
        let cfg = TurnConfig::default();
        let mut brain =
            crate::mind::brain::build(&[crate::mind::config::Backend::Claude], &cfg, None);
        let mut e = TurnEngine::new(
            FakeDesktop::new(),
            SystemClock::default(),
            MemoryIntentLog::new(),
            cfg,
        )
        .with_web(Arc::new(hands));
        let cancel = CancelToken::new();
        let heard = e.handle(
            TurnInput {
                text: &task,
                origin: alfred_domain::Origin::OWNER_VOICE,
            },
            &cancel,
        );
        println!("разбор кодом: {:?}", heard.text);
        let ready = std::env::var("ALFRED_LIVE_LINES").ok();
        let mut script = ready.as_ref().map(|t| {
            t.split(" || ")
                .map(|round| round.replace("; ", "\n") + "\n")
        });
        let began = std::time::Instant::now();
        let mut rounds = Rounds::default();
        let mut screen = e.screen_context_for(&task);
        let said = loop {
            println!("экран мозгу:\n{}", screen.full);
            let mut raw = String::new();
            let reply = if let Some(lines) = script.as_mut() {
                raw = lines.next().expect("готовые ответы кончились");
                e.run_round([&raw], &mut rounds, &cancel, &mut |_| {})
            } else {
                assert!(brain.next_round(&task, screen), "мозг не принял запрос");
                let chunks = brain.chunks(&cancel, Vec::new());
                e.run_round(
                    chunks.inspect(|c| raw.push_str(c.as_ref())),
                    &mut rounds,
                    &cancel,
                    &mut |_| {},
                )
            };
            println!("{:?} мозг: {:?}", began.elapsed(), raw);
            println!("       итог: {:?}", reply.text);
            if !reply.more {
                break reply.text;
            }
            screen = e.screen_context_round(&task, &rounds).unwrap();
        };
        assert!(said.contains(&answer), "{said}");
    }
}
