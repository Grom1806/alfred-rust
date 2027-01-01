//! Просьбы к плееру Альфреда: его собственному окну с записями хозяина. «Пауза» и «дальше» сюда не
//! относятся: их Альфред говорит любому плееру через Windows, и свой слышит их так же.

use serde::{Deserialize, Serialize};

use crate::Target;

/// Полка плеера.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shelf {
    /// Нашиды.
    Nasheeds,
    /// Коран.
    Quran,
    /// Лекции.
    Lectures,
    /// Избранное.
    Starred,
    /// Остальные записи хозяина.
    Mine,
}

/// Что сделать с плеером Альфреда.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlayerOp {
    /// Открыть окно, и сразу на полке, если её назвали.
    Open(Option<Shelf>),
    /// Включить полку, а без неё то, на чём остановились.
    Play(Option<Shelf>),
    /// Найти запись по этим словам и включить.
    Find(Target),
    /// Закрыть окно.
    Close,
    /// Подкрутить открытый плеер.
    Turn(PlayerTurn),
}

/// Что подкрутить в открытом плеере.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlayerTurn {
    /// Запись в избранное, а `false` убирает её оттуда.
    Star(bool),
    /// Скорость в процентах, 100 это обычная.
    Speed(u16),
    /// Громкость самого плеера в процентах. Громкость компьютера не меняется.
    Volume(u8),
    /// Уснуть через столько минут.
    Sleep(u16),
    /// Уснуть, когда кончится запись.
    SleepAtEnd,
    /// Больше не засыпать.
    StayAwake,
}
