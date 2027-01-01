//! Программы из индекса установленных: «открой фотошоп», «закрой дискорд».

use alfred_domain::{ActionKind, AppId};

use crate::{AppCatalog, AppListing, Parser};

fn id(n: &str) -> AppId {
    AppId::new(n).unwrap_or_else(|| unreachable!("имя верное"))
}

fn listing(slug: &str, display: &str, words: &[&str]) -> AppListing {
    (
        id(slug),
        display.into(),
        words.iter().map(|w| (*w).into()).collect(),
        false,
    )
}

fn parser() -> Parser {
    let mut p = Parser::default();
    p.extend([
        listing(
            "adobe-photoshop-2026",
            "Adobe Photoshop 2026",
            &["Adobe Photoshop 2026", "Photoshop"],
        ),
        listing("discord", "Discord", &["Discord"]),
        // Слово «хром» занято встроенным Chrome: встроенное сильнее.
        listing(
            "google-chrome",
            "Google Chrome",
            &["Google Chrome", "chrome"],
        ),
    ]);
    p
}

fn kind(p: &mut Parser, text: &str) -> Option<ActionKind> {
    p.parse(text).map(|x| x.kind)
}

#[test]
fn opens_extended_app_by_ear() {
    let mut p = parser();
    assert_eq!(
        kind(&mut p, "открой фотошоп"),
        Some(ActionKind::OpenApp {
            app: id("adobe-photoshop-2026")
        })
    );
    assert_eq!(
        kind(&mut p, "Альфред, запусти photoshop"),
        Some(ActionKind::OpenApp {
            app: id("adobe-photoshop-2026")
        })
    );
}

#[test]
fn closes_extended_app() {
    let mut p = parser();
    assert_eq!(
        kind(&mut p, "закрой дискорд"),
        Some(ActionKind::CloseApp { app: id("discord") })
    );
}

#[test]
fn builtin_wins_over_index() {
    let mut p = parser();
    assert_eq!(
        kind(&mut p, "открой блокнот"),
        Some(ActionKind::OpenApp { app: id("notepad") })
    );
    assert_eq!(
        kind(&mut p, "открой chrome"),
        Some(ActionKind::OpenApp { app: id("chrome") })
    );
    // Полное название расширения всё равно работает.
    assert_eq!(
        kind(&mut p, "открой google chrome"),
        Some(ActionKind::OpenApp { app: id("chrome") })
    );
}

#[test]
fn display_names_come_from_catalog() {
    let p = parser();
    let c = p.catalog();
    assert_eq!(c.display(&id("notepad")), Some("Блокнот"));
    assert_eq!(c.display(&id("chrome")), Some("Chrome"));
    assert_eq!(
        c.display(&id("adobe-photoshop-2026")),
        Some("Adobe Photoshop 2026")
    );
    assert_eq!(c.display(&id("nope")), None);
}

#[test]
fn two_similar_names_go_to_the_brain() {
    let mut p = Parser::default();
    p.extend([
        listing(
            "photoshop-2025",
            "Adobe Photoshop 2025",
            &["Adobe Photoshop 2025", "Photoshop"],
        ),
        listing(
            "photoshop-2026",
            "Adobe Photoshop 2026",
            &["Adobe Photoshop 2026", "Photoshop"],
        ),
    ]);
    assert_eq!(kind(&mut p, "открой фотошоп"), None);
    assert_eq!(kind(&mut p, "открой photoshop"), None);
    // Точное полное название по-прежнему однозначно.
    assert_eq!(
        kind(&mut p, "открой adobe photoshop 2026"),
        Some(ActionKind::OpenApp {
            app: id("photoshop-2026")
        })
    );
}

/// «Клод код» и «яндекс диск» это программы, а не страницы «код» и «диск» на сайтах с тем же именем.
#[test]
fn installed_name_is_not_a_page_of_a_site() {
    let mut p = Parser::default();
    p.extend([
        listing("claude-code", "Claude Code", &["Claude Code"]),
        listing("yandex-disk", "Яндекс Диск", &["Яндекс Диск"]),
        listing("github-desktop", "GitHub Desktop", &["GitHub Desktop"]),
    ]);
    for (said, app) in [
        ("открой клод код", "claude-code"),
        ("открой яндекс диск", "yandex-disk"),
        ("открой яндекс диск на втором экране", "yandex-disk"),
    ] {
        let app = id(app);
        assert_eq!(
            kind(&mut p, said),
            Some(ActionKind::OpenApp { app }),
            "{said}"
        );
    }
    assert!(matches!(
        kind(&mut p, "открой гитхаб альфред"),
        Some(ActionKind::OpenResult { .. })
    ));
}

