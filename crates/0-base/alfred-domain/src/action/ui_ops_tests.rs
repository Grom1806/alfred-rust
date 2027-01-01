//! Тесты действий внутри окна: переключить, выбрать, раскрыть, прочитать.

use super::*;

fn t(s: &str) -> Target {
    Target::new(s)
}

fn kinds() -> Vec<ActionKind> {
    vec![
        ActionKind::Toggle {
            app: None,
            target: t("Тёмная тема"),
            on: Some(true),
        },
        ActionKind::Select {
            app: None,
            target: t("Вкладка секрет"),
        },
        ActionKind::Expand {
            app: None,
            target: t("Папки"),
            open: true,
        },
        ActionKind::SetValue {
            app: None,
            spec: Box::new(ValueSpec {
                target: t("Поиск"),
                text: t("пароль 1234"),
            }),
        },
        ActionKind::ReadValue {
            app: None,
            target: t("Адрес"),
        },
        ActionKind::Scroll {
            app: None,
            target: None,
            dir: WebScroll::Down,
        },
    ]
}

#[test]
fn element_actions_never_start_early_and_expose_app() {
    let app = AppId::new("chrome").unwrap_or_else(|| unreachable!());
    for mut k in kinds() {
        assert!(!k.allows_early_start(), "{k:?}");
        assert_eq!(k.app(), None);
        match &mut k {
            ActionKind::Toggle { app: a, .. }
            | ActionKind::Select { app: a, .. }
            | ActionKind::Expand { app: a, .. }
            | ActionKind::SetValue { app: a, .. }
            | ActionKind::ReadValue { app: a, .. }
            | ActionKind::Scroll { app: a, .. } => *a = Some(app.clone()),
            _ => unreachable!(),
        }
        assert_eq!(k.app(), Some(&app));
    }
}

#[test]
fn element_actions_data_changes() {
    let rows = [true, true, false, true, false, false];
    for (k, want) in kinds().iter().zip(rows) {
        assert_eq!(k.changes_data(), want, "{k:?}");
        assert_eq!(k.reversibility(), Reversibility::Reversible, "{k:?}");
    }
}

#[test]
fn toggle_is_classified_by_name_like_a_button() {
    let k = ActionKind::Toggle {
        app: None,
        target: t("Отправлять отчёты"),
        on: None,
    };
    assert_eq!(k.reversibility(), Reversibility::Irreversible);
}

#[test]
fn owner_text_of_element_actions_stays_out_of_json_and_debug() {
    for k in kinds() {
        let j = serde_json::to_string(&k).unwrap_or_default();
        let d = format!("{k:?}");
        for secret in ["пароль", "1234", "секрет", "Адрес", "Поиск"] {
            assert!(!j.contains(secret), "{secret} в {j}");
            assert!(!d.contains(secret), "{secret} в {d}");
        }
    }
}

#[test]
fn element_actions_have_distinct_fingerprints() {
    let ks = kinds();
    for (i, a) in ks.iter().enumerate() {
        for b in &ks[i + 1..] {
            assert_ne!(a.fingerprint(), b.fingerprint());
        }
    }
}
