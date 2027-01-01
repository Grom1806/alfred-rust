//! Сайты, поиск, файлы, память, напоминания: разбор живой фразы, точный и по слуху.

#![allow(clippy::unnecessary_wraps)]

use alfred_domain::RemindDay::{Every, InDays, InMonths, Weekday};
use alfred_domain::{
    ActionKind, RemindDay, ResultPick, TabSide, Target, WebBrowser, WebEngine, WebScroll, WebTabOp,
    WhichWeek,
};
use alfred_intent::{Parser, site_url};

fn t(s: &str) -> Target {
    Target::new(s)
}

fn kind(text: &str) -> Option<ActionKind> {
    Parser::default().parse(text).map(|p| p.kind)
}

fn site(url: &str) -> Option<ActionKind> {
    Some(ActionKind::OpenSite { site: t(url) })
}

fn search(engine: WebEngine, q: &str) -> Option<ActionKind> {
    Some(ActionKind::WebSearch {
        engine,
        query: t(q),
    })
}

fn scroll(dir: WebScroll) -> Option<ActionKind> {
    Some(ActionKind::WebScroll { dir })
}

const YT: &str = "https://www.youtube.com/";

#[test]
fn open_known_sites_exact_and_misheard() {
    for p in [
        "открой ютуб",
        "Открой ютуб!",
        "Альфред, открой ютуб пожалуйста",
        "открой youtube",
        "открой сайт ютуб",
        "открой ютуба",
        // Ошибки слуха: глагол и название.
        "откой ютуб",
        "открой ютюб",
        "открой юутуб",
        "открай ютуб",
    ] {
        assert_eq!(kind(p), site(YT), "{p}");
    }
    assert_eq!(
        kind("открой вк"),
        site("https://vk.com/"),
        "короткое слово только точно"
    );
    assert_eq!(kind("открой википедию"), site("https://ru.wikipedia.org/"));
    // Сайт вместе с тем, чей он: сразу, а не поиском по истории и не через мозг.
    for (said, url) in [
        ("открой гугл карты", "https://www.google.com/maps"),
        ("открой яндекс карты", "https://yandex.ru/maps/"),
        ("открой яндекс погоду", "https://yandex.ru/pogoda/"),
        ("открой переводчик гугла", "https://translate.google.com/"),
    ] {
        assert_eq!(kind(said), site(url), "{said}");
    }
    assert_ne!(
        kind("открой гугл карты казани"),
        site("https://www.google.com/maps")
    );
}

#[test]
fn open_site_by_address_needs_the_word_site() {
    assert_eq!(kind("открой сайт example.com"), site("https://example.com"));
    // Без слова «сайт» адрес не угадываем: это может быть файл или программа.
    assert_eq!(kind("открой example.com"), None);
    assert_eq!(kind("открой сайт котики"), None);
}

#[test]
fn google_is_still_the_chrome_app() {
    assert_eq!(
        kind("открой гугл"),
        Some(ActionKind::OpenApp {
            app: alfred_domain::AppId::new("chrome").unwrap_or_else(|| unreachable!())
        })
    );
}

#[test]
fn web_search_with_engine_before_or_after() {
    use WebEngine::{Google, Yandex, YouTube};
    let cases = [
        ("найди в гугле котов", Google, "котов"),
        ("найди в google котов", Google, "котов"),
        ("найди в интернете рецепт борща", Google, "рецепт борща"),
        ("найди в ютубе котов", YouTube, "котов"),
        ("найди на ютубе котов", YouTube, "котов"),
        ("найди в яндексе погоду", Yandex, "погоду"),
        ("поищи в гугле котов", Google, "котов"),
        ("найди котов в гугле", Google, "котов"),
        ("найди пасту в ютубе", YouTube, "пасту"),
        ("Альфред найди в гугле котов пожалуйста", Google, "котов"),
        // Ошибки слуха.
        ("найде в гугле котов", Google, "котов"),
        ("найди в гугли котов", Google, "котов"),
        ("найди в ютюбе котов", YouTube, "котов"),
        ("найди в яндехсе погоду", Yandex, "погоду"),
    ];
    for (p, e, q) in cases {
        assert_eq!(kind(p), search(e, q), "{p}");
    }
}

#[test]
fn search_without_a_place_goes_to_the_brain() {
    for p in ["найди котов", "найди", "найди в гугле", "найди в"] {
        assert_eq!(kind(p), None, "{p}");
    }
}

#[test]
fn search_keeps_the_tail() {
    let mut p = Parser::default();
    let r = p.parse("найди в гугле котов и потом открой блокнот");
    assert_eq!(
        r.as_ref().map(|r| r.kind.clone()),
        search(WebEngine::Google, "котов")
    );
    assert_eq!(r.and_then(|r| r.tail), Some("открой блокнот"));
    // «и» внутри запроса не разрывает его.
    assert_eq!(
        kind("найди в гугле кошек и собак"),
        search(WebEngine::Google, "кошек и собак")
    );
}

#[test]
fn read_page_phrases() {
    for p in [
        "прочитай страницу",
        "прочитай эту страницу",
        "прочитай мне страницу",
        "прочитай сайт",
        "прочитай статью",
        "зачитай страницу",
        "прочти страницу пожалуйста",
        "что на странице",
        "что написано на странице",
        "что там на сайте",
        // Слух.
        "прочитай страницы",
        "прочитай страницу вслух",
        "прочетай страницу",
    ] {
        assert_eq!(kind(p), Some(ActionKind::ReadPage), "{p}");
    }
    for p in ["прочитай", "прочитай книгу", "прочитай файл отчёт"]
    {
        assert_eq!(kind(p), None, "{p}");
    }
}

#[test]
fn back_and_scroll() {
    for p in [
        "назад",
        "Назад!",
        "Альфред, назад",
        "назад пожалуйста",
        "предыдущая страница",
        "на предыдущую страницу",
    ] {
        assert_eq!(kind(p), Some(ActionKind::WebBack), "{p}");
    }
    assert_eq!(kind("пролистай вниз"), scroll(WebScroll::Down));
    assert_eq!(kind("пролистай страницу вниз"), scroll(WebScroll::Down));
    assert_eq!(kind("пролистай"), scroll(WebScroll::Down));
    assert_eq!(kind("прокрути вверх"), scroll(WebScroll::Up));
    assert_eq!(kind("листай ниже"), scroll(WebScroll::Down));
    assert_eq!(kind("пролистай в начало"), scroll(WebScroll::Top));
    assert_eq!(kind("прокрути в конец"), scroll(WebScroll::Bottom));
    assert_eq!(
        kind("пролистай до конца страницы"),
        scroll(WebScroll::Bottom)
    );
    // Слух.
    assert_eq!(kind("пролистай внис"), scroll(WebScroll::Down));
    assert_eq!(kind("пралистай вниз"), scroll(WebScroll::Down));
    // Чужие слова не делают прокрутку.
    assert_eq!(kind("пролистай книгу"), None);
    // «Верни назад» остаётся откатом настроек.
    assert_eq!(kind("верни назад"), Some(ActionKind::UndoLast));
    assert_eq!(kind("вернись назад"), Some(ActionKind::WebBack));
}

#[test]
fn click_on_the_page_beats_pressing_in_the_window() {
    let click = |s: &str| Some(ActionKind::ClickText { text: t(s) });
    assert_eq!(kind("нажми на странице Войти"), click("Войти"));
    assert_eq!(
        kind("кликни на сайте Купить сейчас"),
        click("Купить сейчас")
    );
    assert_eq!(kind("нажми Войти на странице"), click("Войти"));
    // Без слов о странице это по-прежнему кнопка в окне.
    assert_eq!(
        kind("нажми Войти"),
        Some(ActionKind::Press {
            app: None,
            target: t("Войти")
        })
    );
}