#[test]
fn extend_replaces_previous_extension() {
    let mut p = parser();
    p.extend([listing("zed", "Zed", &["Zed"])]);
    assert_eq!(kind(&mut p, "закрой дискорд"), None);
    assert_eq!(
        kind(&mut p, "открой zed"),
        Some(ActionKind::OpenApp { app: id("zed") })
    );
    assert_eq!(p.catalog().extension_len(), 1);
}

#[test]
fn a_program_with_a_split_name_is_nearer_than_its_site() {
    let mut p = parser();
    p.extend([listing("gpt", "ChatGPT", &["ChatGPT"])]);
    for said in ["открой чат гпт", "открой чат джи пи ти", "открой чатгпт"]
    {
        assert_eq!(
            kind(&mut p, said),
            Some(ActionKind::OpenApp { app: id("gpt") }),
            "{said}"
        );
    }
}

#[test]
fn duplicate_ids_and_builtin_ids_are_skipped() {
    let mut c = AppCatalog::builtin();
    c.extend([
        listing("notepad", "Другой блокнот", &["вражеский"]),
        listing("zed", "Zed", &["Zed"]),
        listing("zed", "Zed 2", &["Zed Two"]),
    ]);
    assert_eq!(c.extension_len(), 1);
    assert_eq!(c.resolve("вражеский"), None);
    assert_eq!(c.display(&id("zed")), Some("Zed"));
}

#[test]
fn builtin_add_after_extend_keeps_indices_right() {
    let mut p = parser();
    p.add(id("tree"), &["ёлка"]);
    assert_eq!(
        kind(&mut p, "закрой дискорд"),
        Some(ActionKind::CloseApp { app: id("discord") })
    );
    assert_eq!(
        kind(&mut p, "открой ёлка"),
        Some(ActionKind::OpenApp { app: id("tree") })
    );
}

mod pack_commands {
    use alfred_domain::{ActionKind, AppCmd, Target};

    use crate::Parser;

    #[allow(clippy::unnecessary_wraps)]
    fn cmd(app: Option<&str>, id: &str, arg: Option<&str>) -> Option<ActionKind> {
        Some(ActionKind::AppCommand {
            cmd: Box::new(AppCmd {
                app: app.map(Into::into),
                command: id.into(),
                arg: arg.map(Target::new),
                risk: alfred_domain::Reversibility::default(),
            }),
        })
    }

    fn kind(text: &str) -> Option<ActionKind> {
        Parser::default().parse(text).map(|p| p.kind)
    }

    #[test]
    fn phrases_become_pack_commands() {
        assert_eq!(
            kind("в vs code открой терминал"),
            cmd(Some("vscode"), "toggle_terminal", None)
        );
        assert_eq!(
            kind("в премьере разрежь здесь"),
            cmd(Some("premiere"), "cut_here", None)
        );
        assert_eq!(kind("сохрани"), cmd(None, "save", None));
        assert_eq!(
            kind("Альфред, перейди на строку 120"),
            cmd(None, "go_line", Some("120"))
        );
    }

    #[test]
    fn app_opening_and_foreign_phrases_are_untouched() {
        assert!(matches!(
            kind("открой блокнот"),
            Some(ActionKind::OpenApp { .. })
        ));
        assert!(matches!(
            kind("закрой хром"),
            Some(ActionKind::CloseApp { .. })
        ));
        assert_eq!(kind("как дела"), None);
        assert_eq!(kind("перейди на строку десять"), None);
    }

    #[test]
    fn parsing_a_pack_phrase_is_fast() {
        let mut p = Parser::default();
        let t = std::time::Instant::now();
        for _ in 0..1000 {
            assert!(p.parse("в vs code перейди на строку 120").is_some());
        }
        // Отладочная сборка на занятой машине: ловится разбор, ставший медленнее в разы.
        assert!(
            t.elapsed() < std::time::Duration::from_secs(4),
            "{:?}",
            t.elapsed()
        );
    }
}

