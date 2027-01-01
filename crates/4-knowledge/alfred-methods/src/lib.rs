//! Приёмы: что именно было сделано, а не куда нажато и в какую ячейку записано.
//!
//! Мозг один раз выполнил просьбу операциями над таблицей. [`learn`] требует, чтобы каждое
//! значение в этих операциях объяснилось: столбец назван хозяином, это новый столбец сразу за
//! таблицей, строка шапки, все строки данных, слово или число из просьбы. Объяснённое становится
//! ролью, и [`Method::bind`] выписывает те же операции для другой таблицы: с другим порядком
//! столбцов, другим числом строк, другими названиями. Модель при этом не нужна.
//!
//! Не объяснилось хоть что-то, значит, приёма нет ([`Refuse`]): число могло прийти из самих
//! данных, а строка быть выбрана по содержимому. При повторе неоднозначность тоже отказ
//! ([`Miss`]), дело идёт обычным путём через мозг.
//!
//! Крейт чистый: не знает ни Excel, ни защиты. Операции на входе и выходе те же, что пишет мозг,
//! поэтому все их проверки остаются у исполнителя. Значений ячеек здесь нет ни на входе, ни в
//! сохранённом приёме.
//!
//! Мысль «записывать программу, а не нажатия, и держать только проверенное» из `PreAct`
//! (arXiv 2606.17929); вывод ролей по происхождению значений свой.

#![cfg_attr(test, allow(clippy::unwrap_used))]

mod book;
mod compose;
mod experience;
mod formula;
mod method;
mod phrase;
mod sketch;
mod table;
mod vocabulary;
mod window;

pub use book::{Book, CHOOSE_SYSTEM, Chosen, Learned};
pub use compose::{CHOOSE_PARTS_SYSTEM, Part, Plan, Step, Walk};
pub use experience::{Case, Deed, Diary, End, Experience, HIDDEN, Tried, Trip, WORK};
pub use method::{Method, Miss, Refuse, learn};
pub use sketch::{Expanded, Flaw, Sketches, USE_SYSTEM};
pub use table::{Column, Kind, Table};
pub use window::{Done, Label, Scene, Unfit, Way, Ways};
