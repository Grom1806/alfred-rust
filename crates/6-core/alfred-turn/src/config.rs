//! Настройки хода.

use alfred_domain::ProtectionLevel;
use alfred_exec::ExecConfig;

/// Сколько частей финальной фразы исполняет ход.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FinalMode {
    /// Первую часть; продолжение возвращается как `TurnReply::tail`.
    FirstClause,
    /// Все разобранные части по порядку (голос, где фразы говорят цепочкой).
    AllClauses,
}

/// Настройки движка хода.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TurnConfig {
    /// Начинать ли безопасное действие по устойчивой частичной речи.
    pub early_start: bool,
    /// Уровень защиты хозяина.
    pub protection: ProtectionLevel,
    /// Сроки исполнителя.
    pub exec: ExecConfig,
    /// Писать ли в события отметки времени по стадиям (`TurnEvent::Mark`).
    pub marks: bool,
    /// Запускать ли мозг по устойчивой частичной фразе (`Speculator`).
    pub speculate: bool,
    /// Что исполнять в финальной фразе («открой блокнот и закрой хром»). Если часть фразы уже
    /// исполнена по ходу речи, остальное исполняется всегда, независимо от режима.
    pub final_mode: FinalMode,
}

impl Default for TurnConfig {
    fn default() -> Self {
        Self {
            early_start: true,
            protection: ProtectionLevel::default(),
            exec: ExecConfig::default(),
            marks: true,
            speculate: true,
            final_mode: FinalMode::FirstClause,
        }
    }
}
