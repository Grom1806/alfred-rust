//! Вопрос о документе: мозг пишет ответ словами, а числа в нём считает сам Excel. В документе не
//! меняется ничего.
//!
//! `{"name":"answer","answer":"На складе товара на {{SUMPRODUCT(B2:B7,C2:C7)}}"}`: в двойных
//! скобках формула из того же безопасного списка, что и для ячеек.

use crate::com::{Com, Val};
use crate::drive::sheet_map::place;
use crate::drive::{Res, Session};
use crate::ops::{App, safe_answer};

/// Длиннее вслух не говорится.
const MAX_CHARS: usize = 700;

/// Ответ словами, если мозг ответил им, а не операциями.
#[must_use]
pub fn answer_text(reply: &str) -> Option<String> {
    let json = reply.get(reply.find('{')?..=reply.rfind('}')?)?;
    let value: serde_json::Value = serde_json::from_str(json).ok()?;
    let text = value.get("answer")?.as_str()?.trim();
    (!text.is_empty() && text.chars().count() <= MAX_CHARS).then(|| text.to_owned())
}

/// Подставить на место формул их значения.
fn fill(text: &str, mut value: impl FnMut(&str) -> Option<String>) -> Option<String> {
    let mut out = String::new();
    let mut rest = text;
    while let Some((before, tail)) = rest.split_once("{{") {
        let (formula, after) = tail.split_once("}}")?;
        out.push_str(before);
        out.push_str(&value(formula.trim().trim_start_matches('='))?);
        rest = after;
    }
    out.push_str(rest);
    Some(out)
}

/// Готовый ответ без формул: презентации считать нечего.
#[must_use]
pub fn plain_answer(text: &str) -> Option<String> {
    fill(text, |_| None)
}

/// Готовый ответ о листе, который хозяин держит открытым. `None` — формула негодная, не
/// посчиталась, карты листа (`pin`) не было или впереди уже не тот лист, чью карту видел мозг.
pub fn sheet_answer<C: Com>(com: &C, pin: Option<u64>, text: &str) -> Option<String> {
    let s = Session { com };
    let app = com.attach(App::Excel.prog_id()).ok()?;
    let sheet = s.obj(&app, "ActiveSheet", &[]).ok()?;
    let book = s.obj(&app, "ActiveWorkbook", &[]).ok()?;
    if pin.is_none() || pin != place(&s, &book, &sheet).ok() {
        return None;
    }
    fill(text, |formula| evaluate(&s, &sheet, formula).ok().flatten())
}

fn evaluate<C: Com>(s: &Session<'_, C>, sheet: &C::Obj, formula: &str) -> Res<Option<String>> {
    if !safe_answer(&format!("={formula}")) {
        return Ok(None);
    }
    let value = match s.call(sheet, "Evaluate", &[Val::Str(formula.to_owned())])? {
        // `INDEX` отдаёт саму ячейку.
        Val::Obj(cell) => s.call(&cell, "Value2", &[])?,
        value => value,
    };
    Ok(match value {
        Val::Str(text) if !text.trim().is_empty() => Some(text.trim().to_owned()),
        Val::Int(n) => Some(spoken(f64::from(n))),
        Val::Num(n) if n.is_finite() => Some(spoken(n)),
        // Список повторов пуст: это тоже ответ.
        Val::Str(_) if formula.starts_with("TEXTJOIN") => Some("таких нет".to_owned()),
        _ => None,
    })
}

/// «1 680», «12,5»: до сотых, без лишних нулей.
fn spoken(n: f64) -> String {
    let text = format!("{:.2}", n.abs());
    let (whole, part) = text.split_once('.').unwrap_or((&text, ""));
    let mut out = String::new();
    if n < 0.0 && text != "0.00" {
        out.push('-');
    }
    for (i, digit) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i).is_multiple_of(3) {
            out.push('\u{a0}');
        }
        out.push(digit);
    }
    let part = part.trim_end_matches('0');
    if !part.is_empty() {
        out.push(',');
        out.push_str(part);
    }
    out
}

#[cfg(test)]
mod tests {
    /// Формула из подсказки «кто повторяется» проходит проверку, иначе ответа не будет.
    #[test]
    fn the_formula_for_who_repeats_is_allowed() {
        assert!(super::safe_answer(
            r#"=TEXTJOIN(", ",TRUE,IF((COUNTIF(A2:A900,A2:A900)>1)*(MATCH(A2:A900,A2:A900,0)=ROW(A2:A900)-1),A2:A900&" ("&COUNTIF(A2:A900,A2:A900)&")",""))"#
        ));
    }

    use super::*;

    #[test]
    fn numbers_come_from_the_sheet_and_nothing_is_guessed() {
        let reply = "```{\"name\":\"answer\",\"answer\":\"Всего {{=SUM(B2:B7)}} штук\"}```";
        let text = answer_text(reply).unwrap();
        let said = fill(&text, |f| (f == "SUM(B2:B7)").then(|| spoken(1680.5)));
        assert_eq!(said.as_deref(), Some("Всего 1\u{a0}680,5 штук"));
        // Не посчиталось — ответа нет, а не дырка вместо числа.
        assert_eq!(plain_answer(&text), None);
        assert_eq!(answer_text(r#"{"name":"x","ops":[]}"#), None);
    }
}
