//! Строки потока `stream-json`: разбор вывода CLI и сборка ввода.
//!
//! Неизвестные типы и поля игнорируются, чтобы новые версии CLI не ломали разбор.

use base64::Engine as _;
use serde::{Deserialize, Serialize};

use crate::error::BrainError;
use crate::event::{BrainEvent, ErrorKind, TurnStats};

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Line {
    System(SystemLine),
    Assistant(AssistantLine),
    StreamEvent(StreamLine),
    Result(ResultLine),
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
struct SystemLine {
    #[serde(default)]
    subtype: String,
    #[serde(default)]
    session_id: String,
    #[serde(default)]
    model: String,
    #[serde(default)]
    claude_code_version: String,
}

#[derive(Deserialize)]
struct AssistantLine {
    #[serde(default)]
    parent_tool_use_id: Option<String>,
    message: AssistantMessage,
}

#[derive(Deserialize)]
struct AssistantMessage {
    #[serde(default)]
    model: String,
    #[serde(default)]
    content: Vec<Block>,
}

/// Так CLI подписывает своё сообщение об ошибке вместо ответа модели. Планом его слова не станут:
/// о неудаче говорит `result`.
const SYNTHETIC: &str = "<synthetic>";

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Block {
    Text {
        text: String,
    },
    ToolUse {
        id: String,
        name: String,
        input: serde_json::Value,
    },
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
struct StreamLine {
    #[serde(default)]
    parent_tool_use_id: Option<String>,
    event: StreamInner,
}

#[derive(Deserialize)]
struct StreamInner {
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(default)]
    delta: Option<Delta>,
    #[serde(default)]
    message: Option<Begun>,
}

/// Начало ответа (`message_start`).
#[derive(Deserialize, Default)]
#[serde(default)]
struct Begun {
    model: String,
    usage: Usage,
}

#[derive(Deserialize)]
struct Delta {
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(default)]
    text: String,
}

#[derive(Deserialize)]
struct ResultLine {
    #[serde(default)]
    subtype: String,
    #[serde(default)]
    is_error: bool,
    #[serde(default)]
    result: Option<String>,
    #[serde(default)]
    duration_ms: u64,
    #[serde(default)]
    num_turns: u64,
    #[serde(default)]
    usage: Option<Usage>,
}

#[derive(Deserialize, Default)]
#[allow(clippy::struct_field_names)]
struct Usage {
    #[serde(default)]
    input_tokens: u64,
    #[serde(default)]
    output_tokens: u64,
    #[serde(default)]
    cache_read_input_tokens: u64,
    #[serde(default)]
    cache_creation_input_tokens: u64,
}

impl Usage {
    /// Весь разговор, который прочитала модель.
    const fn context(&self) -> u64 {
        self.input_tokens + self.cache_read_input_tokens + self.cache_creation_input_tokens
    }
}

/// Регистронезависимое вхождение подстроки без выделения памяти (`needle` в нижнем регистре).
fn contains_ci(hay: &str, needle: &str) -> bool {
    let n = needle.as_bytes();
    hay.as_bytes()
        .windows(n.len())
        .any(|w| w.eq_ignore_ascii_case(n))
}

fn classify(subtype: &str, is_error: bool, text: &str) -> Option<ErrorKind> {
    if !is_error && subtype == "success" {
        return None;
    }
    let any = |keys: &[&str]| keys.iter().any(|k| contains_ci(text, k));
    Some(
        if any(&["rate limit", "429", "usage limit", "limit reached"]) {
            ErrorKind::RateLimited
        } else if any(&["overloaded", "529"]) {
            ErrorKind::Overloaded
        } else if any(&[
            "authentication",
            "401",
            "invalid api key",
            "not logged in",
            "/login",
            "unauthorized",
        ]) {
            ErrorKind::Auth
        } else if subtype == "error_max_turns" {
            ErrorKind::MaxTurns
        } else {
            ErrorKind::Other
        },
    )
}