#[test]
fn files_find_open_folder() {
    let find = |q: &str| Some(ActionKind::FindFile { query: t(q) });
    let open = |q: &str, folder| {
        Some(ActionKind::OpenFile {
            query: t(q),
            folder,
        })
    };
    assert_eq!(kind("найди файл отчёт"), find("отчёт"));
    assert_eq!(kind("найди документ счёт за свет"), find("счёт за свет"));
    assert_eq!(kind("найди файл"), None);
    assert_eq!(kind("открой папку загрузки"), open("загрузки", true));
    assert_eq!(kind("открой папку отчёты"), open("отчёты", true));
    assert_eq!(kind("открой файл отчёт"), open("отчёт", false));
    assert_eq!(kind("открой загрузки"), open("загрузки", true));
    assert_eq!(kind("открой рабочий стол"), open("рабочий стол", true));
    assert_eq!(kind("открой документы"), open("документы", true));
    // Слух.
    assert_eq!(kind("найди файл отчёт"), find("отчёт"));
    assert_eq!(kind("открой загрузкы"), open("загрузкы", true));
    assert_eq!(kind("откой папку загрузки"), open("загрузки", true));
}

#[test]
fn files_delete_copy_move_rename() {
    let q = |s: &str| t(s);
    assert_eq!(
        kind("удали файл отчёт"),
        Some(ActionKind::DeleteFile {
            query: q("отчёт")
        })
    );
    assert_eq!(
        kind("удали файл отчёт пожалуйста"),
        Some(ActionKind::DeleteFile {
            query: q("отчёт")
        })
    );
    // Без слова «файл» удаление не берём: «удали сообщение» — дело мозга.
    assert_eq!(kind("удали отчёт"), None);
    assert_eq!(kind("удали файл"), None);
    assert_eq!(
        kind("скопируй файл отчёт в документы"),
        Some(ActionKind::CopyFile {
            query: q("отчёт"),
            dest: q("документы")
        })
    );
    assert_eq!(
        kind("перенеси отчёт в папку загрузки"),
        Some(ActionKind::MoveFile {
            query: q("отчёт"),
            dest: q("загрузки")
        })
    );
    assert_eq!(
        kind("переименуй файл отчёт в итоги"),
        Some(ActionKind::RenameFile {
            query: q("отчёт"),
            new_name: q("итоги")
        })
    );
    assert_eq!(kind("перенеси файл отчёт"), None);
    // Лист таблицы — не файл: дело уходит мозгу.
    assert_eq!(kind("переименуй лист в декабрь"), None);
}

#[test]
fn similar_but_different_verbs_do_not_delete_or_forget() {
    for p in ["удалил файл отчёт", "забыл про ключи", "забуду про ключи"]
    {
        assert_eq!(kind(p), None, "{p}");
    }
}

#[test]
fn memory_phrases() {
    let remember = |s: &str| Some(ActionKind::Remember { text: t(s) });
    let recall = |s: &str| Some(ActionKind::Recall { query: t(s) });
    let forget = |s: &str| Some(ActionKind::Forget { query: t(s) });
    assert_eq!(kind("запомни что ключи в ящике"), remember("ключи в ящике"));
    // Запись в документ это не память.
    assert_eq!(kind("запиши рецепт блинов в файл на рабочий стол"), None);
    assert_eq!(
        kind("запомни что ключи в папке на столе"),
        remember("ключи в папке на столе")
    );
    assert_eq!(kind("запомни: я люблю чай"), remember("я люблю чай"));
    assert_eq!(
        kind("запомни что ключи у мамы и документы на столе"),
        remember("ключи у мамы и документы на столе")
    );
    assert_eq!(kind("запомни"), None);
    assert_eq!(kind("запомни что"), None);
    assert_eq!(kind("что ты помнишь про ключи"), recall("ключи"));
    assert_eq!(kind("что ты знаешь о моей маме"), recall("моей маме"));
    assert_eq!(kind("Альфред, что ты помнишь про ключи?"), recall("ключи"));
    assert_eq!(kind("вспомни про ключи"), recall("ключи"));
    assert_eq!(kind("что ты помнишь"), None);
    assert_eq!(kind("что ты обо мне помнишь?"), recall("обо мне"));
    assert_eq!(kind("что ты помнишь обо мне"), recall("мне"));
    assert_eq!(kind("забудь про ключи"), forget("ключи"));
    assert_eq!(kind("забудь что ключи в ящике"), forget("ключи в ящике"));
    // Последнее сказанное код знает сам, а «его» знает мозг.
    assert_eq!(kind("забудь это"), forget("это"));
    assert_eq!(kind("забудь про него"), None);
    // Снять на запись это не память, а заметка о звонке ею остаётся.
    assert_eq!(kind("запиши экран"), None);
    assert_eq!(kind("запиши наш разговор"), None);
    assert_eq!(
        kind("запиши звонок маме в три"),
        remember("звонок маме в три")
    );
    // Слух.
    assert_eq!(kind("запомни что я люблю чай"), remember("я люблю чай"));
    assert_eq!(kind("запомнии что я люблю чай"), remember("я люблю чай"));
    assert_eq!(kind("что ты помнеш про ключи"), recall("ключи"));
}

#[test]
fn reminders_and_timers() {
    let remind = |secs, text: &str| {
        Some(ActionKind::Remind {
            after_secs: secs,
            text: t(text),
        })
    };
    let timer = |secs| Some(ActionKind::Timer { secs });
    assert_eq!(
        kind("напомни через 10 минут позвонить маме"),
        remind(600, "позвонить маме")
    );
    assert_eq!(
        kind("напомни через десять минут позвонить маме"),
        remind(600, "позвонить маме")
    );
    assert_eq!(
        kind("напомни мне через час выпить воду"),
        remind(3600, "выпить воду")
    );
    assert_eq!(
        kind("напомни позвонить маме через 5 минут"),
        remind(300, "позвонить маме")
    );
    assert_eq!(
        kind("напомни через полчаса что пора идти"),
        remind(1800, "пора идти")
    );
    assert_eq!(
        kind("напомни через двадцать пять минут про чайник"),
        remind(1500, "про чайник")
    );
    assert_eq!(kind("напомни через 30 секунд"), remind(30, ""));
    assert_eq!(kind("напомни позвонить маме"), None);
    assert_eq!(kind("напомни через 2000 часов выйти"), None);
    assert_eq!(kind("поставь таймер на 5 минут"), timer(300));
    assert_eq!(kind("поставь таймер на пять минут"), timer(300));
    assert_eq!(kind("поставь таймер на две минуты"), timer(120));
    assert_eq!(kind("таймер на 10 минут"), timer(600));
    assert_eq!(kind("поставь мне таймер на минуту"), timer(60));
    assert_eq!(kind("запусти таймер на 1 час"), timer(3600));
    assert_eq!(kind("поставь таймер"), None);
    assert_eq!(kind("поставь будильник на 5 минут"), timer(300));
    // Слух.
    assert_eq!(
        kind("напомни через 10 минут позвонить"),
        remind(600, "позвонить")
    );
    assert_eq!(
        kind("напомны через 10 минут позвонить"),
        remind(600, "позвонить")
    );
    assert_eq!(kind("пастав таймер на 5 минут"), timer(300));
    assert_eq!(kind("поставь таймер на 5 минут"), timer(300));
}

#[test]
fn settings_and_apps_are_not_stolen() {
    assert_eq!(
        kind("включи тёмную тему"),
        Some(ActionKind::SetSetting(alfred_domain::SettingCmd::DarkMode(
            true
        )))
    );
    assert!(matches!(
        kind("зокрой хроме"),
        Some(ActionKind::CloseApp { .. })
    ));
    assert!(matches!(
        kind("откой блакнот"),
        Some(ActionKind::OpenApp { .. })
    ));
    assert!(matches!(
        kind("поставь блокнот"),
        None | Some(ActionKind::OpenApp { .. })
    ));
}

#[test]
fn chain_goes_on_after_world_actions() {
    let mut p = Parser::default();
    let r = p.parse("открой ютуб и потом найди в ютубе котов");
    assert_eq!(r.as_ref().map(|r| r.kind.clone()), site(YT));
    assert_eq!(r.and_then(|r| r.tail), Some("найди в ютубе котов"));
    let r = p.parse("открой блокнот и найди файл отчёт");
    assert!(matches!(
        r.as_ref().map(|r| &r.kind),
        Some(ActionKind::OpenApp { .. })
    ));
    assert_eq!(r.and_then(|r| r.tail), Some("найди файл отчёт"));
}

#[test]
fn site_url_for_plan_lines() {
    assert_eq!(site_url("ютуб").as_deref(), Some(YT));
    assert_eq!(
        site_url("example.com").as_deref(),
        Some("https://example.com")
    );
    assert_eq!(site_url("котики"), None);
}

