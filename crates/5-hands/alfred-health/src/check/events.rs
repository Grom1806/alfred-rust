//! Журнал событий и падения программ. Свидетельство только по белому списку `rules`.
//! «Беда» ставится лишь при втором подтверждении (диск неисправен по данным самого диска).

use std::collections::BTreeMap;

use crate::model::{Evidence, Finding, Severity};
use crate::probe::{DiskData, EventRow};
use crate::rules::{Kind, classify};

use super::short;

/// Сколько раз видели и как давно в последний раз (часы).
#[derive(Default)]
struct Tally {
    count: usize,
    newest_h: i64,
}

const SOURCE: &str = "журнал событий (7 суток)";

/// Находки по журналу. `disk` нужен, чтобы подтвердить или смягчить ошибки диска.
pub(super) fn check(rows: &[EventRow], disk: Option<&DiskData>, out: &mut Vec<Finding>) {
    // Ключ: вид события и, где это важно, имя службы или программы.
    let mut groups: BTreeMap<(Kind, String), Tally> = BTreeMap::new();
    for r in rows {
        let Some(kind) = classify(&r.p, r.i, r.l) else {
            continue;
        };
        let subject = if kind.per_subject() {
            r.a.as_deref().unwrap_or("").to_lowercase()
        } else {
            String::new()
        };
        let t = groups.entry((kind, subject)).or_default();
        t.count += 1;
        t.newest_h = if t.count == 1 {
            r.h
        } else {
            t.newest_h.min(r.h)
        };
    }

    // Мелочь одного вида сливаем в одну строку «к сведению»: отчёт не должен шуметь.
    let mut minor: BTreeMap<Kind, Vec<String>> = BTreeMap::new();
    for ((kind, subject), t) in &groups {
        let what = if subject.is_empty() {
            String::new()
        } else {
            format!(" {}", short(subject, 60))
        };
        let line = format!(
            "{}{what}: {} раз, последний {} ч назад",
            kind.title(),
            t.count,
            t.newest_h
        );
        let severity = severity_of(*kind, t.count, disk);
        if severity > Severity::Info {
            let mut f = Finding::new(
                kind.area(),
                severity,
                kind.id(),
                format!("{}{what}", kind.title()),
                kind.plain(),
                vec![Evidence::new(SOURCE, line)],
            );
            if let Some(rem) = kind.remedy() {
                f = f.with_remedy(rem);
            }
            out.push(f);
        } else if t.count > 0 && (!kind.per_subject() || t.newest_h <= 24) {
            // Единичные падения старше суток шума не стоят.
            minor.entry(*kind).or_default().push(line);
        }
    }
    for (kind, lines) in minor {
        out.push(Finding::new(
            kind.area(),
            Severity::Info,
            kind.id(),
            format!("{} (единично, не уверен)", kind.title()),
            "Записей мало: это может быть случайность. Если повторится, станет предупреждением.",
            lines
                .into_iter()
                .take(5)
                .map(|l| Evidence::new(SOURCE, l))
                .collect(),
        ));
    }
}

/// Важность по числу повторов; ошибки диска подтверждаются или смягчаются самим диском.
fn severity_of(kind: Kind, count: usize, disk: Option<&DiskData>) -> Severity {
    if kind == Kind::DiskIo {
        let health: Vec<i32> =
            disk.map_or_default(|d| d.phys.iter().filter_map(|p| p.health).collect());
        if health.contains(&2) {
            return Severity::Crit;
        }
        // Диск сам говорит «здоров»: единичные сбои не тревога, повторы всё равно предупреждение.
        if health.contains(&1) || count >= kind.warn_at() {
            return Severity::Warn;
        }
        return Severity::Info;
    }
    if count >= kind.warn_at() {
        Severity::Warn
    } else {
        Severity::Info
    }
}
