//! Защитник. Только чтение: ничего не выключаем, исключений не добавляем.
//! Тревога «беда» только для активной угрозы со свежим обнаружением; старая обезвреженная история молчит.

use crate::model::Area;
use crate::model::{Evidence, Finding, Remedy, SettingsPage, Severity};
use crate::probe::{DefStatus, DefenderData};

use super::short;

const WMI: &str = "WMI MSFT_MpComputerStatus";
const THREATS: &str = "Защитник: Get-MpThreat";
const CENTER: &str = "WMI SecurityCenter2";
/// Обнаружение старше недели считаем историей.
const FRESH_HOURS: i64 = 24 * 7;

pub(super) fn check(d: &DefenderData, out: &mut Vec<Finding>) {
    let other: &[String] = d.other.as_deref().unwrap_or(&[]);
    let third_party: Vec<&String> = other
        .iter()
        .filter(|n| !n.to_lowercase().contains("defender"))
        .collect();

    match &d.st {
        None if !third_party.is_empty() => out.push(Finding::new(
            Area::Defender,
            Severity::Info,
            "defender.third_party",
            "Защиту ведёт сторонний антивирус",
            "Защитник Windows не отвечает, но в центре безопасности зарегистрирован другой антивирус. Так и должно быть.",
            third_party.iter().take(3).map(|n| Evidence::new(CENTER, short(n, 60))).collect(),
        )),
        None => out.push(
            Finding::new(
                Area::Defender,
                Severity::Warn,
                "defender.unreadable",
                "Не вижу, что защищает ПК",
                "Состояние Защитника прочитать не вышло, и другого антивируса в центре безопасности нет. Проверьте вручную.",
                vec![Evidence::new(WMI, "класс не ответил"), Evidence::new(CENTER, "сторонних антивирусов нет")],
            )
            .with_remedy(Remedy::OpenSettings(SettingsPage::Security)),
        ),
        Some(st) => status(st, d.other.as_ref(), &third_party, out),
    }

    for t in &d.threats {
        if !t.act {
            continue;
        }
        let fresh = t.h.is_none_or(|h| h <= FRESH_HOURS);
        let age =
            t.h.map_or_else(|| "время неизвестно".to_owned(), |h| format!("{h} ч назад"));
        out.push(
            Finding::new(
                Area::Defender,
                if fresh && t.h.is_some() { Severity::Crit } else { Severity::Warn },
                "defender.active_threat",
                format!("Активная угроза: {}", short(&t.n, 60)),
                "Защитник считает эту угрозу активной. Откройте «Безопасность Windows» и завершите очистку.",
                vec![Evidence::new(THREATS, format!("IsActive=true, обнаружено: {age}"))],
            )
            .with_remedy(Remedy::OpenSettings(SettingsPage::Security)),
        );
    }
}

fn status(
    st: &DefStatus,
    other: Option<&Vec<String>>,
    third_party: &[&String],
    out: &mut Vec<Finding>,
) {
    let facts = || {
        vec![Evidence::new(
            WMI,
            format!(
                "служба={}, антивирус={}, защита в реальном времени={}, сигнатурам {} сут",
                st.svc, st.av, st.rt, st.sig
            ),
        )]
    };
    if !st.rt || !st.av {
        if third_party.is_empty() {
            // «Беда» только если центр безопасности прочитан и там пусто: два независимых свидетельства.
            let confirmed = other.is_some_and(Vec::is_empty);
            let mut ev = facts();
            ev.push(Evidence::new(
                CENTER,
                if confirmed {
                    "сторонних антивирусов нет"
                } else {
                    "центр безопасности не прочитан"
                },
            ));
            out.push(
                Finding::new(
                    Area::Defender,
                    if confirmed { Severity::Crit } else { Severity::Warn },
                    "defender.protection_off",
                    "Защита в реальном времени выключена",
                    "Защитник не следит за файлами, и другого антивируса нет. Включить защиту можно в «Безопасности Windows»; сам я её не трогаю.",
                    ev,
                )
                .with_remedy(Remedy::OpenSettings(SettingsPage::Security)),
            );
        }
    } else if st.sig >= 7 {
        out.push(
            Finding::new(
                Area::Defender,
                Severity::Warn,
                "defender.old_signatures",
                format!("Базы Защитника устарели: {} сут", st.sig),
                "Определения вирусов давно не обновлялись. Обновите их через Центр обновления.",
                facts(),
            )
            .with_remedy(Remedy::OpenSettings(SettingsPage::WindowsUpdate)),
        );
    }
}
