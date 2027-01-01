//! Зрение без модели.
//!
//! Карта кнопок (`alfred-app-maps`) говорит, чем программа управляется, но не что лежит на её листе.
//! Здесь по пикселям окна находится холст ([`area`]) и объекты на нём ([`segment`]): место,
//! размер, цвет, форма. Имена программ не нужны, видеокарта и сеть тоже. Два снимка дают разницу
//! ([`changes`]): что именно появилось, исчезло или сдвинулось после шага. Для мозга, который смотрит
//! на снимок, нажимаемое нумеруется ([`marks`]).
//!
//! Текст на холсте здесь не читается: видно лишь, что в этом месте надпись. Крейт чистый,
//! снимок приносит вызывающий.

pub mod area;
pub mod changes;
pub mod dark;
pub mod describe;
pub mod label;
pub mod marks;
mod place;
pub mod segment;

pub use area::{canvas_area, snug};
pub use changes::{Change, changes};
pub use dark::dark_inside;
pub use describe::{describe, look_at, luma_at};
pub use label::Label;
pub use marks::{numbered, shrink, spots};
pub use place::clear_at;
pub use segment::{Canvas, Color, Form, Frame, Item, look};
