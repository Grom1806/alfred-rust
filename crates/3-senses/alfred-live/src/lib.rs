//! Живое зеркало окна: «что изменилось», а не «прочитай всё заново».
//!
//! Сегодня любое событие UI Automation только прибавляет единицу к общему поколению, и снимок окна
//! (до 2000 элементов) строится целиком. Здесь событие несёт адрес узла и вид перемены,
//! поток событий складывает их в ограниченную очередь со слиянием повторов, а [`Mirror`]
//! перечитывает только затронутые поддеревья и отдаёт [`WindowDelta`].
//!
//! Крейт не знает про Windows: чтение узла идёт через типаж [`Reader`]. На Windows его
//! реализует рука UI Automation, и читать она обязана через `tree_gate`, как всякое чтение дерева.

#![cfg_attr(
    test,
    allow(clippy::unwrap_used, clippy::panic, clippy::cast_possible_truncation)
)]

mod feed;
mod key;
mod mirror;
pub mod sim;

pub use feed::{ChangeFeed, ChangeKind, Drained, Pending};
pub use key::NodeKey;
pub use mirror::{FragNode, Fragment, Mirror, NodeData, NodeInfo, ReadError, Reader, WindowDelta};
