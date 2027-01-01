//! Ожидание перезагрузки по двум признакам Windows и слишком долгая работа без перезагрузки.

use crate::model::{Area, Evidence, Finding, Remedy, SettingsPage, Severity};
use crate::probe::RebootData;

const REG: &str = "реестр HKLM (чтение)";
/// После скольких суток без перезагрузки советуем её сделать.
const LONG_UPTIME_DAYS: i64 = 30;

pub(super) fn check(r: &RebootData, out: &mut Vec<Finding>) {
    if r.cbs || r.wu {
        let mut ev = Vec::new();
        if r.cbs {
            ev.push(Evidence::new(
                REG,
                "Component Based Servicing\\RebootPending есть",
            ));
        }
        if r.wu {
            ev.push(Evidence::new(
                REG,
                "WindowsUpdate\\Auto Update\\RebootRequired есть",
            ));
        }
        // Несколько суток ожидания уже мешают обновлениям.
        let severity = if r.up.is_some_and(|d| d >= 7) {
            Severity::Warn
        } else {
            Severity::Info
        };
        out.push(
            Finding::new(
                Area::Reboot,
                severity,
                "reboot.pending",
                "Windows ждёт перезагрузки",
                "Обновление или установка не завершены до перезагрузки. Перезагрузитесь в удобный момент.",
                ev,
            )
            .with_remedy(Remedy::OpenSettings(SettingsPage::WindowsUpdate)),
        );
    }
    if let Some(days) = r.up.filter(|d| *d >= LONG_UPTIME_DAYS) {
        out.push(Finding::new(
            Area::Reboot,
            Severity::Info,
            "reboot.long_uptime",
            format!("ПК не перезагружали {days} сут"),
            "Перезагрузка очищает память и применяет обновления. Быстрый запуск Windows может завышать срок.",
            vec![Evidence::new("WMI Win32_OperatingSystem", format!("LastBootUpTime: {days} сут назад"))],
        ));
    }
}
