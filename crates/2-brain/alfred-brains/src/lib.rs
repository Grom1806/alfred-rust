//! Любой мозг для Альфреда.
//!
//! Слово хозяина 21.12: «если нет подписки `Claude` или `ChatGPT`, другая модель должна уметь всё
//! руками самого Альфреда, максимально легко, даже локальная». Поэтому мозг только пишет строки
//! плана (`alfred-plan`), а инструменты Claude Code и Codex выключены; руки свои.
//!
//! - [`Brain`]: общий типаж; события те же `alfred_claude::BrainEvent`.
//! - Провайдеры: [`ClaudeCli`], [`CodexCli`], [`OpenAiCompatible`], [`AnthropicApi`].
//! - [`TieredBrain`]: простое быстрой модели, сложное и сбои главной; [`RaceBrain`]: гонка подписок.
//! - [`BrainRouter`]: порядок, откат в том же ходу, отдых после лимита, приватность.
//! - [`PromptBuilder`] и [`repair_line`]: лёгкий промпт и починка ответов малых моделей.
//!
//! Тексты хозяина, ответы и ключи не логируются. Ключи читаются из переменной окружения,
//! имя которой дано в настройках, и нигде не хранятся.

pub mod anthropic;
pub mod brain;
pub mod claude;
pub mod codex;
pub mod error;
pub mod eye;
pub mod fake;
pub mod gate;
mod http;
pub mod openai;
pub mod prompt;
pub mod race;
pub mod repair;
pub mod router;
pub mod second_look;
mod spend;
pub mod sse;
mod stream;
pub mod tier;
pub mod tiered;

pub use anthropic::{AnthropicApi, AnthropicConfig};
pub use brain::{Brain, BrainRequest, ModelInfo, ScreenText, Trust};
pub use claude::{ClaudeCli, ClaudeCliConfig, direct};
pub use codex::{CodexCli, CodexConfig};
pub use error::ModelError;
pub use eye::{EyeStyle, LocalEye, Seen};
pub use gate::{ESCALATE_WORD, FAST_NOTE, GateOut, LineKind, PlanGate, classify_line};
pub use http::{fetch, post};
pub use openai::{OpenAiCompatible, OpenAiConfig};
pub use prompt::{
    HEARD_NOTE, HandGroup, LOCAL_BUDGET_TOKENS, PromptBuilder, SCREEN_NOTE, estimate_tokens,
};
pub use race::RaceBrain;
pub use repair::{repair_line, repair_text};
pub use router::{
    BIG_ANSWER_TOKENS, BrainRouter, Clock, ProviderKind, RoutedEvent, SystemClock, default_order,
    order_providers,
};
pub use second_look::{Look, Picture, look_twice};
pub use spend::add_spent;
pub use tier::Tier;
pub use tiered::{FAST_DEADLINE, TierCounts, TieredBrain};
