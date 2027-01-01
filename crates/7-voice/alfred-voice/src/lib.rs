//! Речь потоком (рычаг 6 STREAMING-PLAN): текст мозга режется на предложения
//! и сразу уходит в синтезатор, не дожидаясь конца ответа. Крейт не знает
//! ни сокета, ни звукового устройства: транспорт подключается через [`Tts`].

#![cfg_attr(test, allow(clippy::unwrap_used))]

mod aloud;
mod cache;
mod chunker;
mod error;
#[cfg(any(test, feature = "fake"))]
mod fake;
mod manner;
mod speaker;
mod tts;

pub use aloud::{Tongue, aloud, tongue};
pub use cache::{DEFAULT_CAP, MAX_ENTRY, PhraseCache, is_stock};
pub use chunker::{Chunk, FIRST_MIN, MAX_CHUNK, SentenceChunker};
pub use error::VoiceError;
#[cfg(any(test, feature = "fake"))]
pub use fake::{FakeTts, TtsCall};
pub use manner::{Manner, MannerStep};
pub use speaker::Speaker;
pub use tts::{Silencer, SoundProbe, Sounds, Tts};

#[cfg(feature = "stream")]
pub mod stream;
