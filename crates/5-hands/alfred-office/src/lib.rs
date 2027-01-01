//! Родной драйвер Office: Альфред не вставляет картинку, а создаёт настоящие редактируемые
//! объекты `PowerPoint`, Word и Excel через их объектную модель, по одному на глазах хозяина.
//!
//! - [`ops`]: словарь операций и строгая проверка. Мозг может только то, что в нём есть: ни
//!   макросов, ни кода, ни ссылок, ни путей к файлам, ни сохранения и закрытия.
//! - [`com`]: узкий типаж вызовов объектной модели; настоящий COM живёт в `alfred-windows`.
//! - [`drive`]: операции → вызовы. Документы хозяина не сохраняются и не закрываются.
//! - [`ending`]: чем кончился ответ мозга и куда встают исправления.
//! - [`sample`]: пробные задания для `alfred --office-test`.

// Плоский разбор словаря по операциям; x, y, w, h — обычные имена геометрии.
#![allow(clippy::too_many_lines, clippy::many_single_char_names)]
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

mod answer;
pub mod asked;
pub mod bench;
mod calendar;
pub mod com;
mod contrast;
pub mod drive;
pub mod ending;
mod layouts;
mod numbers;
pub mod ops;
pub mod patient;
pub mod pdf;
mod places;
mod proven;
mod quick;
mod quick_slides;
mod reread;
mod same_request;
pub mod sample;
mod unfinished;

pub use answer::{answer_text, plain_answer, sheet_answer};
pub use com::{Com, ComError, Val};
pub use drive::deck_map::{DeckMap, deck_map};
pub use drive::excel_backup::{
    RestoreError, forget, forget_keepsakes, forget_left, has_fresh, has_left, other_name,
    read_only, restore, restore_trace, sweep, table_id, take_fresh, take_left, width_only,
};
pub use drive::excel_review::review;
pub use drive::sheet_map::{job_map, sheet_map};
pub use drive::word::NUMBERING;
pub use drive::word_map::{NO_PICTURES, document_map};
pub use drive::word_undo::{is_document, restore_document, take_fresh_document};
pub use drive::{
    NOT_THAT_FILE, Options, Report, ThisFile, cursor_free, failed_ops, run_job, run_stream, shows,
    warm,
};
pub use ops::{
    App, Op, OpsError, Spec, Stream, Verdict, mend, parse_reply, parse_verdict, wants_change,
    wants_delete, wants_new,
};
pub use patient::{Hold, Patient, verdict};
pub use pdf::{
    SaveAs, SaveRequest, SavedFile, Source, save_document, save_itself, save_request,
    speaks_of_saving, wants_copy, wants_pdf, wants_pdf_too, wants_save, without_save,
};
pub use proven::proven_column;
pub use quick::quick;
pub use quick_slides::{SlideDeed, slides_asked};
pub use reread::{changed, contents};
pub use same_request::{Added, Begun, same_request};
pub use sample::sample;
pub use unfinished::{
    Unfinished, forget_unfinished, has_unfinished, keep_unfinished, take_unfinished,
};
