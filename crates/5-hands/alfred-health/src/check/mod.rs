//! Проверки: чистые функции от прочитанных данных к находкам. Ввода-вывода здесь нет.

mod audio;
mod defender;
mod disk;
mod events;
mod reboot;
mod startup;

use crate::model::{Area, Report, Skipped};
use crate::probe::Snapshot;

/// Прогоняет проверки по всем прочитанным областям и собирает отчёт.
pub(crate) fn run(snap: &Snapshot, skipped: Vec<Skipped>) -> Report {
    let mut findings = Vec::new();
    let mut checked = Vec::new();
    if let Some(ev) = &snap.events {
        events::check(&ev.0, snap.disk.as_ref(), &mut findings);
        checked.push(Area::Events);
        checked.push(Area::Crashes);
    }
    if let Some(d) = &snap.defender {
        defender::check(d, &mut findings);
        checked.push(Area::Defender);
    }
    if let Some(d) = &snap.disk {
        disk::check(d, &mut findings);
        checked.push(Area::Disk);
    }
    if let Some(r) = &snap.reboot {
        reboot::check(r, &mut findings);
        checked.push(Area::Reboot);
    }
    if let Some(s) = &snap.startup {
        startup::check(&s.0, &mut findings);
        checked.push(Area::Startup);
    }
    if let Some(a) = &snap.audio {
        audio::check(a, &mut findings);
        checked.push(Area::Audio);
    }
    // Сначала самое важное; внутри уровня порядок областей стабильный.
    findings.sort_by(|a, b| b.severity.cmp(&a.severity).then(a.area.cmp(&b.area)));
    Report {
        findings,
        checked,
        skipped,
    }
}

/// Укорачивает текст из чужих данных: длинное не лезет в отчёт и журнал.
pub(crate) fn short(s: &str, max: usize) -> String {
    let mut it = s.chars();
    let head: String = it.by_ref().take(max).collect();
    if it.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

/// Байты в гигабайты с десятыми: «12,3 ГБ».
pub(crate) fn gib(bytes: u64) -> String {
    let tenths = bytes.saturating_mul(10) / (1 << 30);
    format!("{},{} ГБ", tenths / 10, tenths % 10)
}
