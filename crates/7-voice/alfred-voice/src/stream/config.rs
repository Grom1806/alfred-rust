//! Какими голосами говорить: сервис, модель, голос, ключ.

use std::fmt;

/// Ключ API. В `Debug` и логах — только `***`. Читает его вызывающий, не крейт.
#[derive(Clone)]
pub struct Secret(Box<str>);

impl Secret {
    /// Обернуть ключ.
    pub fn new(key: &str) -> Self {
        Self(key.into())
    }
    pub(super) fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

/// Кто превращает текст в звук.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Service {
    /// ElevenLabs, `stream-input`.
    Eleven,
    /// Fish Audio, `tts/live`.
    Fish,
}

/// Один голос.
#[derive(Debug, Clone)]
pub struct VoiceConfig {
    /// Чей это голос.
    pub service: Service,
    /// Идентификатор голоса. Пустой: обычный голос сервиса, такой есть только у Fish Audio.
    pub voice: Box<str>,
    /// Модель.
    pub model: Box<str>,
    /// Ключ API, уходит только заголовком.
    pub key: Secret,
    /// База адреса; для тестов `ws://127.0.0.1:порт`.
    pub base: Box<str>,
}

/// Модель ElevenLabs по умолчанию: самая быстрая.
pub(super) const ELEVEN_MODEL: &str = "eleven_flash_v2_5";
/// Бесплатная модель Fish Audio, обещана до 31.12.2026. Имя должно быть точным: незнакомое сервис
/// молча заменяет платной моделью. Прежнего бесплатного, `s2.1-pro-free`, в его списке уже нет
/// (сверено 24.12.2026), поэтому запасным оно быть не может.
pub(super) const FISH_MODEL: &str = "s3-pro-free";

impl VoiceConfig {
    /// Голос ElevenLabs.
    pub fn eleven(voice: &str, key: Secret) -> Self {
        Self {
            service: Service::Eleven,
            voice: voice.into(),
            model: ELEVEN_MODEL.into(),
            key,
            base: "wss://api.elevenlabs.io".into(),
        }
    }

    /// Голос Fish Audio на бесплатной модели.
    pub fn fish(voice: &str, key: Secret) -> Self {
        Self {
            service: Service::Fish,
            voice: voice.into(),
            model: FISH_MODEL.into(),
            key,
            base: "wss://api.fish.audio".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_hides_the_key() {
        let key = Secret::new("sk-very-secret");
        let shown = format!("{:?}", VoiceConfig::fish("", key));
        assert!(!shown.contains("sk-very-secret") && shown.contains("***"));
    }
}
