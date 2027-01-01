//! Лист урока: интерфейс программы и итог исполнения плана.

use super::{Expect, Picture};

/// Как прошёл план.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Steps {
    /// Шагов в плане.
    pub total: usize,
    /// Исполнено.
    pub done: usize,
    /// Из них состояние прочитано заново и совпало.
    pub proven: usize,
}

/// Свой чистый лист в настоящей программе.
pub trait Sheet {
    /// Исполнить строки плана.
    fn run(&mut self, plan: &str) -> Steps;
    /// Картинка листа. `None`: снять нельзя.
    fn picture(&mut self) -> Option<Picture>;
    /// Подождать, чтобы второй снимок чистого листа застал курсор в другой фазе.
    fn blink(&mut self);
    /// Следа пока не видно: подождать перерисовки дольше обычного. Зовётся только тогда.
    fn linger(&mut self);
    /// Отменить последнее действие.
    fn undo(&mut self) -> bool;
    /// В скольких местах листа программа сама показывает ровно эти слова. `None`: не прочитать.
    /// Спрашивается только о словах, которые Альфред напечатал сам.
    fn count(&mut self, _words: &[String]) -> Option<usize> {
        None
    }
    /// Верен ли итог по словам самой программы. `None`: такого она не показывает.
    fn holds(&mut self, _what: Expect) -> Option<bool> {
        None
    }
    /// Прочитать обязательный итог не удалось. Такая проба не участвует в отборе.
    fn unread(&mut self, _what: Expect) {}
    /// Способ исполнен, но итог не тот: что именно, для мозга и отчёта.
    fn wrong(&mut self, _what: Expect) {}
    /// Способ исполнен, а следа нет: что при этом видели, числами. Нужно только отчёту.
    fn no_trace(&mut self, _seen: String) {}
    /// Время по монотонным часам, мс.
    fn now_ms(&self) -> u64;
    /// Не пора ли уступить компьютер хозяину.
    fn interrupted(&mut self) -> bool;
}
