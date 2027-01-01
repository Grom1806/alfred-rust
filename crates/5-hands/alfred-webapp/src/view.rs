//! Снять устройство открытой страницы через браузер Альфреда.

use std::thread::sleep;
use std::time::Duration;

use alfred_web::{Browser, TabId, WebError};

use crate::model::Page;
use crate::platform::Platforms;
use crate::probe;

/// Сколько раз перечитываем страницу, пока она грузится или перерисовывается.
const SETTLE_TRIES: u32 = 6;
/// Пауза между чтениями.
const SETTLE_STEP: Duration = Duration::from_millis(80);
/// Страница, в которой меньше элементов, ещё не нарисована.
const MIN_ELEMENTS: u32 = 12;

/// Снять страницу во вкладке. Если она ещё грузится (индикаторы, почти пустая), ждём недолго.
///
/// `values` читает значения полей: только на своей учебной площадке.
///
/// # Errors
/// Браузер не ответил или ответ не разобран.
pub fn snapshot<B: Browser + ?Sized>(
    b: &mut B,
    tab: &TabId,
    plats: &Platforms,
    values: bool,
) -> Result<Page, WebError> {
    let script = probe::script(&plats.globals(), values);
    let mut last = None;
    for i in 0..SETTLE_TRIES {
        let raw = b.eval(tab.as_str(), &script)?;
        let page = Page::parse(&raw).map_err(WebError::Protocol)?;
        let settled = page.busy == 0 && page.count >= MIN_ELEMENTS;
        last = Some(page);
        if settled {
            break;
        }
        if i + 1 < SETTLE_TRIES {
            sleep(SETTLE_STEP);
        }
    }
    last.ok_or(WebError::Protocol("нет снимка"))
}
