//! Урок в настоящей программе: способы придумывает мозг по подписям карты, а годность решает
//! проба. Способ это короткий план из действий внутри окна; оценка складывается из исполненных
//! шагов, крепких доказательств и того, изменилась ли картинка листа.

use crate::skill::Expect;

use alfred_domain::{Reversibility, command_risk};

use crate::cause::Cause;
use crate::practice::{Drill, Trial};
use crate::skill::Skill;

/// Способов на умение.
pub const MAX_WAYS: usize = 3;
/// Шагов в способе.
const MAX_STEPS: usize = 12;
/// Знаков в строке способа.
const MAX_LINE: usize = 160;
/// Разница яркости, которую видно глазом, пока шум листа не измерен.
const SHADE: u8 = 12;
/// Ширина текстового курсора на самом крупном масштабе экрана, пикселей.
const CARET: usize = 8;
/// Порог яркости не ниже этого, даже на листе без шума.
const SHADE_FLOOR: u8 = 8;
/// Запас сверх измеренного шума.
const SHADE_MARGIN: u8 = 4;
/// Больше такого шумом уже не считается: иначе не заметить и настоящий след.
const SHADE_CEIL: u8 = 48;
/// Уже этого изменившаяся полоска на чистом листе — мигающий курсор, а не шум.
const CARET_CEIL: usize = 24;
/// Полоса вдоль края рамки выделения: сама линия и её квадратики, пикселей.
const RIM: usize = 10;
/// Не дальше этого от пути мыши лежит линия: программы сглаживают её и рисуют тоньше курсора.
const REACH: usize = 6;
/// Рамка меньше этого слишком мала, чтобы судить о ней.
const MIN_FRAME: usize = 80;
/// Отмен подряд, после которых ничего не изменилось: отменять больше нечего.
const SETTLED: usize = 2;

use self::plan_text::{moved, swapped, typed, types, yes};

mod picture;
mod plan_text;
mod run;
mod sheet;
#[cfg(test)]
mod tests;
mod ways;

pub use self::picture::*;
pub use self::run::*;
pub use self::sheet::*;
pub use self::ways::*;
