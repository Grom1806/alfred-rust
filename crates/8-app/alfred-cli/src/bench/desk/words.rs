//! Слова из ответа мозга макета: то, что хозяин прочёл бы в готовом документе.

use std::fmt::Write as _;

use serde_json::Value;

/// Поля ответа, где лежит не текст, а то, как его положить.
const NOT_TEXT: [&str; 9] = [
    "op", "name", "id", "kind", "type", "color", "theme", "layout", "style",
];

/// Все слова ответа по порядку, каждый кусок своей строкой, слайды с номерами. Не JSON: пусто.
pub(in crate::bench) fn words(reply: &str) -> String {
    let from = reply.find(['{', '[']).unwrap_or(reply.len());
    let mut out = String::new();
    let mut slides = 0;
    // Мозг шлёт один объект или операции по строке: читаются подряд, до первого сломанного места.
    let all = serde_json::Deserializer::from_str(&reply[from..]).into_iter::<Value>();
    for value in all.map_while(Result::ok) {
        walk(&value, false, &mut slides, &mut out);
    }
    out
}

fn walk(value: &Value, is_slide: bool, slides: &mut usize, out: &mut String) {
    match value {
        Value::String(text) if !text.trim().is_empty() => {
            out.push_str(text.trim());
            out.push('\n');
        }
        Value::Array(all) => {
            for one in all {
                walk(one, is_slide, slides, out);
            }
        }
        Value::Object(fields) => {
            let is_added = fields.get("op").and_then(Value::as_str) == Some("add_slide");
            if is_slide || is_added {
                *slides += 1;
                let title = fields.get("title").and_then(Value::as_str);
                let _ = writeln!(out, "Слайд {slides}. {}", title.unwrap_or_default());
            }
            for (name, field) in fields {
                let is_told = *name == "title" && (is_slide || is_added);
                if !is_told && !NOT_TEXT.contains(&&**name) {
                    walk(field, name == "slides", slides, out);
                }
            }
        }
        _ => {}
    }
}
