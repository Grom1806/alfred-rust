//! Карман: имя, адрес, телефон, почта хозяина и коды входа из писем.
//!
//! Мозг видит метку (`[мой телефон]`, `[код от github.com]`) и говорит, в какое поле её поставить.
//! Значение выходит одной дверью: код Альфреда печатает его в поле ([`Slot::put`]). Ещё его видит сам
//! хозяин в своём окне ([`Pocket::show_owner`]). Ни `Debug`, ни ошибки, ни ответы значений не содержат.

mod age;
mod codes;
mod form;
mod label;
mod mask;
mod named;
mod pocket;
mod secret;
mod site;

pub use age::letter_age;
pub use codes::{hide_codes, speaks_of_code};
pub use form::form_asks;
pub use label::{Label, Mine, Part, Piece, Wanted};
pub use pocket::{
    AgreedCode, BadValue, CODE_LIFE, CodeOffer, FieldKind, Filled, Letter, NoCode, Offer, Page,
    Pocket, Refused, SameSite, Sender, Shelf, ShelfError, Slot, SlotError,
};
pub use secret::Secret;
pub use site::Site;