#[test]
fn random_words_never_panic() {
    let mut p = Parser::default();
    let words = [
        "найди",
        "в",
        "гугле",
        "и",
        "потом",
        "запомни",
        "что",
        "напомни",
        "через",
        "минут",
        "10",
        "файл",
        "удали",
        "таймер",
        "поставь",
        "на",
        "назад",
        "страницу",
        "ё",
    ];
    let mut seed: u64 = 0x1234_5678_9ABC_DEF1;
    for _ in 0..300 {
        let mut s = String::new();
        for _ in 0..10 {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            let idx = usize::try_from(seed >> 33).unwrap_or(0) % words.len();
            s.push_str(words[idx]);
            s.push(' ');
        }
        let _ = p.parse(&s);
    }
}

/// Фраза целиком: первое действие и все продолжения.
fn chain(text: &str) -> Vec<ActionKind> {
    let mut parser = Parser::default();
    let mut out = Vec::new();
    let mut rest = Some(text);
    while let Some(r) = rest {
        let Some(p) = parser.parse(r) else { break };
        out.push(p.kind);
        rest = p.tail;
    }
    out
}

fn use_browser(b: WebBrowser) -> ActionKind {
    ActionKind::UseBrowser { browser: b }
}

#[test]
fn site_in_named_browser_is_browser_then_site() {
    for (phrase, b) in [
        ("открой ютуб в эдже", WebBrowser::Edge),
        ("открой ютуб в Эдже", WebBrowser::Edge),
        ("Альфред, открой ютуб в фаерфоксе", WebBrowser::Firefox),
        ("открой ютуб во фаерфоксе", WebBrowser::Firefox),
        ("открой ютуб в хроме", WebBrowser::Chrome),
        ("открой ютуб в опере", WebBrowser::Opera),
        ("открой ютуб в брейве", WebBrowser::Brave),
        ("открой ютуб в яндекс браузере", WebBrowser::Yandex),
        ("открой ютуб в вивальди", WebBrowser::Vivaldi),
    ] {
        assert_eq!(
            chain(phrase),
            vec![use_browser(b), ActionKind::OpenSite { site: t(YT) }],
            "{phrase}"
        );
    }
    // Название в начале.
    assert_eq!(
        chain("в эдже открой ютуб"),
        vec![
            use_browser(WebBrowser::Edge),
            ActionKind::OpenSite { site: t(YT) }
        ]
    );
    // Поиск и чтение тоже.
    assert_eq!(
        chain("найди в гугле котов в фаерфоксе"),
        vec![
            use_browser(WebBrowser::Firefox),
            ActionKind::WebSearch {
                engine: WebEngine::Google,
                query: t("котов")
            }
        ]
    );
    assert_eq!(
        chain("прочитай страницу в эдже"),
        vec![use_browser(WebBrowser::Edge), ActionKind::ReadPage]
    );
}

#[test]
fn where_to_look_is_not_a_part_of_the_question() {
    let google = |q| search(WebEngine::Google, q);
    for (said, want) in [
        (
            "погугли в новой вкладке как сделать гончарный круг",
            google("как сделать гончарный круг"),
        ),
        ("погугли в ютубе котов", search(WebEngine::YouTube, "котов")),
        // Предлог в самом вопросе.
        (
            "погугли в каком году построили мост",
            google("в каком году построили мост"),
        ),
        (
            "погугли на каком языке говорят в чили",
            google("на каком языке говорят в чили"),
        ),
        // Место это или вопрос, решает мозг.
        ("погугли как открыть ссылку в новой вкладке", None),
        ("погугли на втором экране погоду в риме", None),
    ] {
        assert_eq!(kind(said), want, "{said}");
    }
}

#[test]
fn browser_names_alone_stay_apps_and_non_web_phrases_are_untouched() {
    // Открыть сам браузер или записать слово в тексте не выбор браузера.
    for p in [
        "открой эдж",
        "открой хром",
        "закрой фаерфокс",
        "запусти оперу",
    ] {
        assert!(
            !chain(p)
                .iter()
                .any(|k| matches!(k, ActionKind::UseBrowser { .. })),
            "{p}"
        );
    }
    assert!(
        !chain("напиши привет в хроме")
            .iter()
            .any(|k| matches!(k, ActionKind::UseBrowser { .. }))
    );
    assert!(
        !chain("запомни что я люблю чай в эдже")
            .iter()
            .any(|k| matches!(k, ActionKind::UseBrowser { .. }))
    );
}

#[test]
fn tab_phrases() {
    let tab = |op| Some(ActionKind::WebTab { op });
    assert_eq!(kind("закрой вкладку"), tab(WebTabOp::Close));
    assert_eq!(kind("закрой эту вкладку"), tab(WebTabOp::Close));
    assert_eq!(
        kind("закрой текущую вкладку пожалуйста"),
        tab(WebTabOp::Close)
    );
    assert_eq!(kind("новая вкладка"), tab(WebTabOp::New));
    assert_eq!(kind("открой новую вкладку"), tab(WebTabOp::New));
    assert_eq!(kind("создай вкладку"), tab(WebTabOp::New));
    assert_eq!(
        kind("переключись на вкладку отпуск"),
        tab(WebTabOp::Switch(t("отпуск")))
    );
    assert_eq!(
        kind("перейди на вкладку видео про котов"),
        tab(WebTabOp::Switch(t("видео про котов")))
    );
    assert_eq!(
        kind("переключись на вкладку 2"),
        tab(WebTabOp::Switch(t("2")))
    );
    // Без названия или с лишним словом это не вкладка.
    assert_eq!(kind("переключись на вкладку"), None);
    assert_eq!(kind("закрой вкладку отпуск"), None);
    assert_eq!(kind("открой вкладку"), None);
    // После запятой новая просьба, а не хвост названия.
    assert_eq!(
        kind("переключись на вкладку отчёт май, напиши привет"),
        None
    );
    assert_eq!(
        kind("переключись на вкладку отчёт, где май"),
        tab(WebTabOp::Switch(t("отчёт где май")))
    );
}

/// «Закрой первую вкладку» закрывало открытую: слово перед «вкладку» никто не читал.
#[test]
fn a_tab_named_by_its_place() {
    for (said, place) in [
        ("закрой первую вкладку", "1"),
        ("закрой пожалуйста последнюю вкладку", "last"),
        ("закрой вкладку номер три", "3"),
    ] {
        let op = WebTabOp::CloseSite(t(place));
        assert_eq!(kind(said), Some(ActionKind::WebTab { op }), "{said}");
    }
    for (said, place) in [
        ("открой вторую вкладку", "2"),
        ("переключись на третьей вкладке", "3"),
        ("следующая вкладка", "next"),
        ("перейди на предыдущую вкладку", "prev"),
        ("последняя вкладка", "last"),
    ] {
        let op = WebTabOp::Switch(t(place));
        assert_eq!(kind(said), Some(ActionKind::WebTab { op }), "{said}");
    }
    for said in [
        "закрой лишнюю вкладку",
        "закрой предыдущую вкладку",
        "закрой вторую и третью вкладку",
        "закрой все вкладки",
        "закрой вкладки",
        "закрой последние вкладки",
    ] {
        assert_eq!(kind(said), None, "{said}");
    }
}

