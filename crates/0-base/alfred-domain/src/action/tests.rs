//! Тесты видов действия: приложение, обратимость, отпечаток.

use super::*;

fn app() -> AppId {
    AppId::new("notepad").unwrap_or_else(|| unreachable!("имя верное"))
}

#[test]
fn every_kind_exposes_its_app_and_is_reversible() {
    for kind in [
        ActionKind::OpenApp { app: app() },
        ActionKind::CloseApp { app: app() },
        ActionKind::MinimizeApp { app: app() },
        ActionKind::MaximizeApp { app: app() },
        ActionKind::FocusApp { app: app() },
    ] {
        assert_eq!(kind.app(), Some(&app()));
        assert_eq!(kind.reversibility(), Reversibility::Reversible);
        assert!(!kind.changes_data());
    }
}

#[test]
fn only_close_is_kept_from_early_start() {
    assert!(!ActionKind::CloseApp { app: app() }.allows_early_start());
    assert!(ActionKind::FocusApp { app: app() }.allows_early_start());
    assert!(ActionKind::OpenApp { app: app() }.allows_early_start());
}

#[test]
fn kinds_have_distinct_fingerprints() {
    let a = ActionKind::CloseApp { app: app() }.fingerprint();
    let b = ActionKind::MinimizeApp { app: app() }.fingerprint();
    assert_ne!(a, b);
}

fn press(name: &str) -> ActionKind {
    ActionKind::Press {
        app: None,
        target: Target::new(name),
    }
}

#[test]
fn press_is_classified_by_target_name() {
    for money in [
        "Оплатить",
        "оплатить заказ",
        "Купить",
        "Заказать",
        "Pay now",
        "Checkout",
    ] {
        assert_eq!(
            press(money).reversibility(),
            Reversibility::SpendsMoney,
            "{money}"
        );
    }
    for risky in [
        "Отправить",
        "Удалить",
        "Опубликовать",
        "Send",
        "Delete",
        "Submit",
        "Post",
    ] {
        assert_eq!(
            press(risky).reversibility(),
            Reversibility::Irreversible,
            "{risky}"
        );
    }
    for plain in ["Сохранить", "Ок", "Отмена", "Файл"] {
        assert_eq!(
            press(plain).reversibility(),
            Reversibility::Reversible,
            "{plain}"
        );
    }
}

#[test]
fn hands_actions_never_start_early_and_change_data() {
    let typed = ActionKind::TypeText {
        text: Target::new("привет"),
    };
    let menu = ActionKind::MenuSelect {
        app: None,
        path: Target::new("Файл, Сохранить"),
    };
    for k in [press("Ок"), typed.clone(), menu] {
        assert!(!k.allows_early_start());
        assert!(k.changes_data());
    }
    assert_eq!(typed.reversibility(), Reversibility::Reversible);
    assert_eq!(typed.app(), None);
}

#[test]
fn settings_are_reversible_harmless_and_only_sound_starts_early() {
    for cmd in [
        SettingCmd::DarkMode(true),
        SettingCmd::CursorSize(5),
        SettingCmd::TextStep(1),
        SettingCmd::MouseStep(-1),
        SettingCmd::Wallpaper(Target::new("x.png")),
    ] {
        let k = ActionKind::SetSetting(cmd);
        assert!(!k.allows_early_start(), "{k:?}");
        assert_eq!(k.reversibility(), Reversibility::Reversible);
        assert!(!k.changes_data());
        assert_eq!(k.app(), None);
    }
    for cmd in [
        SettingCmd::Volume(30),
        SettingCmd::VolumeStep(10),
        SettingCmd::Mute(true),
    ] {
        assert!(ActionKind::SetSetting(cmd).allows_early_start());
    }
    assert!(!ActionKind::UndoLast.allows_early_start());
    assert_eq!(
        ActionKind::UndoLast.reversibility(),
        Reversibility::Reversible
    );
    assert!(!ActionKind::UndoLast.changes_data());
}