/// Одна и та же программа, названная живыми словами. Чужие слова после тех же глаголов
/// программой не становятся.
#[test]
fn a_program_is_shown_hidden_and_entered_by_loose_words() {
    let mut p = parser();
    p.extend([
        listing("discord", "Discord", &["Discord"]),
        listing("whatsapp", "WhatsApp", &["WhatsApp"]),
        listing("yandex", "Yandex", &["Yandex"]),
        listing("acme-qvc", "Acme QVC", &["Acme QVC"]),
        listing("microsoft-word", "Microsoft Word", &["Microsoft Word"]),
    ]);
    let focus = |n: &str| Some(ActionKind::FocusApp { app: id(n) });
    let open = |n: &str| Some(ActionKind::OpenApp { app: id(n) });
    let hide = |n: &str| Some(ActionKind::MinimizeApp { app: id(n) });
    for (said, want) in [
        ("выведи дискорд на передний план", focus("discord")),
        ("выведи вперёд дискорд", focus("discord")),
        ("верни дискорд", focus("discord")),
        ("достань дискорд из трея", focus("discord")),
        ("вернись в дискорд", focus("discord")),
        ("дискорд на передний план", focus("discord")),
        ("покажи мне дискорд", focus("discord")),
        ("переключись на дискорд лаунчер", focus("discord")),
        ("спрячь дискорд", hide("discord")),
        ("открой мне дискорд", open("discord")),
        ("давай в дискорд", open("discord")),
        // Установленная программа ближе сайта той же службы, но сайт по просьбе остаётся.
        ("открой вацап", open("whatsapp")),
        ("зайди в ватсап", open("whatsapp")),
        ("открой акме кью ви си", open("acme-qvc")),
        ("открой ворд майкрософт", open("microsoft-word")),
    ] {
        assert_eq!(kind(&mut p, said), want, "{said}");
    }
    for said in [
        "открой сайт ватсап",
        "открой ватсап в браузере",
        "открой ютуб",
    ] {
        let got = kind(&mut p, said);
        assert!(
            matches!(got, Some(ActionKind::OpenSite { .. })),
            "{said}: {got:?}"
        );
    }
    // «Закрой» о своей программе, а о вкладке по слову «вкладка», когда программы нет или когда
    // программа сама браузер.
    let close = Some(ActionKind::CloseApp {
        app: id("whatsapp"),
    });
    assert_eq!(kind(&mut p, "закрой ватсап"), close);
    for said in [
        "закрой вкладку ватсап",
        "закрой сайт ватсап",
        "закрой ютуб",
        "закрой яндекс",
    ] {
        let got = kind(&mut p, said);
        assert!(
            matches!(got, Some(ActionKind::WebTab { .. })),
            "{said}: {got:?}"
        );
    }
    for said in [
        "верни звук",
        "подними громкость",
        "спрячь подарок",
        "давай дискорд",
        "вперёд",
    ] {
        let got = kind(&mut p, said);
        let window = matches!(
            got,
            Some(
                ActionKind::OpenApp { .. }
                    | ActionKind::FocusApp { .. }
                    | ActionKind::MinimizeApp { .. }
            )
        );
        assert!(!window, "{said}: {got:?}");
    }
}