#[test]
fn many_tabs_at_once() {
    let many = |side| {
        Some(ActionKind::WebTab {
            op: WebTabOp::CloseMany(side),
        })
    };
    for s in [
        "закрой все вкладки кроме этой",
        "Альфред, закрой, пожалуйста, все вкладки, кроме текущей",
        "закрой остальные вкладки",
        "закрой все другие вкладки",
    ] {
        assert_eq!(kind(s), many(TabSide::Others), "{s}");
    }
    assert_eq!(kind("закрой вкладки справа"), many(TabSide::Right));
    assert_eq!(
        kind("закрой все вкладки слева от этой"),
        many(TabSide::Left)
    );
    for s in [
        "верни вкладки",
        "верни закрытые вкладки",
        "открой закрытые вкладки",
    ] {
        assert_eq!(
            kind(s),
            Some(ActionKind::WebTab {
                op: WebTabOp::Reopen
            }),
            "{s}"
        );
    }
    for s in [
        "закрой эту вкладку и верни прошлую",
        "закрой вкладку и верни предыдущую закрытую вкладку",
    ] {
        assert_eq!(
            kind(s),
            Some(ActionKind::WebTab { op: WebTabOp::Swap }),
            "{s}"
        );
    }
    // Одну вкладку возвращает команда пакета браузера.
    for s in ["верни вкладку", "верни закрытую вкладку"] {
        assert!(
            matches!(kind(s), Some(ActionKind::AppCommand { cmd }) if &*cmd.command == "reopen_tab"),
            "{s}"
        );
    }
    // Другое дело: решает мозг, но ни в коем случае не закрываем всё подряд.
    for s in [
        "закрой все вкладки",
        "закрой все вкладки кроме ютуба",
        "не закрывай вкладки справа",
        "закрой все кроме этой",
        "открой вкладки",
        "закрой эту вкладку и вернись к предыдущей",
    ] {
        assert!(
            !matches!(
                kind(s),
                Some(ActionKind::WebTab {
                    op: WebTabOp::CloseMany(_) | WebTabOp::Reopen | WebTabOp::Swap
                })
            ),
            "{s}"
        );
    }
}

#[test]
fn find_on_page_phrases() {
    let find = |q: &str| Some(ActionKind::FindOnPage { text: t(q) });
    assert_eq!(kind("найди на странице цена"), find("цена"));
    assert_eq!(kind("найди на этой странице слово мир"), find("мир"));
    assert_eq!(kind("найди на странице"), None);
    // Поиск в сети и файлов не задет.
    assert_eq!(
        kind("найди в гугле котов"),
        search(WebEngine::Google, "котов")
    );
}

/// «Слово вокзал» названо дословно, а «цену», «когда открыли мост» и «незнакомое слово» нет.
#[test]
fn a_word_named_as_a_word_is_sought_itself() {
    let mut p = Parser::default();
    for (phrase, word) in [
        ("найди на странице слово вокзал", Some("вокзал")),
        ("Альфред, найди слово «вокзал», пожалуйста", Some("вокзал")),
        (
            "покажи тут фразу быть или не быть",
            Some("быть или не быть"),
        ),
        ("где здесь слово Рейн?", Some("Рейн")),
        ("найди на странице цену", None),
        ("найди на странице, когда открыли мост", None),
        ("найди незнакомое слово", None),
        ("найди слово", None),
        ("запомни слово вокзал", None),
        ("слово вокзал", None),
    ] {
        assert_eq!(p.word_sought(phrase), word, "{phrase}");
    }
}

fn pick(p: ResultPick) -> Option<ActionKind> {
    Some(ActionKind::OpenResult { pick: p })
}

#[test]
fn search_results_are_picked_by_number_video_and_site() {
    assert_eq!(kind("открой второй результат"), pick(ResultPick::Nth(2)));
    assert_eq!(kind("открой третью ссылку"), pick(ResultPick::Nth(3)));
    assert_eq!(kind("открой первое видео"), pick(ResultPick::NthVideo(1)));
    assert_eq!(kind("открой результат номер 4"), pick(ResultPick::Nth(4)));
    assert_eq!(
        kind("открой тот, что с википедии"),
        pick(ResultPick::Words(t("ru.wikipedia.org")))
    );
    assert_eq!(
        kind("открой результат с хабра"),
        pick(ResultPick::Words(t("habr.com")))
    );
    assert_eq!(kind("назад к результатам"), Some(ActionKind::WebBack));
    // Не результаты: прежний разбор остался.
    assert_eq!(kind("открой ютуб"), site(YT));
    assert_eq!(
        kind("открой папку загрузки"),
        Some(ActionKind::OpenFile {
            query: t("загрузки"),
            folder: true
        })
    );
}

#[test]
fn known_pages_open_straight_from_history() {
    assert_eq!(
        kind("открой ту статью про rust с хабра"),
        pick(ResultPick::Visited(t("habr.com rust")))
    );
    assert_eq!(
        kind("открой ютуб настройки"),
        pick(ResultPick::Visited(t("youtube.com настройки")))
    );
    // Без «той самой» это просьба найти, а не вспомнить.
    assert_ne!(
        kind("открой видео про котов"),
        pick(ResultPick::Visited(t("котов")))
    );
}

/// «Не помню такой страницы» отвечалось на «открой Телеграм на втором экране»: место, «заново» и
/// имя программы сходили за название страницы.
#[test]
fn where_and_how_to_open_is_not_a_page_name() {
    // Место окна код знает: сначала открыть, а место остаётся продолжением.
    for (said, first, place) in [
        (
            "открой телеграм на втором экране",
            "открой телеграм",
            "на втором экране",
        ),
        ("Открой ютуб слева!", "открой ютуб", "слева"),
        (
            "открой ютуб на весь экран и сделай погромче",
            "открой ютуб",
            "на весь экран и сделай погромче",
        ),
    ] {
        let mut p = Parser::default();
        let got = p.parse(said).map(|p| (p.kind, p.tail));
        assert_eq!(got, kind(first).map(|k| (k, Some(place))), "{said}");
    }
    // Сайт и так открывается в новой вкладке, а «заново» и «быстро» ничего не меняют.
    for (said, plain) in [
        ("открой ютуб в новой вкладке", "открой ютуб"),
        ("открой в новой вкладке ютуб", "открой ютуб"),
        ("открой ютуб заново", "открой ютуб"),
        ("открой телеграм быстро", "открой телеграм"),
        ("открой ютуб рецепты ещё раз", "открой ютуб рецепты"),
    ] {
        assert!(kind(plain).is_some(), "{plain}");
        assert_eq!(kind(said), kind(plain), "{said}");
    }
    // Этого код не умеет: решает мозг.
    for said in [
        "открой клод код",
        "открой телеграм рядом с хромом",
        // Другой монитор, а не половина этого.
        "открой телеграм на правом экране",
        // «Файл» по звуку похож на «вайлдберриз».
        "открой файл в новой вкладке",
        // Второе окно, а не то же самое ещё раз.
        "открой ещё блокнот",
    ] {
        assert_eq!(kind(said), None, "{said}");
    }
    // Слова о месте бывают и названием.
    for (said, page) in [
        ("открой гитхаб альфред", "github.com альфред"),
        ("открой озон мониторы", "ozon.ru мониторы"),
        ("открой ютуб левый берег", "youtube.com левый берег"),
    ] {
        assert_eq!(kind(said), pick(ResultPick::Visited(t(page))), "{said}");
    }
}

/// 25.12: «в двадцать минут восьмого вечера» мозг поставил на 19:40. Час называет ему код.
#[test]
fn an_hour_told_by_minutes_is_given_in_digits() {
    let clock = |said| alfred_intent::clock_said(said);
    let is = |said, digits: &str| assert_eq!(clock(said).as_deref(), Some(digits), "{said}");
    is(
        "напомни послезавтра в двадцать минут восьмого вечера полить кактус",
        "19:20",
    );
    is(
        "приём у врача без четверти девять, напомни за час",
        "8:45 или 20:45",
    );
    is("встреча завтра утром в половине десятого", "9:30");
    is("разбуди к четверти восьмого утра", "7:15");
    for said in [
        "напомни в девять вечера",
        "через двадцать минут закрой хром",
        "купи хлеб без двух корок",
        "что было в двадцать минут назад",
        "открой четверть первого отчёта",
    ] {
        assert_eq!(clock(said), None, "{said}");
    }
}

