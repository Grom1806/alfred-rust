//! Просьбы к окнам Альфреда: собрать своё, показать прежнее, закрыть, сменить вид. К окнам других
//! программ это не относится, для них есть [`crate::WindowCmd`].

use serde::{Deserialize, Serialize};

use crate::Target;

/// Какое из окон Альфреда.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pane {
    /// Плеер.
    Player,
    /// «Мои данные»: что хозяин вписал о себе сам. Видит их только он.
    Mine,
    /// Своё окно с этим именем.
    Own(Target),
    /// То, которое открыли последним: «сделай окно темнее».
    Last,
}

/// Что сделать с окнами Альфреда.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PaneOp {
    /// Собрать окно по описанию, а окно с тем же именем переделать на месте. Описание это JSON, и
    /// разбирает его само окно: новая часть окна не меняет ни протокола, ни этого места.
    Build(Target),
    /// Показать окно, которое уже было.
    Show(Pane),
    /// Закрыть это окно, а без имени все окна Альфреда.
    Close(Option<Pane>),
    /// Сменить вид. Вид это тоже JSON, а без него окно снова обычное.
    Dress(Pane, Option<Target>),
    /// Сделать в окне то, что хозяин сделал бы рукой: нажать, отметить, дописать, пустить таймер,
    /// подвинуть само окно. Дела это тоже JSON, и разбирает их окно, см. `alfred-panes/src/deed.rs`.
    Do(Pane, Target),
}
