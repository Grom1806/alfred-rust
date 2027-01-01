//! Ход целиком: фраза → намерение → защита → исполнитель → ответ и события.
//!
//! Крейт склеивает остальные: [`TurnEngine`] берёт текст и источник ([`TurnInput`]),
//! разбирает его кодом, спрашивает защиту, при «можно» вызывает исполнитель и собирает
//! [`TurnReply`]. Ранний старт по частичной речи живёт в `early` и использует тот же путь.

mod about_me;
mod agenda;
mod amend;
#[cfg(feature = "brain")]
mod brain_stream;
mod by_code;
mod check;
mod checkpoint;
mod config;
mod corrected;
mod early;
mod engine;
mod error_ask;
mod experience;
mod explore_cmd;
mod hear;
mod input;
mod judge;
mod last_word;
mod later;
mod leaves;
mod mail_code;
mod marks;
mod my_data;
mod own_name;
mod own_windows;
mod pages;
mod past;
mod picture;
mod place;
mod plan;
mod provenance;
mod reply;
mod reply_ui;
mod reply_wait;
mod reply_world;
mod rest;
mod safety_about;
mod safety_cmd;
mod sign_in;
mod smart;
#[cfg(feature = "brain")]
mod speculate;
mod study_cmd;
#[cfg(feature = "brain")]
mod tokens;
mod trial_log;
mod unfinished;

pub use alfred_intent::AppListing;
#[cfg(feature = "brain")]
pub use brain_stream::{BrainChunks, BrainOutcome};
pub use check::{Looked, StepCheck};
pub use checkpoint::{Checkpoint, Resume, is_finish_phrase, is_resume_phrase};
pub use config::{FinalMode, TurnConfig};
pub use early::PartialKind;
pub use engine::{HeadStart, QUESTION_STALE, TurnEngine, is_consent_answer, is_yes};
pub use hear::{CloseEnd, Probe};
pub use input::{HALF_DONE, TurnInput, TurnReply, heard_from_web};
pub use judge::{Asked, AskedJudge, Listed};
pub use leaves::LeafNews;
pub use mail_code::{CodeCard, CodeClick, CodeRow};
pub use own_name::{is_own_name, unnamed};
pub use plan::{
    LOST, MAX_PLAN_ACTIONS, MAX_ROUNDS, PlanReply, Rounds, ShowReply, ShowTask, TalkEnd, TalkReply,
};
pub use reply::STILL_DOING;
pub use rest::Rest;
pub use smart::SkillRun;
#[cfg(feature = "brain")]
pub use speculate::{Decision, SpecStats, Speculator};
pub use study_cmd::{STUDY_OFF, STUDY_UNSAVED};
#[cfg(feature = "brain")]
pub use tokens::{attach_tokens, tokens_event};

// Фасад: потребителям хода не нужно знать про крейт исполнителя.
pub use alfred_app_maps::MapStore;
pub use alfred_exec::{
    ActiveTab, Alarm, Built, CancelToken, Clock, FakeSettings, FakeSystem, InWindow, IntentLog,
    MASTERY_FILE, ManualClock, MemoryIntentLog, NoSound, OpenWindow, OwnName, OwnPlayer,
    OwnWindows, Phrase, Played, ScreenBuilt, Shown, Sign, SystemClock, SystemSettings, Unclear,
};
pub use alfred_knowledge::leaf;
pub use alfred_methods::Diary;
pub use alfred_pages::PageBook;
pub use alfred_plan::{CUT, ShowLine, ShowReader, may_explain, wonders};
pub use alfred_plan_cache::{Learned, SkillBook};

/// Фразы ответов кода, как они написаны в нём: «Открыл {name}.». Собирает `build.rs`.
pub const REPLY_SHAPES: &[&str] = include!(concat!(env!("OUT_DIR"), "/reply_shapes.rs"));
