//! Операции → вызовы объектной модели. Только постоянные имена членов; сохранение, закрытие
//! документов, макросы и запуск чего бы то ни было отсюда не вызываются (и отсекаются в
//! [`Session::call`]). Единственное закрытие — `discard`: только для документа, созданного этим
//! же заданием, без сохранения, по явной просьбе `--office-test --close`.

use std::collections::HashMap;
use std::time::Duration;

use crate::com::{Com, ComError, Val};
#[cfg(test)]
use crate::ops::App;
use crate::patient::Hold;

mod chart;
mod run;
mod session;

pub(crate) mod deck_map;
mod deck_undo;
#[cfg(test)]
mod deck_undo_tests;
mod excel;
pub(crate) mod excel_backup;
mod excel_clean;
mod excel_data;
mod excel_edit;
mod excel_polish;
pub(crate) mod excel_review;
mod excel_shape;
mod excel_split;
mod powerpoint;
mod said;
pub(crate) mod sheet_map;
mod this_file;
mod verify;
pub(crate) mod word;
mod word_edit;
pub(crate) mod word_map;
pub(crate) mod word_markup;
pub(crate) mod word_undo;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod word_tests;
pub(crate) use chart::{chart_type, fill_chart, style_chart};
pub(crate) use excel_backup::find_book;
pub use run::{cursor_free, failed_ops, run_job, run_stream, warm};
pub(crate) use session::Session;
pub use this_file::{NOT_THAT_FILE, ThisFile, shows};

/// Копия для возврата одна на процесс: проверки, которые её трогают, идут по очереди.
#[cfg(test)]
pub(crate) fn alone() -> std::sync::MutexGuard<'static, ()> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let one = ONE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    // Каждая проверка начинает без чужой копии.
    excel_backup::forget();
    one
}

/// Члены объектной модели, которых драйвер не касается никогда.
const FORBIDDEN: [&str; 16] = [
    "Save",
    "SaveAs",
    "SaveAs2",
    "SaveCopyAs",
    "Close",
    "Quit",
    "Run",
    "Execute",
    "Delete",
    "Open",
    "VBE",
    "VBProject",
    "PrintOut",
    "SendMail",
    "FollowHyperlink",
    "ExportAsFixedFormat",
];

/// Как выполнять задание.
// Независимые переключатели одного задания, не состояния: в перечисление не складываются.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    /// Всегда новый документ.
    pub new_document: bool,
    /// Пауза между операциями, чтобы хозяин видел, как всё появляется.
    pub pause: Duration,
    /// Закрыть созданный этим заданием документ без сохранения (только проверка).
    pub discard: bool,
    /// Туда, где сейчас хозяин: таблица у курсора, слайд после текущего.
    pub in_place: bool,
    /// Хозяин прямо попросил изменить открытый документ (стили, поля, номера страниц): иначе
    /// Word только дописывает. Отмена остаётся одним шагом Ctrl+Z (запись «Альфред»).
    pub change_owner: bool,
    /// Дописать прошлое дело (таблицу Excel или презентацию) под то же «верни как было».
    pub resume: bool,
    /// Работать по карте [`deck_map::deck_map`] или [`word_map::document_map`]: только в
    /// названной ею презентации или документе, номера слайдов и абзацев из неё.
    pub deck: Option<u64>,
    /// Хозяин прямо просил удалить: без этого ничего не удаляется.
    pub may_delete: bool,
    /// Метка листа, чью карту видел мозг (см. [`crate::sheet_map`]): на другом листе хозяина
    /// ничего не меняется.
    pub place: Option<u64>,
    /// Перечитать документ Word после дела ([`Report::now`]).
    pub reread: bool,
    /// Файл, который открыло это же дело: правится только он, нового документа вместо него не
    /// заводится.
    pub file: Option<ThisFile>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            new_document: false,
            pause: Duration::from_millis(30),
            discard: false,
            in_place: false,
            change_owner: false,
            resume: false,
            deck: None,
            may_delete: false,
            place: None,
            reread: false,
            file: None,
        }
    }
}

/// Что получилось.
// Независимые признаки итога.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    /// Выполненные операции.
    pub done: usize,
    /// Неудачные: номер и причина.
    pub failed: Vec<(usize, String)>,
    /// Исправлено проверкой итога.
    pub fixed: usize,
    /// Остановлено хозяином.
    pub stopped: bool,
    /// Excel так и не освободился: дальше не писал.
    pub busy: Option<Hold>,
    /// Операция, на которой дело прервалось, легла наполовину.
    pub partial: bool,
    /// Запись оборвалась на полуслове: легла ли она, неизвестно.
    pub unclear: bool,
    /// Документ Word после дела той же картой, что видел мозг.
    pub now: Option<String>,
}

type Obj<C> = <C as Com>::Obj;
pub(crate) type Res<T> = Result<T, ComError>;

/// Цвет `#RRGGBB` → число Office (`BGR`).
pub(crate) fn rgb(hex: &str) -> i32 {
    let v = hex
        .strip_prefix('#')
        .and_then(|h| i32::from_str_radix(h, 16).ok())
        .unwrap_or(0);
    ((v & 0xff) << 16) | (v & 0xff00) | ((v >> 16) & 0xff)
}

/// Текст для ячейки листа: всё похожее на формулу, кроме проверенных формул, остаётся текстом.
pub(crate) fn literal(text: &str) -> String {
    if text.starts_with(['=', '+', '-', '@']) && !crate::ops::safe_formula(text) {
        format!("'{text}")
    } else {
        text.to_owned()
    }
}

/// Документ, в котором идёт работа.
#[allow(clippy::struct_field_names)]
pub(crate) struct Document<O> {
    pub(crate) app: O,
    pub(crate) document: O,
    /// Создан этим заданием.
    pub(crate) created: bool,
}
