#![allow(clippy::unwrap_used)]
use super::*;
use alfred_domain::{EachRule, NewFile, ValueSpec};
use alfred_exec::{FileFound, NamedDay};

fn deed(kind: &ActionKind) -> Deed {
    let programs = Programs {
        name: |app| (app.as_str() == "notepad").then(|| "Блокнот".into()),
        icon: |_| Some(r"C:\Пуск\Блокнот.lnk".into()),
    };
    Deed::of(kind, programs)
}

#[test]
fn a_deed_carries_real_names_and_what_the_hands_have_learnt() {
    let mut rename = deed(&ActionKind::RenameFile {
        query: Target::new(r"C:\Учёба\отчёт.docx"),
        new_name: Target::new("итог"),
    });
    rename.learn(&Detail::File("итог.docx".into()));
    assert_eq!(
        rename.line("done"),
        r#"{"state":"done","what":"rename","names":["отчёт.docx","итог.docx"],"big":""}"#
    );
    let mut look = deed(&ActionKind::FindFile {
        query: Target::new("отчёт"),
    });
    assert_eq!(look, Deed::named("look", Some("отчёт")));
    look.learn(&Detail::Found(FileFound {
        total: 7,
        names: vec!["отчёт.docx".into()],
        ..FileFound::default()
    }));
    assert_eq!(look, Deed::named("look", Some("отчёт.docx")).sized("7"));
    let mut remind = deed(&ActionKind::RemindAt {
        minute: 545,
        either_half: true,
        day: alfred_domain::RemindDay::Nearest,
        text: Target::new("позвонить маме"),
    });
    assert_eq!(remind, Deed::new("remind").sized("9:05"));
    remind.learn(&Detail::Reminded(Reminded {
        minute: 1265,
        tomorrow: false,
        named: None,
    }));
    assert_eq!(
        remind,
        Deed::named("remind", Some("сегодня")).sized("21:05")
    );
    let on = |ahead, every| {
        let named = NamedDay {
            date: alfred_domain::Day {
                year: 2027,
                month: 1,
                day: 7,
            },
            ahead,
            other_year: true,
            every,
        };
        day(&Reminded {
            minute: 1080,
            tomorrow: false,
            named: Some(named),
        })
    };
    let days = [on(1, 0), on(13, 0), on(378, 0), on(3, RemindDay::WORKDAYS)];
    let days = days.each_ref().map(|day| &**day);
    assert_eq!(days, ["завтра", "7 января", "7 января 2027", "по будням"]);
    let mut front = deed(&ActionKind::FrontWindow {
        op: FrontOp::OtherScreen,
    });
    front.rides(Some(Carried {
        id: 66308,
        from: [-7, 0, 800, 600],
        to: [1920, 0, 2727, 600],
    }));
    assert_eq!(
        front.line("do"),
        r#"{"state":"do","what":"screen","names":[],"big":"","window":{"id":66308,"from":[-7, 0, 800, 600],"to":[1920, 0, 2727, 600]}}"#
    );
    assert!(!front.line("done").contains("window"));
    let app = AppId::new("notepad").unwrap();
    let open = deed(&ActionKind::OpenApp { app });
    assert_eq!(
        open.line("do"),
        r#"{"state":"do","what":"app","names":["Блокнот"],"big":"","icon":"C:\\Пуск\\Блокнот.lnk"}"#
    );
    assert_eq!(
        open.line("done"),
        Deed::named("app", Some("Блокнот")).line("done")
    );
    assert_eq!((&*span(4800), &*span(90)), ("1 ч 20 мин", "1 мин 30 с"));
}

