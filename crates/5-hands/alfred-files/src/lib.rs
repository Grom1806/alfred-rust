//! Файлы и папки Альфреда: известные папки, индекс имён, нечёткий поиск и операции с отменой.
//!
//! Принципы:
//! - Индексируются только имена, не содержимое.
//! - Имена файлов - данные хозяина: бесплатным облачным моделям их не отправлять; `Debug`
//!   у [`Hit`] показывает лишь класс и длину имени.
//! - Удаление всегда в корзину; окончательного удаления в крейте нет.
//! - Системные пути, корни дисков и каталог Альфреда защищены, перезаписи нет ("(2)").
//! - `unsafe` только в `sys` (Win32), у каждого блока `// SAFETY:`.

mod each;
mod error;
mod folder;
mod index;
mod kind;
mod known;
mod ops;
mod pathutil;
mod query;
mod safety;
mod service;
mod shell;
#[cfg(windows)]
mod sys;
mod tidy;
#[cfg_attr(not(windows), allow(dead_code))]
mod watch;

pub use each::{
    Binned, Counted, EachDone, EachJob, EachLog, Item, MAX_EACH, Moment, Pattern, Picked, Which,
    natural,
};
pub use error::{FilesError, Refusal};
pub use folder::{Came, FolderSize, Fresh, folder_size, fresh_files};
pub use index::{BuildOptions, FileIndex, RefreshStats, default_cache_path};
pub use kind::Kind;
pub use known::{KnownFolder, default_roots};
pub use ops::{Done, FileOps, Mark, TEXT_EXTS, Undo, text_name};
pub use query::{
    Ambiguity, Clock, FileQuery, Found, Hit, Parsed, QueryParser, Sort, TimeFilter, is_file_word,
    is_folder_word, utc_offset_at,
};
pub use safety::{Guard, Role, Scope, protected_from_env};
pub use service::IndexService;
pub use shell::{Recycled, Shell, Spawn, SysShell, default_trash_dir};
pub use tidy::{Group, Sorted, groups, unfinished, unfinished_names};

#[cfg(test)]
#[allow(
    clippy::many_single_char_names,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::assert_is_empty,
    clippy::cloned_ref_to_slice_refs
)]
mod tests;