/// Разбирает одну строку вывода CLI и добавляет события в `out`.
///
/// Пустая строка и неизвестный тип дают ноль событий. Сообщения субагентов
/// (`parent_tool_use_id` задан) пропускаются. При ошибке разбора текст строки
/// не сохраняется. `out` не очищается: буфер переиспользуется вызывающим.
pub fn parse_line(line: &str, line_no: u64, out: &mut Vec<BrainEvent>) -> Result<(), BrainError> {
    let line = line.trim();
    if line.is_empty() {
        return Ok(());
    }
    let parsed: Line = serde_json::from_str(line).map_err(|_| BrainError::Protocol { line_no })?;
    match parsed {
        Line::System(s) if s.subtype == "init" => out.push(BrainEvent::Ready {
            session_id: s.session_id,
            model: s.model,
            version: s.claude_code_version,
        }),
        Line::System(s) if s.subtype == "api_retry" => out.push(BrainEvent::Retry),
        Line::Assistant(a) if a.parent_tool_use_id.is_none() && a.message.model != SYNTHETIC => {
            for b in a.message.content {
                match b {
                    Block::Text { text } => out.push(BrainEvent::Text(text)),
                    Block::ToolUse { id, name, input } => {
                        out.push(BrainEvent::ToolUse { id, name, input });
                    }
                    Block::Other => {}
                }
            }
        }
        Line::StreamEvent(s) if s.parent_tool_use_id.is_none() => match s.event.kind.as_str() {
            "content_block_delta" => {
                if let Some(d) = s.event.delta.filter(|d| d.kind == "text_delta") {
                    out.push(BrainEvent::TextDelta(d.text));
                }
            }
            "message_start" => {
                if let Some(m) = s.event.message.filter(|m| !m.model.is_empty()) {
                    out.push(BrainEvent::Started {
                        model: m.model,
                        context_tokens: m.usage.context(),
                        cache_read_tokens: m.usage.cache_read_input_tokens,
                        cache_creation_tokens: m.usage.cache_creation_input_tokens,
                    });
                }
            }
            _ => {}
        },
        Line::Result(r) => {
            let u = r.usage.unwrap_or_default();
            let error_kind = classify(&r.subtype, r.is_error, r.result.as_deref().unwrap_or(""));
            out.push(BrainEvent::Done(TurnStats {
                duration_ms: r.duration_ms,
                num_turns: r.num_turns,
                input_tokens: u.input_tokens,
                output_tokens: u.output_tokens,
                cache_read_tokens: u.cache_read_input_tokens,
                cache_creation_tokens: u.cache_creation_input_tokens,
                is_error: error_kind.is_some(),
                error_kind,
            }));
        }
        _ => {}
    }
    Ok(())
}

#[derive(Serialize)]
struct UserLine<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    message: UserMessage<'a>,
}

#[derive(Serialize)]
struct UserMessage<'a> {
    role: &'static str,
    content: [TextBlock<'a>; 1],
}

#[derive(Serialize)]
struct TextBlock<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    text: &'a str,
}

/// Дописывает в `buf` строку ввода с репликой пользователя (с `\n` в конце).
pub fn encode_user(text: &str, buf: &mut Vec<u8>) -> Result<(), BrainError> {
    let line = UserLine {
        kind: "user",
        message: UserMessage {
            role: "user",
            content: [TextBlock { kind: "text", text }],
        },
    };
    serde_json::to_writer(&mut *buf, &line).map_err(|e| BrainError::Io(e.into()))?;
    buf.push(b'\n');
    Ok(())
}

#[derive(Serialize)]
struct ImageLine<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    message: ImageMessage<'a>,
}

#[derive(Serialize)]
struct ImageMessage<'a> {
    role: &'static str,
    content: Vec<Part<'a>>,
}

#[derive(Serialize)]
#[serde(untagged)]
enum Part<'a> {
    Image(ImageBlock),
    Text(TextBlock<'a>),
}

#[derive(Serialize)]
struct ImageBlock {
    #[serde(rename = "type")]
    kind: &'static str,
    source: ImageSource,
}

#[derive(Serialize)]
struct ImageSource {
    #[serde(rename = "type")]
    kind: &'static str,
    media_type: &'static str,
    data: String,
}