/// Папки названы словами хозяина, и видно, куда файлы легли.
#[test]
fn folders_are_labelled_as_the_owner_knows_them() {
    let each = |work| {
        let rule = EachRule {
            folder: Target::new("downloads"),
            which: Target::new("*.jpg"),
            work,
        };
        deed(&ActionKind::EachFile {
            rule: Box::new(rule),
        })
    };
    assert_eq!(
        each(EachWork::Move(Target::new("фото"))),
        Deed::named("sort", Some("фото"))
    );
    assert_eq!(
        each(EachWork::Move(Target::new("{taken:YYYY-MM}"))),
        Deed::named("sort", Some("Загрузки"))
    );
    let moved = deed(&ActionKind::MoveFile {
        query: Target::new(r"downloads\отчёт.docx"),
        dest: Target::new("desktop"),
    });
    assert_eq!(moved, Deed::named("move", ["отчёт.docx", "Рабочий стол"]));
}

/// Таблицу и кота мозг просит одной строкой, а показывают их по-разному.
#[test]
fn office_work_is_not_shown_as_painting() {
    for (app, topic, what) in [
        (Some("excel"), "столбец цена на количество", "table"),
        (Some("powerpoint"), "три слайда о вулканах", "slides"),
        (Some("word"), "плата теперь пять тысяч", "type"),
        (Some("word"), "нарисуй кота", "paint"),
        (Some("figma"), "экран входа", "paint"),
        (None, "кот", "paint"),
    ] {
        let kind = ActionKind::Draw {
            app: app.map(|app| AppId::new(app).unwrap()),
            by_hand: false,
            topic: Target::new(topic),
        };
        assert_eq!(deed(&kind).what(), what, "{topic}");
    }
}

/// Экран виден не только хозяину: тайное и личное на подписи не попадает.
#[test]
fn labels_never_show_what_was_typed_or_told_in_confidence() {
    const SECRET: &str = "тайна42";
    let secret = || Target::new(SECRET);
    let kinds = [
        ActionKind::TypeText { text: secret() },
        ActionKind::SetValue {
            app: None,
            spec: Box::new(ValueSpec {
                target: Target::new("Телефон"),
                text: secret(),
            }),
        },
        ActionKind::WriteFile {
            file: Box::new(NewFile {
                name: Target::new("заметка"),
                folder: Target::new(""),
                text: secret(),
            }),
        },
        ActionKind::Remember { text: secret() },
        ActionKind::Recall { query: secret() },
        ActionKind::Forget { query: secret() },
        ActionKind::Remind {
            after_secs: 60,
            text: secret(),
        },
        ActionKind::SetSetting(SettingCmd::Wallpaper(secret())),
        ActionKind::OpenSite {
            site: Target::new("https://пример.рф/вход?ключ=тайна42"),
        },
        ActionKind::OpenSite {
            site: Target::new("https://я:тайна42@пример.рф"),
        },
        ActionKind::OpenSite {
            site: Target::new(r"\\сервер\тайна42\счёт.pdf"),
        },
        ActionKind::OpenFile {
            query: Target::new("https://пример.рф/счёт.pdf?ключ=тайна42"),
            folder: false,
        },
        ActionKind::OpenFile {
            query: Target::new("https://я:тайна42@пример.рф"),
            folder: false,
        },
    ];
    for kind in &kinds {
        let mut deed = deed(kind);
        deed.learn(&Detail::Recalled(vec![SECRET.into()]));
        let line = deed.line("do");
        assert!(!line.contains("тайна"), "{line}");
    }
    // По цифрам набирают ПИН, а строка списка чатов это чужие слова.
    for name in [
        "7",
        "2 ABC",
        "Код 481516",
        "Семь",
        "Sieben",
        "Nine",
        "Иван: пароль от почты qwerty12",
        "Пароль",
    ] {
        assert_eq!(press(name), Deed::new("press"), "{name}");
    }
    for (name, seen) in [("Да", "Да"), ("Файл > Сохранить как…", "Сохранить как")]
    {
        assert_eq!(press(name), Deed::named("press", Some(seen)));
    }
    // Из адреса виден только узел, из пути только имя файла.
    let site = Target::new("https://пример.рф/вход");
    assert_eq!(page("site", &site), Deed::named("site", Some("пример.рф")));
    assert_eq!(last(&Target::new(r"\\сервер\общая\итог.docx")), "итог.docx");
}
