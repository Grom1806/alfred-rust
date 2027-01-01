//! Диски: свободное место и самооценка физических дисков.

use crate::model::{Area, Evidence, Finding, Remedy, SettingsPage, Severity};
use crate::probe::DiskData;

use super::{gib, short};

const VOL: &str = "WMI Win32_LogicalDisk";
const PHYS: &str = "WMI MSFT_PhysicalDisk";

pub(super) fn check(d: &DiskData, out: &mut Vec<Finding>) {
    for v in &d.vols {
        if v.size == 0 {
            continue;
        }
        // Проценты в десятых долях без чисел с плавающей точкой.
        let tenths = v.free.saturating_mul(1000) / v.size;
        let severity = if tenths < 50 {
            Severity::Crit
        } else if tenths < 100 {
            Severity::Warn
        } else {
            continue;
        };
        out.push(
            Finding::new(
                Area::Disk,
                severity,
                "disk.low_space",
                format!("Диск {} почти полон", short(&v.id, 8)),
                "Когда свободного места мало, Windows тормозит и не может обновляться. Почистите диск или перенесите файлы.",
                vec![Evidence::new(
                    VOL,
                    format!("свободно {} из {} ({},{} %)", gib(v.free), gib(v.size), tenths / 10, tenths % 10),
                )],
            )
            .with_remedy(Remedy::OpenSettings(SettingsPage::Storage)),
        );
    }
    for p in &d.phys {
        let (severity, word) = match p.health {
            Some(2) => (Severity::Crit, "неисправен"),
            Some(1) => (Severity::Warn, "предупреждение"),
            _ => continue,
        };
        out.push(
            Finding::new(
                Area::Disk,
                severity,
                "disk.unhealthy",
                format!("Диск «{}»: {word}", short(&p.name, 60)),
                "Сам накопитель сообщает о проблеме. Сразу скопируйте важные файлы на другой диск.",
                vec![Evidence::new(PHYS, format!("HealthStatus={}", p.health.unwrap_or(-1)))],
            )
            .with_remedy(Remedy::Guide(
                "Скопируйте важные файлы на другой диск. Подробный отчёт SMART смотрите от администратора.",
            )),
        );
    }
}
