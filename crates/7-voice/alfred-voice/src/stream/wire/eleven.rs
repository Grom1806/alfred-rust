//! ElevenLabs, WebSocket `stream-input`.
//!
//! Сверено с официальной документацией 21–23.12.2026 (страница API-reference
//! `text-to-speech/v-1-text-to-speech-voice-id-stream-input`):
//! - адрес `wss://api.elevenlabs.io/v1/text-to-speech/{voice_id}/stream-input`;
//! - query: `model_id`, `output_format` (`codec_sample_rate_bitrate`, например `pcm_16000`),
//!   `auto_mode` (по умолчанию `false`; «только для целых предложений»), `inactivity_timeout`
//!   (по умолчанию 20 с, максимум 180), `sync_alignment` (времена букв с каждой порцией звука,
//!   по умолчанию `false`);
//! - заголовок `xi-api-key`; первое сообщение `{"text": " ", "voice_settings": {...}}`;
//! - текст `{"text": "...", "flush": bool}`, конец ввода `{"text": ""}`;
//! - ответ `{"audio": "<base64>", "alignment": {...}}`, финал `{"isFinal": true}`.
//!
//! Предположено (в документации не раскрыто):
//! - в примере страницы финал назван `is_final`, а в схеме `FinalOutput` — `isFinal`;
//!   принимаем оба написания;
//! - `audio` в финальном сообщении может быть `null` или отсутствовать;
//! - сервер после финала закрывает сокет, поэтому «тёплое» соединение живёт между
//!   `begin` и первым куском, а не между репликами;
//! - ошибки приходят JSON с полем `error`/`message`; любое такое сообщение считаем отказом;
//! - при `output_format=pcm_16000` звук — PCM s16le моно 16 кГц без заголовка.

use std::borrow::Cow;

use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::json;
use tungstenite::Message;

use super::{Heard, base64};
use crate::VoiceError;
use crate::stream::config::VoiceConfig;

pub(super) fn address(base: &str, voice: &VoiceConfig, timed: bool) -> String {
    format!(
        "{base}/v1/text-to-speech/{}/stream-input?model_id={}&output_format=pcm_16000&auto_mode=true&inactivity_timeout=180{}",
        voice.voice,
        voice.model,
        if timed { "&sync_alignment=true" } else { "" }
    )
}

pub(super) fn hello(pace: u8) -> Message {
    let speed = f64::from(pace) / 100.0;
    let init = json!({
        "text": " ",
        "voice_settings": {"stability": 0.5, "similarity_boost": 0.8, "speed": speed}
    });
    Message::text(init.to_string())
}

pub(super) fn text(text: &str) -> Message {
    Message::text(json!({"text": text, "flush": true}).to_string())
}

pub(super) fn end() -> Message {
    Message::text(json!({"text": ""}).to_string())
}

/// Ответ сервера. Звук берётся прямо из принятой строки без копии: base64 одного куска
/// занимает десятки килобайт, а разбор в `Value` размножал бы его на каждом куске.
#[derive(Deserialize)]
struct Incoming<'a> {
    #[serde(borrow, default)]
    audio: Option<Cow<'a, str>>,
    #[serde(default, rename = "isFinal", alias = "is_final")]
    is_final: Option<bool>,
    #[serde(default)]
    error: Option<IgnoredAny>,
    #[serde(default)]
    message: Option<IgnoredAny>,
}

pub(super) fn read<'a>(text: &'a str, pcm: &mut Vec<u8>) -> Result<Heard<'a>, VoiceError> {
    let v = serde_json::from_str::<Incoming<'_>>(text)
        .map_err(|_| VoiceError::Transport("непонятный ответ сервера".into()))?;
    if v.error.is_some() || v.message.is_some() && v.audio.is_none() {
        // Текст ошибки сервера не копируем: в нём может оказаться эхо запроса.
        return Err(VoiceError::Rejected("сервер вернул ошибку".into()));
    }
    if let Some(b64) = v.audio.as_deref().filter(|s| !s.is_empty()) {
        base64::decode_into(b64, pcm)
            .map_err(|_| VoiceError::Transport("повреждённый звук".into()))?;
    }
    Ok(Heard {
        times: Some(text),
        is_last: v.is_final == Some(true),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_with_escaped_slash_and_both_final_spellings_parse() {
        // Сервер вправе экранировать «/» в base64: заимствованная строка тогда становится копией.
        let mut pcm = Vec::new();
        let last = read(r#"{"audio":"AA\/B","isFinal":true}"#, &mut pcm).unwrap();
        assert!(last.is_last);
        assert_eq!(pcm, [0, 15, 193]);
        assert!(!read(r#"{"is_final":false}"#, &mut pcm).unwrap().is_last);
        assert!(read(r#"{"message":"quota","error":"quota_exceeded"}"#, &mut pcm).is_err());
    }
}