/// Отчёт о переписке ставится только на названные хозяином программы, а «сейчас» идёт мозгу.
#[test]
fn a_chat_report_is_planned_for_the_named_messengers() {
    use alfred_domain::{RemindDay, Target, WaitOp, WaitThen, WaitUntil};
    let mut p = parser();
    p.extend([listing("whatsapp", "WhatsApp", &["WhatsApp"])]);
    let all = RemindDay::Every(RemindDay::ALL);
    let work = RemindDay::Every(RemindDay::WORKDAYS);
    for (said, minute, day, chats) in [
        (
            "каждое утро в 8 расскажи, что мне написали в телеграме и ватсапе",
            480,
            all,
            "Телеграм и WhatsApp",
        ),
        (
            "по будням в 9:30 рассказывай мне, что мне написали в ватсапе, кто писал и что важно",
            570,
            work,
            "WhatsApp",
        ),
        (
            "Альфред, присылай мне утренний отчёт по телеграму",
            480,
            all,
            "Телеграм",
        ),
        (
            "каждое утро рассказывай, что мне написали в телеграм",
            480,
            all,
            "Телеграм",
        ),
        // Программ не назвал или одной из них нет: спросить, а не выбрать за него.
        ("каждое утро в 8 расскажи, что мне написали", 480, all, ""),
        ("каждый день в 8 делай отчёт по мессенджерам", 480, all, ""),
        (
            "каждое утро в 8 расскажи, что мне написали в телеграме и абракадабре",
            480,
            all,
            "",
        ),
    ] {
        let Some(ActionKind::Wait { op }) = kind(&mut p, said) else {
            panic!("{said}: {:?}", kind(&mut p, said));
        };
        let WaitOp::Start(plan) = *op else {
            panic!("{said}")
        };
        assert_eq!(plan.until, WaitUntil::Day { minute, day }, "{said}");
        let want = WaitThen::ChatReport(Target::new(chats));
        assert_eq!(plan.then, Some(want), "{said}");
    }
    let mut now = |said: &str| {
        let chats = p.report_now(said)?;
        assert_eq!(kind(&mut p, said), None, "{said}");
        Some(chats.into_iter().map(|(_, app)| app).collect::<Vec<_>>())
    };
    let both = Some(vec![id("telegram"), id("whatsapp")]);
    assert_eq!(now(&crate::report_wish("Телеграм и WhatsApp")), both);
    assert_eq!(now("сделай утренний отчёт по телеграму и ватсапу"), both);
    for said in [
        "что мне написали в телеграме",
        "напиши отчёт о продажах",
        "открой отчёт в телеграме",
        "сделай отчёт по мессенджерам",
    ] {
        assert_eq!(p.report_now(said), None, "{said}");
    }
    // Имя из каталога, которое в срок не прочтётся, заменяют слова хозяина.
    p.extend([listing(
        "msteams",
        "Microsoft Teams (work or school)",
        &["Teams"],
    )]);
    let said = "каждое утро в 8 расскажи, что мне написали в teams";
    let Some(ActionKind::Wait { op }) = kind(&mut p, said) else {
        panic!("{said}")
    };
    let WaitOp::Start(plan) = *op else {
        panic!("{said}")
    };
    assert_eq!(plan.then, Some(WaitThen::ChatReport(Target::new("teams"))));
    // Программы уже нет: просьба из расписания обычным делом не становится.
    let gone = p.report_now(&crate::report_wish("Абракадабра"));
    assert_eq!(gone, Some(Vec::new()));
    // Другие дела и напоминания остались собой.
    for said in [
        "каждый день в 8 напоминай сдать отчёт",
        "напомни завтра в 9 отправить отчёт в телеграме",
        "каждый день в 8 открывай мне телеграм",
        "каждое утро в 8 делай утренний отчёт в хроме",
    ] {
        let got = format!("{:?}", kind(&mut p, said));
        assert!(!got.contains("ChatReport"), "{said}: {got}");
    }
}

/// Отказ от отчёта: от этого раза, насовсем или вовсе не о нём.
#[test]
fn a_chat_report_can_be_refused() {
    let mut p = parser();
    for (said, for_good, chats) in [
        ("не надо отчёт", false, &[][..]),
        ("не надо отчёт по телеграму", false, &["Телеграм"]),
        ("больше не присылай мне отчёт", true, &[]),
        ("убери отчёт из расписания", true, &[]),
        ("отмени утренний отчёт", true, &[]),
        ("убери телеграм из расписания", true, &["Телеграм"]),
    ] {
        let Some(off) = p.report_off(said) else {
            panic!("{said}")
        };
        assert_eq!(off.for_good, for_good, "{said}");
        let named: Vec<&str> = off.chats.iter().map(|c| &**c).collect();
        assert_eq!(named, chats, "{said}");
        let got = format!("{:?}", kind(&mut p, said));
        assert!(got.contains("Planned"), "{said}: {got}");
    }
    // Отказ от одного дня расписание не трогает.
    for said in [
        "Альфред, не надо сегодня утренний отчёт",
        "отмени сегодня утренний отчёт",
    ] {
        let Some(off) = p.report_off(said) else {
            panic!("{said}")
        };
        assert!(off.today && !off.for_good, "{said}");
        assert_eq!(kind(&mut p, said), None, "{said}");
    }
    // Имя то же, что ушло в расписание.
    p.extend([listing(
        "msteams",
        "Microsoft Teams (work or school)",
        &["Teams"],
    )]);
    let off = p.report_off("не надо отчёт по Teams").map(|off| off.chats);
    assert_eq!(off, Some(vec!["teams".into()]));
    for said in [
        "не надо отчёт о продажах",
        "удали отчёт",
        "убери отчёт",
        "сделай утренний отчёт по телеграму",
        "не надо",
    ] {
        assert_eq!(p.report_off(said), None, "{said}");
    }
}
