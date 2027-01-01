//! Мастерская: лист и инструменты открытой программы, какими их видит мастерство.

use crate::canvas::Bitmap;
use crate::plan::ScreenPt;
use crate::run::{CHUNK, DrawIo, Stop, woke_up};
use crate::scene::Rgb;

/// Чем кончилось взятие инструмента.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Took {
    /// Инструмент в руке.
    Yes,
    /// Не нажался.
    No,
    /// Программа ответила окном или замолчала: дальше нажимать нельзя.
    Trouble,
}

/// Программа с листом.
pub trait Studio {
    /// Мышь и экран.
    fn io(&mut self) -> &mut dyn DrawIo;
    /// Подписи инструментов, которые можно испытать.
    fn tools(&mut self) -> Vec<Box<str>>;
    /// Взять инструмент по подписи.
    fn take(&mut self, name: &str) -> Took;
    /// Цела ли программа после незнакомого инструмента: отвечает, вопросов нет.
    fn healthy(&mut self) -> bool;
    /// Впереди ли окно этой же программы.
    fn own_front(&mut self) -> bool;
    /// Поставить толщину значением ползунка.
    fn width(&mut self, value: i32) -> bool;
    /// Отменить последнее действие.
    fn undo(&mut self) -> bool;
    /// Взять цвет. Инструмент в руке после этого другой.
    fn color(&mut self, c: Rgb) -> bool;
    /// На месте ли лист: тот же масштаб, краски видны.
    fn sheet_in_place(&mut self) -> bool;
    /// Отметить ход опыта в журнале пробы.
    fn note(&mut self, what: &str);
    /// Показать лист после опыта `what`: для пробы, в обычной работе ничего.
    fn show(&mut self, what: &str, sheet: &Bitmap);
    /// Отменён ли ход.
    fn cancelled(&self) -> bool;
}

/// Почему дальше нельзя, если нельзя.
pub(crate) fn halted(studio: &mut dyn Studio) -> Option<Stop> {
    if studio.cancelled() {
        return Some(Stop::Cancelled);
    }
    studio.io().interrupted()
}

/// Провести текущим инструментом по точкам экрана. Одна точка — щелчок.
///
/// # Errors
/// [`Stop`]: вмешался хозяин, ушло окно, отмена, программа молчит.
pub(crate) fn pull(studio: &mut dyn Studio, pts: &[ScreenPt], pause: u64) -> Result<(), Stop> {
    let Some((first, rest)) = pts.split_first() else {
        return Ok(());
    };
    if let Some(stop) = halted(studio) {
        return Err(stop);
    }
    if !studio.io().press(*first) {
        studio.io().release();
        return Err(studio.io().interrupted().unwrap_or(Stop::Io));
    }
    let mut out = Ok(());
    for chunk in rest.chunks(CHUNK) {
        if !studio.io().drag(chunk) {
            out = Err(studio.io().interrupted().unwrap_or(Stop::Io));
            break;
        }
        studio.io().pause_ms(pause);
        if let Some(stop) = halted(studio) {
            out = Err(stop);
            break;
        }
    }
    // Кнопка отпускается при любом исходе.
    studio.io().release();
    out?;
    match studio.io().responsive() {
        Some(ms) if ms > 40 => studio.io().pause_ms(ms.min(250)),
        Some(_) => {}
        None if woke_up(studio.io()) => {}
        None => return Err(Stop::Hung),
    }
    Ok(())
}
