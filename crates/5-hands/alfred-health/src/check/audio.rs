//! Звук: служба Windows Audio и ошибки устройств.

use std::fmt::Write as _;

use crate::model::{Area, Evidence, Finding, Remedy, SettingsPage, Severity};
use crate::probe::AudioData;

use super::short;

const SVC: &str = "служба Audiosrv";
const DEV: &str = "WMI Win32_SoundDevice";

pub(super) fn check(a: &AudioData, out: &mut Vec<Finding>) {
    if let Some(state) = a.svc.as_deref().filter(|s| *s != "Running") {
        out.push(
            Finding::new(
                Area::Audio,
                Severity::Warn,
                "audio.service_stopped",
                "Служба Windows Audio не запущена",
                "Без неё нет звука во всех программах. Запуск службы требует администратора.",
                vec![Evidence::new(SVC, format!("состояние: {}", short(state, 20)))],
            )
            .with_remedy(Remedy::Guide(
                "Откройте services.msc, найдите «Windows Audio» и нажмите «Запустить» (нужен администратор).",
            )),
        );
    }
    if a.dev.is_empty() {
        out.push(Finding::new(
            Area::Audio,
            Severity::Info,
            "audio.no_devices",
            "Звуковых устройств не вижу",
            "Windows не показывает ни одной звуковой карты. Возможно, драйвер не стоит или устройство выключено.",
            vec![Evidence::new(DEV, "список пуст")],
        ));
    }
    // Одинаковые устройства (две виртуальные кабели одного драйвера) — одна запись со счётом.
    let mut seen: Vec<(&str, i32, &str, usize)> = Vec::new();
    for d in a.dev.iter().filter(|d| d.code != 0) {
        match seen
            .iter_mut()
            .find(|s| (s.0, s.1, s.2) == (&*d.name, d.code, &*d.status))
        {
            Some(s) => s.3 += 1,
            None => seen.push((&d.name, d.code, &d.status, 1)),
        }
    }
    for (name, code, status, count) in seen {
        let mut detail = format!("код ошибки {code}, статус {}", short(status, 20));
        if count > 1 {
            let _ = write!(detail, ", таких устройств: {count}");
        }
        out.push(
            Finding::new(
                Area::Audio,
                Severity::Warn,
                "audio.device_error",
                format!("Звуковое устройство «{}» с ошибкой", short(name, 60)),
                "Диспетчер устройств сообщает об ошибке. Помогает обновление или переустановка драйвера.",
                vec![Evidence::new(DEV, detail)],
            )
            .with_remedy(Remedy::OpenSettings(SettingsPage::Sound)),
        );
    }
}
