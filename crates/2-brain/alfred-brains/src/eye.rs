//! Локальный глаз: маленькая модель на этом же компьютере показывает точку на снимке окна.
//!
//! Мозг знает, что нажать, глаз знает, где это. Снимок не покидает компьютер: адрес сервера
//! принимается только локальный (`127.0.0.1`, `::1`, `localhost`), редиректов клиент не знает.
//! Формат запроса у каждой модели свой, взят из примеров её авторов; ответ у всех один: тысячные
//! доли ширины и высоты снимка.

use std::time::{Duration, Instant};

use alfred_claude::BrainEvent;
use base64::Engine as _;
use serde_json::{Value, json};

use crate::error::ModelError;
use crate::http::Url;
use crate::openai::OpenAiDecoder;
use crate::stream::{HttpCall, SseHandle};

/// Ответ это два числа: длиннее незачем.
const MAX_TOKENS: u32 = 32;
/// Шаг ожидания: так часто проверяется отмена.
const STEP: Duration = Duration::from_millis(50);

/// Как спрашивать модель.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EyeStyle {
    /// Семейство UI-Venus: ответ `[x,y]`, отказ `[-1,-1]`.
    Venus,
    /// Семейство Holo: ответ `{"x":…,"y":…}` по схеме.
    Holo,
}

/// Что ответил глаз.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Seen {
    /// Точка в тысячных долях снимка.
    At(u16, u16),
    /// Модель ответила, что такого на снимке нет.
    Absent,
}

/// Локальный глаз. Сеть не трогается до [`LocalEye::point`].
pub struct LocalEye {
    url: Url,
    style: EyeStyle,
}

impl LocalEye {
    /// Глаз по адресу вида `http://127.0.0.1:8081/v1`.
    ///
    /// # Errors
    /// Адрес не разобрался или ведёт не на этот компьютер.
    pub fn new(base_url: &str, style: EyeStyle) -> Result<Self, ModelError> {
        let mut url = Url::parse(base_url)?;
        // Имя в адрес превращает система, и файл hosts может увести его наружу.
        if url.host == "localhost" {
            "127.0.0.1".clone_into(&mut url.host);
        }
        if matches!(url.host.as_str(), "127.0.0.1" | "::1") {
            Ok(Self { url, style })
        } else {
            Err(ModelError::BadUrl)
        }
    }

    /// Где на снимке `target`. `None`: сервер молчит, ответ непонятен, отмена или вышло время.
    pub fn point(
        &self,
        jpeg: &[u8],
        target: &str,
        wait: Duration,
        cancelled: &dyn Fn() -> bool,
    ) -> Option<Seen> {
        let target = clean(target);
        let text = match self.style {
            EyeStyle::Venus => format!(
                "Output the center point of the position corresponding to the following \
                 instruction: \n{target}. \n\nThe output should just be the coordinates of a \
                 point, in the format [x,y]. Additionally, if the task is infeasible (e.g., the \
                 task is not related to the image), the output should be [-1,-1]."
            ),
            EyeStyle::Holo => format!(
                "Localize an element on the GUI image according to the provided target. Output \
                 a click position. Target: {target}"
            ),
        };
        let as_json = self.style == EyeStyle::Holo;
        parse(&self.ask(&body(jpeg, &text, as_json), wait, cancelled)?)
    }

    /// Есть ли `target` на снимке вообще. Указывая точку, модель почти никогда не говорит «нет»,
    /// на прямой вопрос отвечает честнее. Невнятный ответ это «нет». `None`: ответа нет.
    pub fn has(
        &self,
        jpeg: &[u8],
        target: &str,
        wait: Duration,
        cancelled: &dyn Fn() -> bool,
    ) -> Option<bool> {
        let text = format!(
            "Is there an element on this screenshot that does exactly this: {}? Answer with one \
             word: yes or no.",
            clean(target)
        );
        let reply = self.ask(&body(jpeg, &text, false), wait, cancelled)?;
        Some(
            reply
                .trim()
                .trim_end_matches('.')
                .eq_ignore_ascii_case("yes"),
        )
    }

