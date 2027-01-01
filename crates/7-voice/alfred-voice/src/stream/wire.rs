//! Язык сервиса: адрес, заголовки и сообщения. Остальной синтезатор сервисов не различает.

mod base64;
mod eleven;
mod fish;

use tungstenite::Message;
use tungstenite::client::IntoClientRequest;
use tungstenite::handshake::client::Request;
use tungstenite::http::HeaderValue;

use super::config::{Service, VoiceConfig};
use crate::VoiceError;

/// Что пришло от сервиса. Сам звук ложится в отдельный буфер.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Heard<'a> {
    /// Ответ, в котором названы времена букв.
    pub(super) times: Option<&'a str>,
    /// Звука больше не будет.
    pub(super) is_last: bool,
}

fn transport(e: &impl std::fmt::Display) -> VoiceError {
    VoiceError::Transport(e.to_string().into())
}

/// Запрос соединения. Ключ идёт только заголовком и помечен закрытым. `timed`: со звуком нужны
/// времена букв.
pub(super) fn request(voice: &VoiceConfig, timed: bool) -> Result<Request, VoiceError> {
    // В адрес и заголовки не должно попасть лишнего.
    let is_plain = |s: &str, more: &[u8]| {
        s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b) || more.contains(&b))
    };
    let named = !voice.voice.is_empty() || voice.service == Service::Fish;
    if !named
        || voice.model.is_empty()
        || !is_plain(&voice.voice, b"")
        || !is_plain(&voice.model, b".")
    {
        return Err(VoiceError::Rejected(
            "недопустимый идентификатор голоса или модели".into(),
        ));
    }
    let secret = |text: &str| {
        let mut value = HeaderValue::from_str(text)
            .map_err(|_| VoiceError::Rejected("ключ содержит недопустимые символы".into()))?;
        value.set_sensitive(true);
        Ok(value)
    };
    let base = voice.base.trim_end_matches('/');
    let open = |address: String| {
        address
            .as_str()
            .into_client_request()
            .map_err(|e| transport(&e))
    };
    Ok(match voice.service {
        Service::Eleven => {
            let mut req = open(eleven::address(base, voice, timed))?;
            let key = secret(voice.key.expose())?;
            req.headers_mut().insert("xi-api-key", key);
            req
        }
        Service::Fish => {
            let mut req = open(format!("{base}/v1/tts/live"))?;
            let key = secret(&format!("Bearer {}", voice.key.expose()))?;
            let model = HeaderValue::from_str(&voice.model).map_err(|e| transport(&e))?;
            req.headers_mut().insert("authorization", key);
            req.headers_mut().insert("model", model);
            req
        }
    })
}

/// Первое сообщение: как говорить. `pace`: скорость в процентах от обычной.
pub(super) fn hello(voice: &VoiceConfig, pace: u8) -> Result<Message, VoiceError> {
    match voice.service {
        Service::Eleven => Ok(eleven::hello(pace)),
        Service::Fish => fish::hello(&voice.voice, pace),
    }
}

/// Кусок текста, который сервис озвучит сразу, не дожидаясь следующего.
pub(super) fn text(service: Service, text: &str) -> Result<Vec<Message>, VoiceError> {
    match service {
        Service::Eleven => Ok(vec![eleven::text(text)]),
        Service::Fish => fish::text(text),
    }
}

/// Текста больше не будет.
pub(super) fn end(service: Service) -> Result<Message, VoiceError> {
    match service {
        Service::Eleven => Ok(eleven::end()),
        Service::Fish => fish::end(),
    }
}

/// Разобрать ответ; звук дописывается в `pcm`.
pub(super) fn read<'a>(
    service: Service,
    message: &'a Message,
    pcm: &mut Vec<u8>,
) -> Result<Heard<'a>, VoiceError> {
    match (service, message) {
        (Service::Eleven, Message::Text(t)) => eleven::read(t, pcm),
        (Service::Fish, Message::Binary(b)) => fish::read(b, pcm),
        _ => Ok(Heard::default()),
    }
}

#[cfg(test)]
mod tests {
    use super::super::config::Secret;
    use super::*;

    #[test]
    fn the_key_goes_by_a_header_and_names_are_checked() {
        let key = Secret::new("k-1");
        let eleven = request(&VoiceConfig::eleven("v_1", key.clone()), true).unwrap();
        assert_eq!(
            eleven.uri(),
            "wss://api.elevenlabs.io/v1/text-to-speech/v_1/stream-input?model_id=eleven_flash_v2_5&output_format=pcm_16000&auto_mode=true&inactivity_timeout=180&sync_alignment=true"
        );
        assert!(eleven.headers()["xi-api-key"].is_sensitive());
        let fish = request(&VoiceConfig::fish("", key.clone()), true).unwrap();
        assert_eq!(fish.uri(), "wss://api.fish.audio/v1/tts/live");
        assert_eq!(fish.headers()["authorization"], "Bearer k-1");
        assert!(fish.headers()["authorization"].is_sensitive());
        assert_eq!(fish.headers()["model"], "s3-pro-free");
        for bad in ["a/../b", "..", ""] {
            assert!(request(&VoiceConfig::eleven(bad, key.clone()), false).is_err());
        }
        assert!(request(&VoiceConfig::fish("a b", key), false).is_err());
        assert!(request(&VoiceConfig::fish("", Secret::new("k\r\nx: y")), false).is_err());
    }
}