#[test]
fn reminders_at_clock_time() {
    let at = |minute, either_half, tomorrow, text: &str| {
        Some(ActionKind::RemindAt {
            minute,
            either_half,
            day: if tomorrow {
                RemindDay::Tomorrow
            } else {
                RemindDay::Nearest
            },
            text: t(text),
        })
    };
    // 24 часа сказаны прямо: час один.
    assert_eq!(
        kind("напомни в 15:00 позвонить маме"),
        at(900, false, false, "позвонить маме")
    );
    assert_eq!(
        kind("напомни мне в пятнадцать ноль ноль позвонить"),
        at(900, false, false, "позвонить")
    );
    // Без «утра/вечера» подходят обе половины суток: решает ближайшая.
    assert_eq!(
        kind("напомни в 9 выпить воду"),
        at(540, true, false, "выпить воду")
    );
    assert_eq!(
        kind("напомни в 9:30 выпить воду"),
        at(570, true, false, "выпить воду")
    );
    assert_eq!(
        kind("напомни в полтретьего позвонить"),
        at(150, true, false, "позвонить")
    );
    assert_eq!(
        kind("напомни в половине третьего позвонить"),
        at(150, true, false, "позвонить")
    );
    // Минуты чужого часа: идёт восьмой час, на часах ещё семь.
    for (said, minute, either) in [
        ("в двадцать минут восьмого вечера", 19 * 60 + 20, false),
        ("в 20 минут восьмого", 7 * 60 + 20, true),
        ("в четверть первого ночи", 15, false),
        ("без четверти девять вечера", 20 * 60 + 45, false),
        ("без двадцати пяти минут шесть утра", 5 * 60 + 35, false),
        ("без четверти двенадцать дня", 11 * 60 + 45, false),
        ("без пяти час", 55, true),
    ] {
        let said = format!("напомни {said} полить кактус");
        assert_eq!(
            kind(&said),
            at(minute, either, false, "полить кактус"),
            "{said}"
        );
    }
    // Уточнения и «завтра».
    assert_eq!(
        kind("напомни в 9 вечера выпить воду"),
        at(21 * 60, false, false, "выпить воду")
    );
    assert_eq!(
        kind("напомни в 3 часа дня позвонить"),
        at(15 * 60, false, false, "позвонить")
    );
    assert_eq!(
        kind("напомни завтра в 9 позвонить"),
        at(540, false, true, "позвонить")
    );
    assert_eq!(
        kind("напомни позвонить завтра в 15:30"),
        at(930, false, true, "позвонить")
    );
    // Длительность по-прежнему длительность; число в тексте - не время.
    assert!(matches!(
        kind("напомни через 20 минут позвонить"),
        Some(ActionKind::Remind {
            after_secs: 1200,
            ..
        })
    ));
    assert!(!matches!(
        kind("напомни положить в 2 пакета хлеб"),
        Some(ActionKind::RemindAt { .. })
    ));
}

/// «В час дня» это 13:00, а не «через час». Половину суток называют и до часа, и после.
#[test]
fn one_o_clock_is_a_time_and_not_a_delay() {
    use RemindDay::{Nearest, Tomorrow};
    for (said, minute, either_half, day) in [
        ("напомни в час дня позвонить", 780, false, Nearest),
        ("напомни в час ночи позвонить", 60, false, Nearest),
        ("напомни в час позвонить", 60, true, Nearest),
        ("напомни завтра в час дня позвонить", 780, false, Tomorrow),
        ("напомни в 7 вечером позвонить", 1140, false, Nearest),
        (
            "напомни завтра вечером в 7 позвонить",
            1140,
            false,
            Tomorrow,
        ),
    ] {
        let call = ActionKind::RemindAt {
            minute,
            either_half,
            day,
            text: t("позвонить"),
        };
        assert_eq!(kind(said), Some(call), "{said}");
    }
    let in_an_hour = ActionKind::Remind {
        after_secs: 3600,
        text: t("позвонить"),
    };
    assert_eq!(kind("напомни через час позвонить"), Some(in_an_hour));
    // В середине фразы час бывает и о деле: решает мозг.
    assert_eq!(kind("напомни позвонить маме в час"), None);
}

const fn plain_day(day: u8) -> RemindDay {
    Weekday(day, WhichWeek::Plain)
}

const fn date_of(day: u8, month: Option<u8>) -> RemindDay {
    RemindDay::Date {
        day,
        month,
        year: None,
    }
}

/// Просьба, минута суток, день и текст.
const NAMED_DAYS: &[(&str, u16, RemindDay, &str)] = &[
    (
        "напомни в пятницу в 15:00 позвонить врачу",
        900,
        plain_day(4),
        "позвонить врачу",
    ),
    (
        "напомни позвонить врачу в пятницу в 3",
        900,
        plain_day(4),
        "позвонить врачу",
    ),
    (
        "напомни в субботу позвонить маме в 15:00",
        900,
        plain_day(5),
        "позвонить маме",
    ),
    (
        "напомни в 9 утра во вторник купить хлеб",
        540,
        plain_day(1),
        "купить хлеб",
    ),
    (
        "напомни в следующий понедельник в 9 сдать отчёт",
        540,
        Weekday(0, WhichWeek::Next),
        "сдать отчёт",
    ),
    (
        "напомни послезавтра в 9 купить хлеб",
        540,
        InDays(2),
        "купить хлеб",
    ),
    (
        "напомни через 2 дня в 9 купить хлеб",
        540,
        InDays(2),
        "купить хлеб",
    ),
    (
        "напомни через неделю в 9 купить хлеб",
        540,
        InDays(7),
        "купить хлеб",
    ),
    (
        "напомни через месяц в полдень поменять щётку",
        720,
        InMonths(1),
        "поменять щётку",
    ),
    (
        "напомни 5 января в 10 оплатить счёт",
        600,
        date_of(5, Some(1)),
        "оплатить счёт",
    ),
    (
        "напомни двадцать пятого декабря в 10 позвонить",
        600,
        date_of(25, Some(12)),
        "позвонить",
    ),
    (
        "напомни 20 первого марта в 10 позвонить алле",
        600,
        date_of(21, Some(3)),
        "позвонить алле",
    ),
    (
        "напомни в 20 первого января позвонить алле",
        1200,
        date_of(1, Some(1)),
        "позвонить алле",
    ),
    (
        "напомни 25 числа в 10 оплатить счёт",
        600,
        date_of(25, None),
        "оплатить счёт",
    ),
    (
        "напоминай каждый день в 9 пить таблетки",
        540,
        Every(127),
        "пить таблетки",
    ),
    (
        "напоминай в 9 пить таблетки каждый день",
        540,
        Every(127),
        "пить таблетки",
    ),
    (
        "напомни позвонить врачу в 15:00 в следующий понедельник",
        900,
        Weekday(0, WhichWeek::Next),
        "позвонить врачу",
    ),
    (
        "напомни в пн в 9 сдать отчёт",
        540,
        plain_day(0),
        "сдать отчёт",
    ),
    (
        "напоминай каждый вечер в 9 пить таблетки",
        1260,
        Every(127),
        "пить таблетки",
    ),
    (
        "напомни по понедельникам и средам в 9 вынести мусор",
        540,
        Every(0b101),
        "вынести мусор",
    ),
    (
        "напомни каждую пятницу в 18:00 сдать отчёт",
        1080,
        Every(0b1_0000),
        "сдать отчёт",
    ),
    (
        "напоминай по будням в 8:30 выходить",
        510,
        Every(31),
        "выходить",
    ),
    (
        "поставь будильник на 7 утра каждый день",
        420,
        Every(127),
        "Будильник",
    ),
    (
        "поставь будильник на субботу на 8",
        480,
        plain_day(5),
        "Будильник",
    ),
    (
        "разбуди меня в субботу в 8",
        480,
        plain_day(5),
        "Пора вставать",
    ),
    (
        "поставь будильник на завтра на 7 утра",
        420,
        RemindDay::Tomorrow,
        "Будильник",
    ),
    (
        "поставь будильник на 8 утра принять таблетки",
        480,
        RemindDay::Nearest,
        "Будильник: принять таблетки",
    ),
    (
        "разбуди меня завтра в 7, чтобы успеть на поезд",
        420,
        RemindDay::Tomorrow,
        "Будильник: успеть на поезд",
    ),
];

#[test]
fn an_alarm_in_some_minutes_keeps_its_words() {
    let pie = ActionKind::Remind {
        after_secs: 1200,
        text: t("Будильник: вынуть пирог"),
    };
    let said = "поставь будильник через 20 минут вынуть пирог";
    assert_eq!(kind(said), Some(pie));
    // Каждый ли это будний день, код не решает.
    assert_eq!(kind("поставь будильник на 8 в будни"), None);
}

