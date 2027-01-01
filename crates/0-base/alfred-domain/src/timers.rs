//! Что сделать с уже поставленными таймерами и напоминаниями.

use serde::{Deserialize, Serialize};

/// Так начинается текст напоминания, которое звенит, пока его не погасят: «Будильник: таблетки».
pub const ALARM: &str = "Будильник";

/// Просьба о поставленных таймерах и напоминаниях (см. `ActionKind::Timers`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimersOp {
    /// Отменить ближайший таймер: «отмени таймер». Напоминания не трогает.
    CancelNext,
    /// Отменить все таймеры: «сними все таймеры». Напоминания не трогает.
    CancelTimers,
    /// Отменить всё: «отмени все напоминания». Возвращает «верни как было».
    CancelAll,
    /// Сколько осталось до ближайшего: «сколько осталось на таймере».
    Remaining,
    /// Сколько их поставлено: «какие у меня напоминания».
    List,
    /// Секундомер.
    Watch(WatchOp),
}

/// Что сделать с секундомером.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WatchOp {
    /// Пустить; остановленный идёт дальше.
    Start,
    /// Остановить и назвать время.
    Stop,
    /// Назвать время, не останавливая.
    Read,
    /// Сбросить на ноль.
    Reset,
}

impl TimersOp {
    /// Стирает ли просьба поставленное.
    #[must_use]
    pub const fn cancels(self) -> bool {
        matches!(
            self,
            Self::CancelNext | Self::CancelTimers | Self::CancelAll
        )
    }
}
