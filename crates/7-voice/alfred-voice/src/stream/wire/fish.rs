//! Fish Audio, WebSocket `/v1/tts/live`. Кадры двоичные, MessagePack.
//!
//! Сверено с официальной документацией 24.12.2026 (docs.fish.audio, WebSocket TTS Live и журнал
//! изменений 2–8.12.2026):
//! - адрес `wss://api.fish.audio/v1/tts/live`, заголовки `Authorization: Bearer <ключ>` и `model`;
//! - `{"event": "start", "request": {...}}`: `text` пустой, `format` `pcm`, `sample_rate`,
//!   `latency`, `reference_id` (без него обычный голос), `prosody.speed` 0.5–2;
//! - `{"event": "text", "text": "..."}`, `{"event": "flush"}` озвучивает накопленное сразу,
//!   `{"event": "stop"}` кончает ввод;
//! - ответ `{"event": "audio", "audio": <байты>}`, в конце `{"event": "finish", "reason":
//!   "stop" | "error"}`, отказ `{"event": "error", "error": "..."}`, а если речей слишком много
//!   сразу, в нём есть и `max_concurrency`;
//! - ни модель, ни списание сервис в ответах не называет;
//! - у бесплатных моделей `latency: "low"` принимается, но работает как `balanced`.
//!
//! Модели здесь: `s1`, `s2-pro`, `s2.1-pro`, `drama-3`, `s3-pro` и бесплатная `s3-pro-free`. Имя шлём
//! всегда: без него или с незнакомым сервис берёт платную `s3-pro`.

use serde::{Deserialize, Serialize};
use tungstenite::Message;

use super::{Heard, transport};
use crate::VoiceError;

/// Что мы шлём.
#[derive(Serialize)]
#[serde(tag = "event", rename_all = "lowercase")]
enum Say<'a> {
    Start { request: Request<'a> },
    Text { text: &'a str },
    Flush,
    Stop,
}

#[derive(Serialize)]
struct Request<'a> {
    text: &'a str,
    format: &'a str,
    sample_rate: u32,
    latency: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    reference_id: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    prosody: Option<Prosody>,
}

#[derive(Serialize)]
struct Prosody {
    speed: f64,
}

fn frame(say: &Say<'_>) -> Result<Message, VoiceError> {
    let bytes = rmp_serde::to_vec_named(say).map_err(|e| transport(&e))?;
    Ok(Message::binary(bytes))
}

pub(super) fn hello(voice: &str, pace: u8) -> Result<Message, VoiceError> {
    frame(&Say::Start {
        request: Request {
            text: "",
            format: "pcm",
            sample_rate: 16_000,
            latency: "low",
            reference_id: Some(voice).filter(|v| !v.is_empty()),
            prosody: (pace != 100).then(|| Prosody {
                speed: f64::from(pace) / 100.0,
            }),
        },
    })
}

pub(super) fn text(text: &str) -> Result<Vec<Message>, VoiceError> {
    // Слова в квадратных скобках для модели указание, как говорить, а не речь.
    let plain = text.replace(['[', ']'], " ");
    Ok(vec![
        frame(&Say::Text { text: &plain })?,
        frame(&Say::Flush)?,
    ])
}

pub(super) fn end() -> Result<Message, VoiceError> {
    frame(&Say::Stop)
}

/// Что шлют нам. Звук берётся из принятого кадра без копии.
#[derive(Deserialize)]
struct Incoming<'a> {
    event: &'a str,
    #[serde(borrow, default)]
    audio: Option<&'a [u8]>,
    #[serde(borrow, default)]
    reason: Option<&'a str>,
    /// Отказ из-за слишком многих речей сразу: сколько их можно.
    #[serde(default)]
    max_concurrency: Option<u32>,
}

pub(super) fn read<'a>(frame: &[u8], pcm: &mut Vec<u8>) -> Result<Heard<'a>, VoiceError> {
    let v: Incoming<'_> = rmp_serde::from_slice(frame)
        .map_err(|_| VoiceError::Transport("непонятный ответ сервера".into()))?;
    pcm.extend_from_slice(v.audio.unwrap_or_default());
    if v.max_concurrency.is_some() {
        return Err(VoiceError::Status(429));
    }
    // Текст ошибки сервера не копируем: в нём может оказаться эхо запроса.
    if v.event == "error" || v.event == "finish" && v.reason == Some("error") {
        return Err(VoiceError::Rejected("сервер вернул ошибку".into()));
    }
    Ok(Heard {
        times: None,
        is_last: v.event == "finish",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_busy_service_is_not_a_refused_key() {
        #[derive(Serialize)]
        struct Refused {
            event: &'static str,
            error: &'static str,
            #[serde(skip_serializing_if = "Option::is_none")]
            max_concurrency: Option<u32>,
        }
        let answer = |max_concurrency| {
            let refused = Refused {
                event: "error",
                error: "Concurrency limit exceeded",
                max_concurrency,
            };
            read(&rmp_serde::to_vec_named(&refused).unwrap(), &mut Vec::new())
        };
        assert_eq!(answer(Some(5)), Err(VoiceError::Status(429)));
        assert!(matches!(answer(None), Err(VoiceError::Rejected(_))));
    }
}
