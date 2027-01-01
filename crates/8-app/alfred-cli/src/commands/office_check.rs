//! Проверка дела на листе хозяина по смыслу: мозгу идут просьба и карта листа до и после, он
//! отвечает «ok» или исправлениями. Не больше двух кругов исправлений. То, что код проверяет
//! сам (порядок, итоги, значения, оформление), мозгу не шлётся.

/// Чем кончилась проверка.
#[cfg(all(windows, feature = "brain"))]
pub(crate) enum Verdict {
    /// Мозг подтвердил; `true` — после исправлений.
    Ok(bool),
    /// После двух кругов всё ещё не то.
    Unsure,
    /// Лист или мозг не ответили.
    NotChecked,
    /// Хозяин остановил.
    Stopped,
}

/// Есть ли в деле то, чего код не проверит: что и куда записать, какую диаграмму построить.
#[cfg(feature = "brain")]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn needs_check(reply: &str) -> bool {
    let has = |op: &str| reply.contains(&format!("\"{op}\""));
    has("on_sheet")
        && [
            "range",
            "fill",
            "chart",
            "add_column",
            "insert_rows",
            "insert_columns",
        ]
        .iter()
        .any(|op| {
            reply.contains(&format!("\"op\":\"{op}\""))
                || reply.contains(&format!("\"op\": \"{op}\""))
        })
}

/// Просьба мозгу сверить сделанное с просьбой по листу до и сейчас.
#[cfg(all(windows, feature = "brain"))]
pub(crate) fn check_words(topic: &str, before: &str, first: &str, now: &str) -> String {
    format!(
        "CHECK your work. Owner request: {topic}\nSheet before:\n{before}\nYou ran:\n{first}\nSheet now:\n{now}\n\
Judge only what the request asks: a result that is already right is not rewritten another way. \
A small table is shown whole, of a larger one only some rows; you see values, formulas, number formats and the chart count; colors, bold, widths, \
freezing and row order were checked by code, assume they are right. If the request is fulfilled, reply \
{{\"name\":\"ok\",\"ops\":[]}}. Otherwise reply with on_sheet first and only the ops that finish or fix it; \
use replace:true only for cells you wrote yourself, never for the owner's own values."
    )
}

/// Спросить мозг, сделано ли то, что просили, и довести. `deed`: сколько шло само дело.
#[cfg(all(windows, feature = "brain"))]
pub(crate) fn check_owner(
    (topic, part): (&str, &str),
    before: &str,
    first: &str,
    (failed, deed): (usize, std::time::Duration),
    cancel: &dyn Fn() -> bool,
) -> Verdict {
    use alfred_office::{App, Options};
    use alfred_windows::OfficeJob;

    let system = alfred_plan::office_system(App::Excel.title());
    let brief = crate::commands::draw::free_cloud();
    for round in 0..3 {
        let Ok((now, _)) = alfred_windows::excel_map(brief, true) else {
            return Verdict::NotChecked;
        };
        let mut user = check_words(topic, before, first, &now);
        user.push_str(part);
        if failed > 0 && round == 0 {
            user.push_str("\nSome ops failed: the request may be unfinished.");
        }
        let mut stream = alfred_office::Stream::new(App::Excel);
        let mut fixes = Vec::new();
        let reply = crate::commands::draw::ask_look(&system, &user, deed, cancel, &mut |chunk| {
            if let Ok(ops) = stream.push(chunk) {
                fixes.extend(ops);
            }
        });
        if cancel() {
            return Verdict::Stopped;
        }
        if reply.is_none() {
            return Verdict::NotChecked;
        }
        if stream.says_nothing() {
            return Verdict::Ok(round > 0);
        }
        if let Ok(rest) = stream.finish() {
            fixes.extend(rest);
        }
        let fixes = alfred_office::mend(fixes, first);
        // Только on_sheet и ничего по делу: считать нечем.
        if round == 2
            || fixes
                .iter()
                .all(|op| matches!(op, alfred_office::Op::OnSheet {}))
        {
            break;
        }
        let options = Options {
            resume: true,
            ..Options::default()
        };
        let Ok(job) = OfficeJob::start(App::Excel, options) else {
            break;
        };
        job.push(fixes);
        match job.finish(cancel) {
            Ok(report) if report.stopped => return Verdict::Stopped,
            Ok(report) if report.done > 0 => {}
            _ => break,
        }
    }
    Verdict::Unsure
}

#[cfg(all(test, feature = "brain"))]
mod tests {
    use super::*;

    #[test]
    fn only_work_on_their_sheet_that_code_cannot_judge_is_sent_back() {
        let sort = r#"{"ops":[{"op":"on_sheet"},{"op":"sort","by":"Цена"}]}"#;
        let column = r#"{"ops":[{"op":"on_sheet"},{"op":"range","at":"C1","values":[["Налог"]]}]}"#;
        let new_book = r#"{"ops":[{"op":"range","at":"A1","values":[["а"]]}]}"#;
        assert!(needs_check(column));
        assert!(!needs_check(sort) && !needs_check(new_book));
    }
}
