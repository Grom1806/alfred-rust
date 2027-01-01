//! Живой голосовой цикл одной цепью: звук → слух → ход → речь (рычаги 7 и 10 STREAMING-PLAN).
//!
//! Крейт не знает ни микрофона, ни динамика: кадры приходят по каналу ([`AudioIn`]),
//! речь уходит в [`alfred_voice::Tts`]. Платформенная склейка (WASAPI) добавляется снаружи.
//! Один токен отмены на ход: перебивание, «стоп» и барж-ин отменяют его, а `Speaker`
//! по тому же токену гасит синтез. Исполняется только голос хозяина.

#![cfg_attr(test, allow(clippy::unwrap_used))]

mod addressing;
#[cfg(feature = "brain")]
mod ahead;
mod audio;
#[cfg(feature = "brain")]
mod brain;
#[cfg(feature = "brain")]
mod chunks;
mod event;
mod fast_end;
mod front;
mod hearing;
mod hint;
mod hold;
mod listen;
mod lively;
mod looks;
mod manner;
mod notes;
#[cfg(feature = "brain")]
mod own_words;
#[cfg(feature = "brain")]
mod prompt;
mod repeat;
mod ring;
#[cfg(feature = "brain")]
mod shelf;
#[cfg(feature = "brain")]
mod spec;
mod stop;
// Без мозга беседы не бывает: считать нечего.
#[cfg_attr(not(feature = "brain"), allow(dead_code))]
mod talk;
#[cfg(feature = "brain")]
mod teller;
#[cfg(feature = "brain")]
mod turn;
mod voice_loop;

pub use addressing::AddressingConfig;
pub use audio::{AudioFrame, AudioIn};
#[cfg(feature = "brain")]
pub use brain::{Brain, Prepared, ScreenSource};
#[cfg(feature = "brain")]
pub use chunks::RouterChunks;
pub use event::LoopEvent;
pub use hearing::{CLARIFY_WINDOW, CORRECTION_WINDOW, Hearing, SECOND_WAIT};
pub use hint::set_partial_hint;
pub use lively::{Ask, Came, LIVELY_SYSTEM, Lively};
pub use looks::{Looks, Part};
#[cfg(feature = "brain")]
pub use prompt::{PromptSource, StaticPrompt, screen_text};
pub use ring::{Around, Horn, Ring, RingNews, RingWhat};
pub use stop::is_stop_phrase;
pub use voice_loop::{CodeOf, CodePane, Notice, VoiceLoop};
