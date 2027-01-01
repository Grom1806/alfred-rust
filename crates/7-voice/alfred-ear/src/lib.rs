//! Слух потоком (рычаги 1 и 7 STREAMING-PLAN). Крейт не знает ни микрофона, ни модели:
//! звук приходит срезами `i16` (16 кГц, моно), распознаватель подключается через [`Recognizer`].
//! На выходе события [`EarEvent`]: начало речи, частичный текст (с пометкой «устойчив»),
//! конец речи и финальная фраза. Устойчивый кусок идёт в `TurnEngine::handle_partial`.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::assert_is_empty))]

mod clean;
mod ear;
mod error;
#[cfg(any(test, feature = "fake"))]
mod fake;
mod floor;
#[cfg(feature = "gigastt")]
mod gigastt;
#[cfg(any(test, feature = "smart-turn"))]
mod mel;
mod numbers;
mod recognizer;
#[cfg(any(feature = "smart-turn", feature = "second-ear"))]
mod runtime;
mod second;
#[cfg(feature = "smart-turn")]
mod smart_turn;
#[cfg(feature = "second-ear")]
mod spare;
mod stabilizer;
mod turn_judge;
mod vad;

pub use clean::{CleanConfig, Cleaner};
pub use ear::{Ear, PREROLL};
pub use error::EarError;
#[cfg(any(test, feature = "fake"))]
pub use fake::FakeRecognizer;
#[cfg(feature = "gigastt")]
pub use gigastt::{
    GigaVersion, GigasttConfig, GigasttRecognizer, GigasttServer, GigasttServerConfig, serve_args,
};
pub use recognizer::Recognizer;
pub use second::{Pending, SecondRecognizer, WhisperHttp};
#[cfg(feature = "smart-turn")]
pub use smart_turn::SmartTurn;
#[cfg(feature = "second-ear")]
pub use spare::{SpareEar, SpareFiles};
pub use stabilizer::{EarEvent, Stabilizer};
#[cfg(any(test, feature = "fake"))]
pub use turn_judge::FixedJudge;
pub use turn_judge::{JUDGE_WINDOW, TurnJudge, TurnPolicy};
pub use vad::{EndOfTurn, FRAME, FRAME_MS, VadConfig, VadEvent};
