//! Текст отчёта для окна и консоли.

use std::fmt::Write as _;

use crate::model::{Remedy, Report};

/// Человеческий вид отчёта: находки с доказательствами, затем чистые и пропущенные области.
#[must_use]
pub fn text(report: &Report) -> String {
    let mut out = String::new();
    if report.findings.is_empty() {
        out.push_str("Проблем не нашёл.\n");
    }
    for f in &report.findings {
        let _ = writeln!(
            out,
            "[{}] {}: {}",
            f.severity.label(),
            f.area.label(),
            f.title
        );
        let _ = writeln!(out, "    {}", f.plain);
        for e in &f.evidence {
            let _ = writeln!(out, "    · {}: {}", e.source, e.detail);
        }
        match f.remedy {
            Some(Remedy::OpenSettings(p)) => {
                let _ = writeln!(out, "    → можно открыть «Параметры»: {}", p.uri());
            }
            Some(Remedy::Guide(g)) => {
                let _ = writeln!(out, "    → {g}");
            }
            None => {}
        }
    }
    let clean: Vec<&str> = report
        .checked
        .iter()
        .filter(|a| report.findings.iter().all(|f| f.area != **a))
        .map(|a| a.label())
        .collect();
    if !clean.is_empty() {
        let _ = writeln!(out, "Чисто: {}.", clean.join(", "));
    }
    for s in &report.skipped {
        let _ = writeln!(out, "Не смог осмотреть «{}»: {}.", s.area.label(), s.reason);
    }
    out
}

/// Отчёт в JSON для окон и других программ.
pub fn json(report: &Report) -> Result<String, serde_json::Error> {
    serde_json::to_string_pretty(report)
}
