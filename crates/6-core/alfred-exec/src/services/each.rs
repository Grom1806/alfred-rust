//! Итог большого дела: одно и то же с каждым файлом папки.

use std::fmt;

use alfred_domain::BinSet;
use alfred_web::ForeignText;

use super::UndoFn;

/// Что делали с каждым файлом.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EachVerb {
    /// Переносили.
    Moved,
    /// Копировали.
    Copied,
    /// Переименовывали.
    Renamed,
    /// Выписывали в таблицу.
    Tabled,
    /// Убирали в Корзину.
    Binned,
}

/// Счёт большого дела для хозяина и мозга. Нули не называются.
#[derive(Clone, PartialEq, Eq)]
pub struct EachTold {
    /// Что делали.
    pub verb: EachVerb,
    /// Сколько файлов подошло под условие.
    pub total: usize,
    /// Со сколькими сделано.
    pub done: usize,
    /// Сколько уже было как надо.
    pub ready: usize,
    /// У скольких нет даты съёмки: остались как были.
    pub undated: usize,
    /// Сколько не поддалось: заняты, защищены или не читаются.
    pub failed: usize,
    /// Сколько не взято: качаются, лежат только в облаке или, судя по имени, с паролями.
    pub skipped: usize,
    /// Скольким досталось «(2)», потому что имя было занято.
    pub twins: usize,
    /// До скольких не дошло.
    pub left: usize,
    /// Хозяин сказал «стоп».
    pub stopped: bool,
    /// Первый сделанный: было и стало.
    pub example: Option<(Box<str>, Box<str>)>,
    /// Имя новой таблицы.
    pub table: Option<Box<str>>,
    /// В скольких документах не нашлось хотя бы одной подписи.
    pub blank: usize,
    /// В скольких у подписи несколько разных значений: взято первое.
    pub unsure: usize,
    /// Сколько изменилось между счётом и «да»: их не тронули.
    pub changed: usize,
    /// Посчитано для Корзины и ждёт «да»; ничего ещё не тронуто.
    pub waits: Option<BinSet>,
    /// Имена посчитанных, первые по порядку. Дали их сайты: только хозяину, вслух и на экран.
    pub names: ForeignText,
}

/// Имена это данные хозяина: печатаются только числа.
impl fmt::Debug for EachTold {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EachTold")
            .field("verb", &self.verb)
            .field("total", &self.total)
            .field("done", &self.done)
            .field("failed", &self.failed)
            .field("left", &self.left)
            .finish_non_exhaustive()
    }
}

impl EachTold {
    /// Пустой счёт.
    #[must_use]
    pub fn new(verb: EachVerb) -> Self {
        Self {
            verb,
            total: 0,
            done: 0,
            ready: 0,
            undated: 0,
            failed: 0,
            skipped: 0,
            twins: 0,
            left: 0,
            stopped: false,
            example: None,
            table: None,
            blank: 0,
            unsure: 0,
            changed: 0,
            waits: None,
            names: ForeignText::default(),
        }
    }

    /// Что вышло не со всеми, через запятую; пусто, если вышло со всеми.
    #[must_use]
    pub fn missed(&self) -> String {
        let reading = self.verb == EachVerb::Tabled;
        [
            (self.undated, "без даты съёмки, остались на месте"),
            (
                self.failed,
                if reading {
                    "не прочитались"
                } else {
                    "заняты или защищены"
                },
            ),
            (self.changed, "изменились после счёта, не тронул"),
            (self.blank, "без нужной подписи, там пусто"),
            (self.unsure, "с разными значениями, взял первое"),
            (self.skipped, "пропустил"),
            (self.left, "не дошёл, остались как были"),
        ]
        .into_iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, what)| format!("{what}: {n}"))
        .collect::<Vec<_>>()
        .join("; ")
    }
}

/// Большое дело и его отмена одним шагом.
pub struct EachDone {
    /// Счёт.
    pub told: EachTold,
    /// Как отменить; `None`, если ничего не тронуто.
    pub undo: Option<UndoFn>,
}