#[test]
fn owner_text_never_reaches_serialized_kind() {
    let k = ActionKind::TypeText {
        text: Target::new("номер карты 4111"),
    };
    let j = serde_json::to_string(&k).unwrap_or_default();
    assert!(j.contains(r#""kind":"type_text""#), "{j}");
    assert!(!j.contains("4111") && !j.contains("карты"), "{j}");
    assert!(!format!("{k:?}").contains("4111"));
    let fp = serde_json::to_string(&k.fingerprint()).unwrap_or_default();
    assert!(!fp.contains("4111"), "{fp}");
}

fn t(s: &str) -> Target {
    Target::new(s)
}

/// Все новые действия с текстом хозяина внутри.
fn world_kinds() -> Vec<ActionKind> {
    vec![
        ActionKind::OpenSite {
            site: t("https://www.youtube.com/"),
        },
        ActionKind::WebSearch {
            engine: WebEngine::Google,
            query: t("котов"),
        },
        ActionKind::ReadPage,
        ActionKind::WebBack,
        ActionKind::WebScroll {
            dir: WebScroll::Down,
        },
        ActionKind::ClickText {
            text: t("Войти")
        },
        ActionKind::FindFile {
            query: t("отчёт")
        },
        ActionKind::OpenFile {
            query: t("загрузки"),
            folder: true,
        },
        ActionKind::CopyFile {
            query: t("отчёт"),
            dest: t("документы"),
        },
        ActionKind::MoveFile {
            query: t("отчёт"),
            dest: t("загрузки"),
        },
        ActionKind::RenameFile {
            query: t("отчёт"),
            new_name: t("итоги"),
        },
        ActionKind::DeleteFile {
            query: t("отчёт")
        },
        ActionKind::Remember {
            text: t("ключи в ящике"),
        },
        ActionKind::Recall {
            query: t("ключи")
        },
        ActionKind::Forget {
            query: t("ключи")
        },
        ActionKind::Remind {
            after_secs: 600,
            text: t("позвонить"),
        },
        ActionKind::Timer { secs: 300 },
        ActionKind::UseBrowser {
            browser: WebBrowser::Edge,
        },
        ActionKind::WebTab {
            op: WebTabOp::Switch(t("почта")),
        },
        ActionKind::WebTab {
            op: WebTabOp::Close,
        },
        ActionKind::FindOnPage {
            text: t("цена")
        },
        ActionKind::OpenResult {
            pick: ResultPick::Nth(2),
        },
        ActionKind::RestoreFile {
            query: t("отчёт")
        },
        ActionKind::CreateFolder {
            name: t("проекты"),
            parent: t("документы"),
        },
        ActionKind::RemindAt {
            minute: 15 * 60,
            either_half: false,
            day: crate::RemindDay::Nearest,
            text: t("позвонить"),
        },
        ActionKind::Draw {
            app: AppId::new("figma"),
            by_hand: false,
            topic: t("закатное небо"),
        },
        ActionKind::WebApp {
            op: Box::new(WebAppOp::Learn { practice: false }),
        },
        ActionKind::WebApp {
            op: Box::new(WebAppOp::Form {
                page: t("новая запись"),
                fields: Box::new([(t("Название"), t("Лампа"))]),
                save: true,
            }),
        },
    ]
}

#[test]
fn web_app_changes_data_only_when_it_writes() {
    let learn = |practice| ActionKind::WebApp {
        op: Box::new(WebAppOp::Learn { practice }),
    };
    assert!(!learn(false).changes_data());
    assert!(learn(true).changes_data());
    let kinds = world_kinds();
    let form = &kinds[kinds.len() - 1];
    assert!(form.changes_data());
    assert_eq!(form.reversibility(), Reversibility::Reversible);
}

#[test]
fn whole_word_rule_frees_nouns_but_keeps_actions() {
    use Reversibility::{Irreversible, Reversible, SpendsMoney};
    for (name, want) in [
        ("Posts", Reversible),
        ("Postal code", Reversible),
        ("PostSubmit", Irreversible),
        ("PostSendButton", Irreversible),
        ("Post", Irreversible),
        ("Post comment", Irreversible),
        ("Posting", Irreversible),
        ("Resend", Irreversible),
        ("Repost", Irreversible),
        ("btnSend", Irreversible),
        ("PayPal", SpendsMoney),
        ("Prepay", SpendsMoney),
        ("Send", Irreversible),
        ("Pay now", SpendsMoney),
        ("Payments", SpendsMoney),
        ("Buy", SpendsMoney),
        ("Publish", Irreversible),
        ("Оплатить", SpendsMoney),
        ("Отправить позже", Irreversible),
        // Папка, а не команда; команда с тем же словом остаётся опасной.
        ("Удалённые (3)", Reversible),
        ("Posteingang", Reversible),
        ("Sendung verfolgen", Reversible),
        ("Sendungen", Reversible),
        ("Weiter einkaufen", Reversible),
        ("Jetzt kaufen", SpendsMoney),
        ("Absenden", Irreversible),
        ("Очистить «Удалённые»", Irreversible),
    ] {
        assert_eq!(found_risk(name, true), want, "{name}");
    }
    // Enter жмёт кнопку по умолчанию: где посылка, он спрашивать не должен.
    for (name, asks) in [
        ("Sendung verfolgen", false),
        ("Weiter einkaufen", false),
        ("Absenden", true),
        ("Jetzt kaufen", true),
    ] {
        assert_eq!(super::submits(name), asks, "{name}");
    }
    for (name, want) in [
        ("Формат ячеек…", Reversible),
        ("Information", Reversible),
        ("Форматировать...", Irreversible),
        ("Format USB drive", Irreversible),
        ("Format C:", Irreversible),
        ("Форматировать (D:)…", Irreversible),
        ("Форматировать карту памяти", Irreversible),
        ("Format SD card", Irreversible),
    ] {
        assert_eq!(command_risk(name), want, "{name}");
    }
    // «Да» нужно только там, где «отменить» не поможет.
    for (name, want) in [
        ("Очистить формат", Reversible),
        ("Reset zoom", Reversible),
        ("Remove background", Reversible),
        ("Удалить выделенные строки", Reversible),
        ("Отправить на задний план", Reversible),
        ("Удалить слой", Reversible),
        ("Удалить фон", Reversible),
        ("Удалить словарь", Irreversible),
        ("Удалить фонд", Irreversible),
        ("Стереть том", Irreversible),
        ("Remove partition", Irreversible),
        ("Reset hard", Irreversible),
        ("Очистить базу", Irreversible),
        ("Сбросить этот компьютер", Irreversible),
        ("Удалить файл", Irreversible),
        ("Удалить строку заказа", Irreversible),
        ("Очистить корзину", Irreversible),
        ("Clear browsing data", Irreversible),
        ("Закрыть без сохранения", Irreversible),
        ("Отправить", Irreversible),
        ("Format C:", Irreversible),
        ("Оплатить", SpendsMoney),
    ] {
        assert_eq!(deed_risk(name), want, "{name}");
    }
    assert_eq!(command_risk("Очистить формат"), Irreversible);
    assert_eq!(found_risk("Erase volume", false), Irreversible);
    // На сайте «отменить» нет.
    assert_eq!(super::site_risk("Delete this row"), Irreversible);
    assert_eq!(super::site_risk("Удалённые (3)"), Reversible);
}

#[test]
fn world_actions_have_no_app_and_never_start_early() {
    for k in world_kinds() {
        assert_eq!(k.app(), None, "{k:?}");
        assert!(!k.allows_early_start(), "{k:?}");
    }
}

#[test]
fn world_actions_reversibility_and_data_changes() {
    use Reversibility::{Irreversible, Reversible};
    // (действие, обратимость, меняет ли данные)
    let rows = [
        (0, Reversible, false),
        (1, Reversible, false),
        (2, Reversible, false),
        (3, Reversible, false),
        (4, Reversible, false),
        (5, Reversible, true),
        (6, Reversible, false),
        (7, Reversible, false),
        (8, Reversible, true),
        (9, Reversible, true),
        (10, Reversible, true),
        // Удаление только в Корзину и откатывается: обратимо, но данные меняет.
        (11, Reversible, true),
        (12, Reversible, true),
        (13, Reversible, false),
        (14, Irreversible, true),
        (15, Reversible, false),
        (16, Reversible, false),
        // Браузер, вкладки и поиск по странице: обратимы и данных не меняют.
        (17, Reversible, false),
        (18, Reversible, false),
        (19, Reversible, false),
        (20, Reversible, false),
        (21, Reversible, false),
    ];
    let kinds = world_kinds();
    for (i, rev, changes) in rows {
        assert_eq!(kinds[i].reversibility(), rev, "{:?}", kinds[i]);
        assert_eq!(kinds[i].changes_data(), changes, "{:?}", kinds[i]);
    }
}

#[test]
fn click_text_is_classified_like_a_button() {
    let click = |s: &str| ActionKind::ClickText { text: t(s) };
    assert_eq!(
        click("Оплатить заказ").reversibility(),
        Reversibility::SpendsMoney
    );
    assert_eq!(
        click("Отправить").reversibility(),
        Reversibility::Irreversible
    );
    assert_eq!(click("Войти").reversibility(), Reversibility::Reversible);
}

#[test]
fn owner_text_of_world_actions_never_reaches_json_or_debug() {
    for k in world_kinds() {
        let j = serde_json::to_string(&k).unwrap_or_default();
        let d = format!("{k:?}");
        for secret in [
            "youtube",
            "котов",
            "Войти",
            "отчёт",
            "загрузки",
            "документы",
            "итоги",
            "почта",
            "цена",
            "ключи",
            "позвонить",
            "закатное",
        ] {
            assert!(!j.contains(secret), "{secret} в {j}");
            assert!(!d.contains(secret), "{secret} в {d}");
        }
    }
    let j = serde_json::to_string(&ActionKind::ReadPage).unwrap_or_default();
    assert_eq!(j, r#"{"kind":"read_page"}"#);
}

#[test]
fn world_actions_have_distinct_fingerprints() {
    let kinds = world_kinds();
    for (i, a) in kinds.iter().enumerate() {
        for b in &kinds[i + 1..] {
            assert_ne!(a.fingerprint(), b.fingerprint());
        }
    }
    // Разный текст — разный отпечаток: согласие на одно удаление не годится для другого.
    let a = ActionKind::DeleteFile { query: t("а") }.fingerprint();
    let b = ActionKind::DeleteFile { query: t("б") }.fingerprint();
    assert_ne!(a, b);
}

/// Место без имени судится словами мозга: значок отправки и удаления он зовёт по виду.
#[test]
fn a_drawn_icon_is_judged_by_its_look() {
    let risk = |act, what| {
        ActionKind::Mouse {
            act: Box::new(MouseAct {
                act,
                held: Held::default(),
                path: Box::default(),
                mark: Some(3),
                what: Target::new(what),
            }),
        }
        .reversibility()
    };
    for (what, want) in [
        ("бумажный самолётик", Reversibility::Irreversible),
        ("Trash icon", Reversibility::Irreversible),
        ("подтвердить заказ", Reversibility::SpendsMoney),
        ("Place order", Reversibility::SpendsMoney),
        ("значок корзины", Reversibility::Reversible),
        ("синий круг", Reversibility::Reversible),
    ] {
        assert_eq!(risk(MouseDo::Click, what), want, "{what}");
        assert_eq!(risk(MouseDo::Hover, what), Reversibility::Reversible);
    }
}