    /// Один вопрос и весь ответ на него.
    fn ask(&self, body: &Value, wait: Duration, cancelled: &dyn Fn() -> bool) -> Option<String> {
        let deadline = Instant::now() + wait;
        let mut handle = SseHandle::default();
        let call = HttpCall {
            url: self.url.clone(),
            path: "/chat/completions",
            headers: Vec::new(),
            body: body.to_string(),
        };
        handle.launch(call, OpenAiDecoder::default()).ok()?;
        let mut reply = String::new();
        while Instant::now() < deadline && !cancelled() {
            match handle.next(STEP) {
                Some(BrainEvent::TextDelta(t) | BrainEvent::Text(t)) => reply.push_str(&t),
                Some(BrainEvent::Done(s)) if !s.is_error => return Some(reply),
                Some(BrainEvent::Done(_) | BrainEvent::Closed) => return None,
                _ => {}
            }
        }
        None
    }
}

fn clean(target: &str) -> &str {
    target.trim().trim_end_matches('.')
}

/// Вопрос о снимке. `as_json`: ответ обязан быть точкой по схеме.
fn body(jpeg: &[u8], text: &str, as_json: bool) -> Value {
    let picture = base64::engine::general_purpose::STANDARD.encode(jpeg);
    let mut body = json!({
        "model": "eye",
        "stream": true,
        "temperature": 0,
        "max_tokens": MAX_TOKENS,
        "chat_template_kwargs": {"enable_thinking": false},
        "messages": [{"role": "user", "content": [
            {"type": "image_url",
             "image_url": {"url": format!("data:image/jpeg;base64,{picture}")}},
            {"type": "text", "text": text},
        ]}],
    });
    if as_json {
        let axis = json!({"type": "integer", "minimum": 0, "maximum": 1000});
        body["response_format"] = json!({"type": "json_schema", "json_schema": {
            "name": "click",
            "schema": {
                "type": "object",
                "properties": {"x": axis, "y": axis},
                "required": ["x", "y"],
            },
        }});
    }
    body
}

/// `[412, 87]` или `{"x":412,"y":87}` целиком: ничего другого за ответ не принимаем.
fn parse(reply: &str) -> Option<Seen> {
    let (x, y) = match serde_json::from_str::<Value>(reply.trim()).ok()? {
        Value::Array(a) if a.len() == 2 => (a[0].as_i64()?, a[1].as_i64()?),
        Value::Object(o) => (o.get("x")?.as_i64()?, o.get("y")?.as_i64()?),
        _ => return None,
    };
    if (x, y) == (-1, -1) {
        return Some(Seen::Absent);
    }
    let axis = |v: i64| u16::try_from(v).ok().filter(|v| *v <= 1000);
    Some(Seen::At(axis(x)?, axis(y)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stream::testserver::serve;

    #[test]
    fn picture_never_leaves_this_computer() {
        for far in [
            "http://192.168.0.7:8081/v1",
            "https://api.example.com/v1",
            "http://127.0.0.1.example.com/v1",
            "http://localhost.example.com/v1",
        ] {
            assert!(LocalEye::new(far, EyeStyle::Venus).is_err(), "{far}");
        }
        assert!(LocalEye::new("http://127.0.0.1:8081/v1", EyeStyle::Holo).is_ok());
    }

    #[test]
    fn asks_the_local_server_and_reads_the_point() {
        let piece = |t: &str| {
            format!("data: {{\"choices\":[{{\"delta\":{{\"content\":\"{t}\"}}}}]}}\n\n")
                .into_bytes()
        };
        let (base, seen) = serve(
            "HTTP/1.1 200 OK",
            vec![piece("[41"), piece("2,87]"), b"data: [DONE]\n\n".to_vec()],
        );
        let eye = LocalEye::new(&format!("{base}/v1"), EyeStyle::Venus)
            .unwrap_or_else(|_| unreachable!());
        let got = eye.point(
            &[1, 2, 3],
            "кнопка «Сохранить».",
            Duration::from_secs(5),
            &|| false,
        );
        assert_eq!(got, Some(Seen::At(412, 87)));
        let asked = seen
            .recv_timeout(Duration::from_secs(1))
            .unwrap_or_default();
        assert!(asked.contains("data:image/jpeg;base64,AQID"));
        assert!(asked.contains("кнопка «Сохранить». "));
    }

    #[test]
    fn only_a_whole_clear_answer_counts() {
        assert_eq!(parse(" {\"x\": 5, \"y\": 1000}\n"), Some(Seen::At(5, 1000)));
        assert_eq!(parse("[-1,-1]"), Some(Seen::Absent));
        for bad in ["", "[1,2,3]", "[1001,5]", "[-1,5]", "вижу [4,5]", "[4.5,5]"] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }
}
