//! Режим `--voice`: микрофон → слух `GigaAM` → ход → живой голос. Только Windows.

use std::path::PathBuf;
#[cfg(not(all(windows, feature = "voice")))]
use std::process::ExitCode;

/// Параметры голосового режима, разобранные из командной строки.
#[cfg_attr(not(all(windows, feature = "voice")), allow(dead_code))]
#[derive(Clone)]
pub(crate) struct VoiceOpts {
    pub(crate) show_events: bool,
    pub(crate) use_brain: bool,
    /// Порядок мозгов через запятую (уже проверен разбором флагов).
    pub(crate) brain_order: String,
    pub(crate) journal: Option<PathBuf>,
    pub(crate) gigastt: Option<PathBuf>,
    pub(crate) gigastt_models: Option<PathBuf>,
    pub(crate) voice_id: Option<String>,
    pub(crate) old_alfred: Option<PathBuf>,
    /// Клавиша вызова; `off` выключает.
    pub(crate) call_key: Option<String>,
    /// Показывать лицо, если `alfred-matter` лежит рядом.
    pub(crate) face: bool,
}

/// Без Windows (или без функции `voice`) звука нет: одна честная строка и успешный выход.
#[cfg(not(all(windows, feature = "voice")))]
pub(crate) fn run(_opts: &VoiceOpts) -> ExitCode {
    crate::setup::out::print_line("голосовой режим есть только на Windows")
}

/// `--voice-key` там, где голоса нет.
#[cfg(not(all(windows, feature = "voice")))]
pub(crate) fn voice_key(_word: &str) -> ExitCode {
    crate::setup::out::print_line("голосовой режим есть только на Windows")
}

/// `--voice-speed` там, где голоса нет.
#[cfg(not(all(windows, feature = "voice")))]
pub(crate) fn voice_speed(_opts: &VoiceOpts) -> ExitCode {
    crate::setup::out::print_line("голосовой режим есть только на Windows")
}

#[cfg(all(windows, feature = "voice"))]
pub(crate) use live::{run, russian, say, start_server, voice_key, voice_speed};

#[cfg(all(windows, feature = "voice"))]
mod live;