#[test]
fn reminders_on_a_named_day() {
    for &(said, minute, day, text) in NAMED_DAYS {
        let want = ActionKind::RemindAt {
            minute,
            either_half: false,
            day,
            text: t(text),
        };
        assert_eq!(kind(said), Some(want), "{said}");
    }
    // День внутри слов о деле ничего не переносит.
    for (said, day) in [
        ("напомни в 15:00, что в пятницу экзамен", RemindDay::Nearest),
        ("напомни в 9 поздравить маму с 8 марта", RemindDay::Nearest),
        (
            "напомни завтра в 9 сдать отчёт в пятницу",
            RemindDay::Tomorrow,
        ),
        (
            "напомни в 15:00 купить билеты на субботу",
            RemindDay::Nearest,
        ),
        ("напомни в 9 сдать отчёт в пятницу", RemindDay::Nearest),
        (
            "напомни в 9 купить хлеб и в аптеке взять бинт",
            RemindDay::Nearest,
        ),
        (
            "напомни в 10 сказать Лене, что врач в 18:00",
            RemindDay::Nearest,
        ),
        (
            "напомни в 10 позвонить Лене, у неё 5 мая день рождения",
            RemindDay::Nearest,
        ),
        (
            "напомни в 15:00 поздравить первого клиента",
            RemindDay::Nearest,
        ),
    ] {
        let got = kind(said);
        assert!(
            matches!(got, Some(ActionKind::RemindAt { day: d, .. }) if d == day),
            "{said}: {got:?}"
        );
    }
    // Неясно, на когда: код не угадывает.
    for said in [
        "напомни каждые два часа пить воду",
        "поставь будильник на 7 утра на всю неделю",
        "напомни завтра в 9 и в пятницу в 9 позвонить",
        "напомни в пятницу позвонить врачу",
        "напомни каждый месяц 5 числа в 10 платить",
        "напоминай каждый день кроме воскресенья в 9 вставать",
        "напомни в понедельник и среду в 9 вынести мусор",
        "напомни в пятницу в 9 и в субботу в 10 выпить воду",
        "напомни завтра в восемь утра взять зарядку и в шесть вечера позвонить маме",
        "напомни через час выключить духовку, а через два часа позвонить маме",
        "напомни завтра в 9 полить цветы в 18 позвонить маме",
        "напомни через час выключить духовку через два часа позвонить маме",
        "напомни в пятницу в 9 сдать отчёт и в 18:00 забрать посылку",
    ] {
        assert_eq!(kind(said), None, "{said}");
    }
}

#[test]
fn restore_from_bin_and_create_folder_phrases() {
    let restore = |q: &str| Some(ActionKind::RestoreFile { query: t(q) });
    assert_eq!(kind("верни файл отчёт из корзины"), restore("отчёт"));
    assert_eq!(kind("восстанови отчёт из корзины"), restore("отчёт"));
    assert_eq!(
        kind("верни из корзины отчёт за май"),
        restore("отчёт за май")
    );
    // Без Корзины это не про неё.
    assert!(!matches!(
        kind("верни файл отчёт"),
        Some(ActionKind::RestoreFile { .. })
    ));
    assert_eq!(kind("верни как было"), Some(ActionKind::UndoLast));
    let mk = |n: &str, p: &str| {
        Some(ActionKind::CreateFolder {
            name: t(n),
            parent: t(p),
        })
    };
    assert_eq!(kind("создай папку проекты"), mk("проекты", ""));
    assert_eq!(
        kind("создай папку проекты на рабочем столе"),
        mk("проекты", "рабочем столе")
    );
    assert_eq!(
        kind("создай папку мои фото в документах"),
        mk("мои фото", "документах")
    );
    // Имя кончилось, а просьба нет: одна папка с таким длинным именем не нужна никому.
    for more in [
        "создай папку налоги а в ней папки за этот и прошлый год",
        "создай папку отпуск и положи туда список",
        "напиши формулу сколько заработаем если всё продать",
    ] {
        assert!(kind(more).is_none(), "{more}");
    }
    // Вкладка - не папка.
    assert!(!matches!(
        kind("создай вкладку"),
        Some(ActionKind::CreateFolder { .. })
    ));
}

#[test]
#[allow(clippy::too_many_lines)]
fn draw_phrases_reach_the_parser() {
    let draw = |app: Option<&str>, topic: &str| {
        Some(ActionKind::Draw {
            app: app.and_then(alfred_domain::AppId::new),
            by_hand: false,
            topic: t(topic),
        })
    };
    assert_eq!(
        kind("нарисуй в пейнте красивый закат"),
        draw(Some("paint"), "красивый закат")
    );
    assert_eq!(
        kind("Альфред, нарисуй что-нибудь красивое"),
        draw(None, "что-нибудь красивое")
    );
    assert_eq!(
        kind("сделай инфографику про сон в фигме"),
        draw(Some("figma"), "инфографику про сон")
    );
    for (said, app, topic) in [
        (
            "сделай в PowerPoint презентацию про сон",
            "powerpoint",
            "презентацию про сон",
        ),
        (
            "сделай новую презентацию про сон",
            "powerpoint",
            "новую презентацию про сон",
        ),
        (
            "сделай в ворде отчёт о продажах",
            "word",
            "отчёт о продажах",
        ),
        (
            "сделай в Excel таблицу расходов",
            "excel",
            "таблицу расходов",
        ),
        (
            "сделай диаграмму в экселе по расходам",
            "excel",
            "диаграмму по расходам",
        ),
        (
            "Сделай в Экселе бюджет на месяц: доходы, расходы и остаток с формулами",
            "excel",
            "бюджет на месяц: доходы, расходы и остаток с формулами",
        ),
    ] {
        assert_eq!(kind(said), draw(Some(app), topic), "{said}");
    }
    // Таблица с темой и без названной программы: Excel без круга основного мозга.
    assert_eq!(
        kind("сделай таблицу бюджета на месяц"),
        draw(Some("excel"), "таблицу бюджета на месяц")
    );
    for said in [
        "сделай таблицу для семейного бюджета",
        "сделай новую таблицу моих расходов",
        "сделай таблицу продаж по месяцам",
    ] {
        assert!(
            matches!(kind(said), Some(ActionKind::Draw { app: Some(_), .. })),
            "{said}"
        );
    }
    // Правка готовой таблицы и то, что уже на экране: решает мозг.
    for said in [
        "сделай в экселе смету и отправь маше",
        "сделай таблицу шире",
        "сделай таблицу красивее",
        "сделай таблицу поменьше",
        "сделай таблицу синей",
        "сделай таблицу жирным шрифтом",
        "сделай таблицу по алфавиту",
        "сделай таблицу снова",
        "сделай таблицу в 1С",
        "сделай таблицу расходов в 1С",
        "сделай таблицу расходов пошире",
        "сделай таблицу большими буквами",
        "сделай таблицу для меня",
        "сделай таблицу для печати",
        "сделай таблицу синего цвета",
        "сделай таблицу меньшего размера",
        "сделай таблицу слегка синей",
        "сделай таблицу из этих данных",
        "сделай таблицу по этому окну",
    ] {
        assert!(
            !matches!(kind(said), Some(ActionKind::Draw { .. })),
            "{said}"
        );
    }
    assert!(!matches!(
        kind("сделай таблицу"),
        Some(ActionKind::Draw { .. })
    ));
    assert_eq!(
        kind("нарисуй кота в телеграме"),
        draw(Some("telegram"), "кота")
    );
    assert!(!matches!(
        kind("сделай громче"),
        Some(ActionKind::Draw { .. })
    ));
}

#[test]
fn close_site_means_its_tab_not_the_browser() {
    for s in ["закрой ютуб", "закрой вкладку ютуб", "закрой сайт ютуб"]
    {
        let Some(ActionKind::WebTab {
            op: WebTabOp::CloseSite(names),
        }) = kind(s)
        else {
            panic!("{s}: {:?}", kind(s));
        };
        assert!(names.as_str().contains("youtube"), "{s}");
    }
    assert!(matches!(
        kind("закрой хром"),
        Some(ActionKind::CloseApp { .. })
    ));
    assert!(!matches!(
        kind("не закрывай ютуб"),
        Some(ActionKind::WebTab { .. })
    ));
}