/// То же, что [`encode_user`], но перед текстом по порядку идут картинки JPEG.
pub fn encode_user_jpegs(text: &str, jpegs: &[&[u8]], buf: &mut Vec<u8>) -> Result<(), BrainError> {
    let image = |jpeg: &&[u8]| {
        Part::Image(ImageBlock {
            kind: "image",
            source: ImageSource {
                kind: "base64",
                media_type: "image/jpeg",
                data: base64::engine::general_purpose::STANDARD.encode(jpeg),
            },
        })
    };
    let mut content: Vec<Part<'_>> = jpegs.iter().map(image).collect();
    content.push(Part::Text(TextBlock { kind: "text", text }));
    let line = ImageLine {
        kind: "user",
        message: ImageMessage {
            role: "user",
            content,
        },
    };
    serde_json::to_writer(&mut *buf, &line).map_err(|e| BrainError::Io(e.into()))?;
    buf.push(b'\n');
    Ok(())
}

/// Дописывает в `buf` управляющий запрос `interrupt` (с `\n` в конце).
pub fn encode_interrupt(seq: u32, buf: &mut Vec<u8>) {
    // Число и фиксированный текст: экранирование не нужно.
    buf.extend_from_slice(
        format!("{{\"type\":\"control_request\",\"request_id\":\"alfred-int-{seq}\",\"request\":{{\"subtype\":\"interrupt\"}}}}\n").as_bytes(),
    );
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;

    fn parse(l: &str) -> Vec<BrainEvent> {
        let mut v = Vec::new();
        parse_line(l, 1, &mut v).unwrap();
        v
    }

    #[test]
    fn init_gives_ready() {
        let v = parse(
            r#"{"type":"system","subtype":"init","session_id":"s1","model":"claude-sonnet","tools":["Bash"],"mcp_servers":[],"claude_code_version":"2.1.304","capabilities":["interrupt_receipt_v1"]}"#,
        );
        assert_eq!(
            v,
            [BrainEvent::Ready {
                session_id: "s1".into(),
                model: "claude-sonnet".into(),
                version: "2.1.304".into()
            }]
        );
    }

    #[test]
    fn a_repeated_request_is_told_and_other_system_lines_are_not() {
        assert_eq!(
            parse(r#"{"type":"system","subtype":"api_retry","attempt":1,"max_retries":10}"#),
            [BrainEvent::Retry]
        );
        assert_eq!(
            parse(r#"{"type":"system","subtype":"status","status":"requesting"}"#),
            []
        );
    }

    #[test]
    fn the_start_of_an_answer_names_the_model_and_the_size_of_the_talk() {
        assert_eq!(
            parse(
                r#"{"type":"stream_event","event":{"type":"message_start","message":{"model":"claude-opus-5-5","usage":{"input_tokens":3,"cache_read_input_tokens":7000,"cache_creation_input_tokens":900,"output_tokens":1}}}}"#
            ),
            [BrainEvent::Started {
                model: "claude-opus-5-5".into(),
                context_tokens: 7903,
                cache_read_tokens: 7000,
                cache_creation_tokens: 900,
            }]
        );
    }

    /// «API Error: …» приходит под видом ответа: строкой плана это не станет.
    #[test]
    fn an_error_dressed_as_an_answer_is_not_text() {
        assert_eq!(
            parse(
                r#"{"type":"assistant","message":{"model":"<synthetic>","content":[{"type":"text","text":"API Error: 529 Overloaded"}]}}"#
            ),
            []
        );
    }

    #[test]
    fn assistant_text_tool_and_thinking() {
        let v = parse(
            r#"{"type":"assistant","parent_tool_use_id":null,"message":{"role":"assistant","content":[{"type":"thinking","thinking":"x"},{"type":"text","text":"Открываю"},{"type":"tool_use","id":"tu1","name":"Bash","input":{"command":"ls"}}]}}"#,
        );
        assert_eq!(v.len(), 2);
        assert_eq!(v[0], BrainEvent::Text("Открываю".into()));
        assert_eq!(
            v[1],
            BrainEvent::ToolUse {
                id: "tu1".into(),
                name: "Bash".into(),
                input: serde_json::json!({"command":"ls"})
            }
        );
    }

    #[test]
    fn subagent_message_is_skipped() {
        assert_eq!(
            parse(
                r#"{"type":"assistant","parent_tool_use_id":"tu9","message":{"content":[{"type":"text","text":"a"}]}}"#
            ),
            []
        );
    }

    #[test]
    fn partial_text_delta() {
        let v = parse(
            r#"{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"При"}},"session_id":"s1"}"#,
        );
        assert_eq!(v, [BrainEvent::TextDelta("При".into())]);
        assert_eq!(
            parse(r#"{"type":"stream_event","event":{"type":"message_start","message":{}}}"#),
            []
        );
        assert_eq!(
            parse(
                r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"input_json_delta","partial_json":"{"}}}"#
            ),
            []
        );
    }

    #[test]
    fn user_tool_result_and_unknown_are_ignored() {
        assert_eq!(
            parse(
                r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"tu1","content":"ok"}]}}"#
            ),
            []
        );
        assert_eq!(parse(r#"{"type":"brand_new_event","x":1}"#), []);
        assert_eq!(parse(r#"{"type":"control_response","response":{}}"#), []);
        assert_eq!(parse("   "), []);
    }

    #[test]
    fn success_result_stats() {
        let v = parse(
            r#"{"type":"result","subtype":"success","is_error":false,"duration_ms":1234,"num_turns":2,"result":"ok","session_id":"s1","total_cost_usd":0.01,"usage":{"input_tokens":10,"output_tokens":20,"cache_read_input_tokens":300,"cache_creation_input_tokens":5},"future_field":true}"#,
        );
        assert_eq!(
            v,
            [BrainEvent::Done(TurnStats {
                duration_ms: 1234,
                num_turns: 2,
                input_tokens: 10,
                output_tokens: 20,
                cache_read_tokens: 300,
                cache_creation_tokens: 5,
                is_error: false,
                error_kind: None
            })]
        );
    }

    #[test]
    fn rate_limit_result() {
        let v = parse(
            r#"{"type":"result","subtype":"success","is_error":true,"duration_ms":5,"num_turns":1,"result":"API Error: 429 rate_limit_error: Rate limit reached"}"#,
        );
        let BrainEvent::Done(s) = &v[0] else {
            panic!("not done")
        };
        assert!(s.is_error);
        assert_eq!(s.error_kind, Some(ErrorKind::RateLimited));
    }

    #[test]
    fn other_error_kinds() {
        let k = |l: &str| match &parse(l)[0] {
            BrainEvent::Done(s) => s.error_kind,
            _ => None,
        };
        assert_eq!(
            k(r#"{"type":"result","subtype":"success","is_error":true,"result":"Overloaded"}"#),
            Some(ErrorKind::Overloaded)
        );
        assert_eq!(
            k(
                r#"{"type":"result","subtype":"success","is_error":true,"result":"Invalid API key · Please run /login"}"#
            ),
            Some(ErrorKind::Auth)
        );
        assert_eq!(
            k(r#"{"type":"result","subtype":"error_max_turns","is_error":true}"#),
            Some(ErrorKind::MaxTurns)
        );
        assert_eq!(
            k(r#"{"type":"result","subtype":"error_during_execution"}"#),
            Some(ErrorKind::Other)
        );
    }

    #[test]
    fn garbage_is_protocol_error_without_text() {
        let mut v = Vec::new();
        let e = parse_line("{секрет", 7, &mut v).unwrap_err();
        assert!(matches!(e, BrainError::Protocol { line_no: 7 }));
        assert!(!e.to_string().contains("секрет"));
    }

    #[test]
    fn encode_shapes() {
        let mut b = Vec::new();
        encode_user("при\"вет\n", &mut b).unwrap();
        let v: serde_json::Value = serde_json::from_slice(&b).unwrap();
        assert_eq!(v["type"], "user");
        assert_eq!(v["message"]["content"][0]["text"], "при\"вет\n");
        assert_eq!(b.iter().position(|&c| c == b'\n'), Some(b.len() - 1));
        b.clear();
        encode_interrupt(3, &mut b);
        let v: serde_json::Value = serde_json::from_slice(&b).unwrap();
        assert_eq!(v["request"]["subtype"], "interrupt");
        assert_eq!(v["request_id"], "alfred-int-3");
    }
}
