//! Сколько голос думает над фразой. Звук остаётся в памяти, динамик не нужен.

use std::thread;
use std::time::{Duration, Instant};

use super::sink::length;
use super::{StreamTts, VecSink, VoiceConfig};
use crate::{Manner, Tts as _, VoiceError};

/// Дольше этого одну фразу не ждут.
const LIMIT: Duration = Duration::from_secs(20);

/// Времена одной фразы.
#[derive(Debug, Clone, Copy)]
pub struct Speed {
    /// Сколько открывалась связь.
    pub connect: Duration,
    /// От текста до первого звука.
    pub first: Duration,
    /// От текста до последнего звука.
    pub whole: Duration,
    /// Сколько фраза звучит.
    pub sound: Duration,
}

/// Сказать фразу одним этим голосом. Связь открывают за `ahead` до текста, как в живой речи.
pub fn measure(voice: VoiceConfig, text: &str, ahead: Duration) -> Result<Speed, VoiceError> {
    let sink = VecSink::default();
    let mut tts = StreamTts::new(vec![voice], Manner::default(), sink.clone());
    let began = Instant::now();
    tts.begin()?;
    let connect = began.elapsed();
    thread::sleep(ahead);
    let asked = Instant::now();
    tts.speak_chunk(text)?;
    tts.end()?;
    let sounding = tts.sound_probe();
    while sounding.as_ref().and_then(|p| p()) == Some(true) && asked.elapsed() < LIMIT {
        thread::sleep(Duration::from_millis(2));
    }
    let whole = asked.elapsed();
    if let Some(e) = tts.take_error() {
        return Err(e);
    }
    let first = tts
        .first_audio_after()
        .ok_or_else(|| VoiceError::Rejected("звука не было".into()))?;
    Ok(Speed {
        connect,
        first,
        whole,
        sound: length(sink.data().len()),
    })
}