#[test]
fn waiting_requests_are_not_done_at_once() {
    use alfred_domain::{WaitOp, WaitPick, WaitThen, WaitUntil};
    let start = |text: &str| match kind(text) {
        Some(ActionKind::Wait { op }) => match *op {
            WaitOp::Start(plan) => plan,
            other => panic!("{text}: {other:?}"),
        },
        other => panic!("{text}: {other:?}"),
    };
    let tell = start("скажи, когда скачается файл");
    assert!(matches!(tell.until, WaitUntil::Downloaded { all: false }));
    assert!(tell.say.is_some() && tell.then.is_none());
    let install = start("когда закончится установка, открой программу");
    assert!(matches!(install.until, WaitUntil::Installed { .. }));
    assert_eq!(install.then, Some(WaitThen::OpenInstalled));
    let closed = start("сообщи, если закроется блокнот");
    assert!(matches!(closed.until, WaitUntil::Closed { .. }));
    // Условие в конце относится ко всему делу, а «и скажи, когда» только ко второй просьбе.
    let both = start("закрой блокнот и открой телеграм, когда закроется хром");
    assert_eq!(
        both.then,
        Some(WaitThen::Ask(t("закрой блокнот и открой телеграм")))
    );
    let mut p = Parser::default();
    let now = p.parse("открой блокнот и скажи, когда закроется хром");
    assert!(now.is_some_and(|now| {
        matches!(now.kind, ActionKind::OpenApp { .. })
            && now.tail == Some("скажи, когда закроется хром")
    }));
    // Выключение ставится на срок отдельной просьбой; после него делать уже нечего.
    for text in [
        "через час выключи компьютер",
        "выключи компьютер через час",
        "в одиннадцать вечера выключи компьютер",
        "когда скачается, выключи компьютер",
    ] {
        assert_eq!(
            start(text).then,
            Some(WaitThen::Power { restart: false }),
            "{text}"
        );
    }
    assert_eq!(kind("через час выключи компьютер и открой хром"), None);
    let abort = Some(ActionKind::System {
        op: alfred_domain::SystemOp::AbortShutdown,
    });
    assert_eq!(kind("не выключай компьютер"), abort);
    assert_eq!(kind("не выключай звук"), None);
    // Время в конце поиска это слова запроса; в начале оно срок.
    for text in [
        "найди в интернете матч сегодня в 21:00",
        "найди в интернете рецепт через час",
    ] {
        assert!(
            matches!(kind(text), Some(ActionKind::WebSearch { .. })),
            "{text}"
        );
    }
    let later = start("через час найди в интернете рецепт");
    assert!(matches!(later.until, WaitUntil::After { secs: 3600 }));
    let evening = start("открой телеграм в 9 вечера");
    assert!(matches!(evening.until, WaitUntil::At { minute: 1260, .. }));
    // Обновления нет в списке программ, его не дождаться.
    assert_eq!(kind("скажи, когда установится обновление windows"), None);
    // Неясное условие отдаётся мозгу, а не исполняется сразу.
    assert_eq!(kind("открой телеграм, когда я вернусь"), None);
    let op = |op| Some(ActionKind::Wait { op: Box::new(op) });
    assert_eq!(kind("чего ты ждёшь?"), op(WaitOp::List));
    assert_eq!(kind("не жди"), op(WaitOp::Cancel(WaitPick::Last)));
}

/// Дело с повтором и на день ставится, спрашивается и снимается словами, а сейчас не делается.
#[test]
fn a_deed_is_planned_listed_and_called_off_by_words() {
    use alfred_domain::{RemindDay, WaitOp, WaitPick, WaitPlan, WaitThen, WaitUntil, WhichWeek};
    let kind = |text: &str| Parser::default().parse(text).map(|p| p.kind);
    let op = |text: &str| match kind(text) {
        Some(ActionKind::Wait { op }) => *op,
        other => panic!("{text}: {other:?}"),
    };
    let every = |mask| RemindDay::Every(mask);
    let friday = RemindDay::Weekday(4, WhichWeek::Plain);
    for (text, minute, day, deed) in [
        (
            "каждый день в 8 открывай мне телеграм",
            480,
            every(0x7F),
            "открой телеграм",
        ),
        (
            "открывай телеграм каждое утро в 8",
            480,
            every(0x7F),
            "открой телеграм",
        ),
        (
            "по будням в 21:30 закрывай хром и открывай блокнот",
            1290,
            every(0x1F),
            "закрой хром и открой блокнот",
        ),
        (
            "в 9 вечера выключай компьютер по пятницам",
            1260,
            every(0b1_0000),
            "выключи компьютер",
        ),
        (
            "открой телеграм в пятницу в 9 утра",
            540,
            friday,
            "открой телеграм",
        ),
    ] {
        let plan = WaitPlan {
            until: WaitUntil::Day { minute, day },
            say: None,
            then: Some(WaitThen::Ask(t(deed))),
        };
        assert_eq!(op(text), WaitOp::Start(plan), "{text}");
    }
    // Часа нет, дело коду незнакомо или опасно: решает мозг, сразу не делается ничего.
    for text in [
        "открывай телеграм каждый день",
        "каждый день в 8 открывай мне абракадабру",
        "каждый день в 8 удаляй файл отчёт",
        "каждый день в 8 открывай телеграм и удаляй файл отчёт",
        // Без запятой это было одно дело со странным названием.
        "каждый день в 8 открывай телеграм, удаляй файл отчёт",
    ] {
        assert_eq!(kind(text), None, "{text}");
    }
    for text in [
        "что у меня по расписанию",
        "какие дела запланированы",
        "что у меня сегодня",
        "что у меня в расписании на завтра",
        "какие планы на завтра",
    ] {
        assert_eq!(op(text), WaitOp::Agenda, "{text}");
    }
    for (text, about, all) in [
        ("убери телеграм из расписания", "телеграм", false),
        ("отмени всё расписание", "", true),
        ("отмени дело в 8", "в 8", false),
        ("сними с расписания дело в 8", "в 8", false),
        ("больше не открывай телеграм", "телеграм", false),
        ("не открывай мне телеграм по утрам", "телеграм", false),
        ("хватит запускать хром каждый день в 8", "хром в 8", false),
    ] {
        let pick = WaitPick::Planned {
            about: t(about),
            all,
        };
        assert_eq!(op(text), WaitOp::Cancel(pick), "{text}");
    }
    for text in [
        "удали расписание уроков",
        "не открывай телеграм",
        "хватит искать",
    ] {
        let planned = matches!(kind(text), Some(ActionKind::Wait { .. }));
        assert!(!planned, "{text}");
    }
}

#[test]
fn a_new_program_is_asked_for_by_its_real_name() {
    let mut p = Parser::default();
    let mut name = |text: &str| match p.parse(text).map(|p| p.kind) {
        Some(ActionKind::FindPackage { name }) => Some(name.as_str().to_owned()),
        _ => None,
    };
    assert_eq!(name("установи OBS Studio").as_deref(), Some("OBS Studio"));
    assert_eq!(
        name("Альфред, скачай мне программу 7-Zip, пожалуйста").as_deref(),
        Some("7-Zip")
    );
    // Имя переведёт мозг, а это и вовсе не программы.
    for other in [
        "установи дота два",
        "установи громкость на 30",
        "поставь таймер на 5 минут",
        "скачай video",
        "не устанавливай OBS Studio",
        "установи OBS Studio завтра",
    ] {
        assert_eq!(name(other), None, "{other}");
    }
}

#[test]
fn a_program_is_removed_only_when_a_program_is_named() {
    let mut p = Parser::default();
    let mut name = |text: &str| match p.parse(text).map(|p| p.kind) {
        Some(ActionKind::FindInstalled { name }) => Some(name.as_str().to_owned()),
        _ => None,
    };
    for (said, asked) in [
        ("удали программу OBS Studio", "OBS Studio"),
        (
            "Альфред, снеси игру Left 4 Dead 2 полностью с компьютера",
            "Left 4 Dead 2",
        ),
        ("деинсталлируй 7-Zip", "7-Zip"),
    ] {
        assert_eq!(name(said).as_deref(), Some(asked), "{said}");
    }
    assert!(name("удали телеграм с компьютера").is_some());
    // Файл, часть программы, несколько сразу и незнакомое имя: не сюда.
    for other in [
        "удали телеграм",
        "удали отчёт с компьютера",
        "удали report с компьютера",
        "удали программу тренировок",
        "удали приложение к письму",
        "удали программу VLC и OBS",
        "не удаляй программу VLC",
        "удали программу VLC завтра",
    ] {
        assert_eq!(name(other), None, "{other}");
    }
}

/// Хозяин мог разрешить удалять без вопроса, но в срок его рядом нет: такое не исполняется вовсе.
#[test]
fn what_cannot_be_undone_never_runs_alone() {
    let mut parser = Parser::default();
    for (deed, alone) in [
        ("открой блокнот", true),
        ("очисти корзину", false),
        ("открой блокнот и очисти корзину", false),
        ("выключи компьютер", false),
    ] {
        assert_eq!(parser.may_run_alone(deed), alone, "{deed}");
    }
}

/// Что в папке и что скачано, понимает код: ответ называет файлы. Вопрос с добавкой решает мозг.
#[test]
fn what_is_in_a_folder_is_a_question_and_not_a_place_to_open() {
    use alfred_domain::{FolderAsk, Period};
    let today = Period::Today;
    for (said, folder, period) in [
        ("что я скачал сегодня", "downloads", today),
        (
            "Альфред, какие файлы я скачал вчера",
            "downloads",
            Period::Yesterday,
        ),
        ("что скачалось за три дня", "downloads", Period::LastDays(3)),
        ("что нового в загрузках", "downloads", today),
        ("что сегодня в загрузках", "downloads", today),
        ("что в загрузках", "downloads", Period::Ever),
        (
            "скажи, что лежит в папке загрузки",
            "downloads",
            Period::Ever,
        ),
        ("сколько файлов на рабочем столе", "desktop", Period::Ever),
        ("какие файлы у меня в документах", "documents", Period::Ever),
    ] {
        let ask = FolderAsk::Fresh(period);
        let folder = t(folder);
        assert_eq!(
            kind(said),
            Some(ActionKind::AskFolder { folder, ask }),
            "{said}"
        );
    }
    for said in [
        "что мне скачать",
        "что на рабочем столе сегодня",
        "что я скачал последним",
        "что я скачал сегодня и какой из них самый большой",
        "что в загрузках от вани",
        "сколько весят загрузки",
        "что на картинках",
    ] {
        let got = kind(said);
        assert!(
            !matches!(got, Some(ActionKind::AskFolder { .. })),
            "{said}: {got:?}"
        );
    }
}

/// Файл кладут в папку. В файл кладут написанное: это не копирование файла.
#[test]
fn text_put_into_a_file_is_not_a_copied_file() {
    for said in [
        "скопируй второй абзац со страницы в файл история",
        "скопируй заголовок статьи в заметки",
        "скопируй цену в блокнот",
        "перенеси этот список в файл покупки",
        "скопируй выделенное на рабочий стол",
        // Папки бывают и в почте, а «отчёт» мог быть письмом.
        "скопируй отчёт в папку проекты",
        "сохрани это в файл",
        "сделай таблицу из этого",
    ] {
        assert_eq!(kind(said), None, "{said}");
    }
    for said in [
        "скопируй файл отчёт в документы",
        "скопируй файл отчёт в папку проекты",
        "перенеси документ договор на рабочий стол",
        "скопируй файл первая строка в загрузки",
    ] {
        assert!(kind(said).is_some(), "{said}");
    }
}

/// Глагол в неопределённой форме продолжает слова хозяина, а новую просьбу начинает повелительный.
/// Раньше напоминание «полить цветы и закрыть теплицу» теряло теплицу: её принимали за вторую просьбу.
#[test]
fn a_list_of_deeds_is_not_cut_in_two() {
    let whole = |said: &str| {
        let mut p = Parser::default();
        let p = p.parse(said).map(|p| (p.kind, p.tail));
        match p {
            Some((
                ActionKind::Remind { text, .. }
                | ActionKind::RemindAt { text, .. }
                | ActionKind::Remember { text }
                | ActionKind::WebSearch { query: text, .. },
                tail,
            )) => Some((text.as_str().to_owned(), tail.map(str::to_owned))),
            _ => None,
        }
    };
    for (said, text, tail) in [
        (
            "напомни завтра в девять полить цветы и закрыть теплицу",
            "полить цветы и закрыть теплицу",
            None,
        ),
        (
            "напомни в шесть вечера включить стиралку и потом выключить её",
            "включить стиралку и потом выключить её",
            None,
        ),
        (
            "напомни через час позвонить Лене и сказать про билеты",
            "позвонить Лене и сказать про билеты",
            None,
        ),
        (
            "запомни, что надо купить лампочку и найти отвёртку",
            "надо купить лампочку и найти отвёртку",
            None,
        ),
        (
            "найди в интернете как разобрать кран и закрыть воду",
            "как разобрать кран и закрыть воду",
            None,
        ),
        // А это уже просьба к Альфреду.
        (
            "напомни завтра в девять полить цветы и закрой калькулятор",
            "полить цветы",
            Some("закрой калькулятор"),
        ),
        (
            "напомни завтра в девять полить цветы и запусти калькулятор",
            "полить цветы",
            Some("запусти калькулятор"),
        ),
    ] {
        let want = Some((text.to_owned(), tail.map(str::to_owned)));
        assert_eq!(whole(said), want, "{said}");
    }
}

/// Живая проба 24.12: «перенеси напоминание …» код принял за перенос файла, и просьба кончилась
/// отказом. Код берёт фразу, только если уверен в каждой её части.
#[test]
fn a_phrase_the_code_is_not_sure_of_goes_to_the_brain_whole() {
    for said in [
        // Не файл или не папка.
        "перенеси напоминание про фильтр на завтра на семь вечера, а про лампочку убери",
        "перенеси встречу на пятницу",
        "перемести курсор в конец строки",
        "скопируй ссылку в чат",
        "скопируй сумму в итог",
        "переименуй слой в фон",
        "переименуй контакт в папа",
        // Вторая просьба внутри первой.
        "поставь будильник на семь утра, а старое напоминание про собрание убери",
        "разбуди меня в шесть, а будильник на семь убери",
        "напомни в пять купить хлеб и отправь фото маме",
        "убери напоминание про хлеб, а про молоко оставь",
        "удали файл черновик и почисти корзину",
        "загугли погоду в казани и скажи брать ли шапку",
        "поставь галочку согласен, а рассылку убери",
        "открой файл отчёт только не новый",
        // Глагола нет ни в одном списке, но после «и» стоит просьба и о чём она.
        "переключись на вкладку с почтой и обнови её",
        "напомни через час выключить духовку и глянь почту",
        "нажми сохранить и дождись пока закроется",
        "запомни что ключи у соседа и глянь почту",
        "забудь про кота и глянь что ты ещё помнишь",
        // Просьба стоит за связкой не сразу или вовсе без неё: слух не всегда ставит знак.
        "напомни в субботу в семь утра взять луковицы и прямо сейчас закрой вкладку",
        "напомни завтра в девять полить цветы, закрой калькулятор",
        "запомни что ключи у соседа и прямо сейчас закрой эту вкладку",
        // Закрытое не вернуть, а остальное о том же окне.
        "закрой хром, а вкладки запомни",
        "закрой ворд и сохрани",
        "закрой телеграм и скажи кто мне писал",
        // Записать просят не в память, а выбрать по таким словам рука не умеет.
        "запиши мне на листок: купить лампочки",
        "запиши меня к врачу на среду",
        "запомни этот сайт",
        "удали самый старый файл в загрузках",
        "найди в полке самый большой файл",
        "удали самый большой файл в полке",
        "найди самую большую папку в загрузках и скажи сколько она весит",
    ] {
        assert_eq!(kind(said), None, "{said}");
    }
    // Простое остаётся мгновенным.
    for (said, tail) in [
        ("переименуй файл отчёт в план", None),
        ("создай папку ножи и вилки", None),
        ("запомни, что ключи у соседа, а паспорт в столе", None),
        ("напомни завтра в девять купить хлеб и молоко", None),
        ("напомни в пять часов взять ключи и очки", None),
        ("закрой хром и найди погоду", Some("найди погоду")),
    ] {
        let mut p = Parser::default();
        let taken = p.parse(said).map(|p| p.tail);
        assert_eq!(taken, Some(tail), "{said}");
    }
    let mut p = Parser::default();
    let r = p.parse("найди на диске файл список гостей и пришли мне путь к нему голосом");
    let r = r.map(|r| (r.kind, r.tail));
    let query = t("список гостей");
    let tail = Some("пришли мне путь к нему голосом");
    assert_eq!(r, Some((ActionKind::FindFile { query }, tail)));
}
