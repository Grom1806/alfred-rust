//! Руки внутри программ для Windows: [`alfred_desktop::UiHands`] поверх UI Automation.
//!
//! Каждый вызов уходит в рабочий поток (см. [`crate::pool`]), а вызывающий ждёт ответ с
//! пределом времени. Если вызов завис (модальный «Сохранить изменения?»), он остаётся
//! доделываться в фоне, вызывающий получает [`InvokeOutcome::TimedOut`] и идёт дальше,
//! а следующие команды берут другой поток. Свободного нет — команда не начинается вовсе
//! ([`DesktopError::UiBusy`]), чтобы не выполниться потом, когда её уже никто не ждёт. Такое же
//! нажатие, пока первое не вернулось, второй раз не отправляется.
//!
//! Свой предел у самого UI Automation (обычные 20 с) здесь нарочно не урезан: он обрывает
//! ожидание, а не нажатие, и кнопка, открывшая окно с вопросом, выглядела бы сорванной.
//!
//! Фокус не воруем. Единственное исключение, которого здесь нет: набор клавиш в поле без
//! `ValuePattern` потребовал бы `SetFocus`; такие поля отдают [`DesktopError::UiUnsupported`].
//! Печать «напечатай …» идёт отдельно (`Desktop::type_text`, `SendInput` по Unicode в окно
//! впереди); здесь только чтение значения поля в фокусе, чтобы проверить, что текст появился.

#[cfg(any(windows, test))]
use alfred_desktop::DesktopError;

#[cfg(windows)]
mod observe;
#[cfg(not(windows))]
mod stubs;
#[cfg(windows)]
mod ui;
#[cfg(windows)]
pub(crate) use ui::{window_reads, window_sources};

#[cfg(windows)]
use std::sync::LazyLock;
#[cfg(windows)]
use std::time::Duration;

#[cfg(windows)]
use alfred_domain::WindowRef;

#[cfg(windows)]
use crate::desktop::WindowsDesktop;
#[cfg(windows)]
use crate::pool::Pool;
#[cfg(any(windows, test))]
use crate::pool::PoolFail;
#[cfg(windows)]
use crate::sys::{FIND_BUDGET, Uia, UiaFail};

/// Запас сверх бюджета обхода на передачу задачи и ответ.
#[cfg(windows)]
const FIND_MARGIN: Duration = Duration::from_millis(100);

/// Живую программу с большим окном ждём до этого срока: тысячи элементов за секунду не читаются.
#[cfg(windows)]
const PATIENT: Duration = Duration::from_secs(5);

/// Чтение окна `hwnd` в потоке рук: обычный срок `budget`, а пока система не считает окно
/// зависшим, до [`PATIENT`]. Само окно не спрашиваем: занятое нашим же чтением, оно промолчит.
#[cfg(windows)]
fn reading<R, F>(hwnd: u64, budget: Duration, job: F) -> Result<R, DesktopError>
where
    R: Send + 'static,
    F: FnOnce(&Uia) -> Result<R, UiaFail> + Send + 'static,
{
    let alive = || !crate::sys::responsive::hung(hwnd);
    POOL.run_while(budget + FIND_MARGIN, PATIENT, alive, move |uia| {
        job(uia).map_err(uia_error)
    })
    .map_err(pool_error)?
}

/// Чтение того, что в фокусе. Дольше обычного срока не ждём: это последняя проверка перед вводом,
/// и за секунды ожидания хозяин успел бы перейти в другое окно.
#[cfg(windows)]
fn reading_focus<R, F>(job: F) -> Result<R, DesktopError>
where
    R: Send + 'static,
    F: FnOnce(&Uia) -> Result<R, UiaFail> + Send + 'static,
{
    POOL.run(FIND_BUDGET + FIND_MARGIN, move |uia| {
        job(uia).map_err(uia_error)
    })
    .map_err(pool_error)?
}

/// Имя элемента под точкой экрана; `None`: пароль или нет имени.
#[cfg(windows)]
pub(crate) fn element_name_at(x: i32, y: i32) -> Result<Option<String>, DesktopError> {
    reading_focus(move |uia| uia.name_at(x, y))
}

/// Общий набор потоков рук на процесс: `WindowsDesktop` остаётся копируемым и без состояния.
#[cfg(windows)]
static POOL: LazyLock<Pool<Uia>> = LazyLock::new(|| Pool::new(Uia::new));

/// Чтение содержимого идёт своим потоком, по одному: обход всего окна не отменить, и зависшая
/// программа не должна занимать потоки рук.
#[cfg(windows)]
static CONTENT_POOL: LazyLock<Pool<Uia>> = LazyLock::new(|| Pool::single(Uia::for_content));

#[cfg(any(windows, test))]
/// Отказ набора потоков → ошибка рабочего стола (для поиска; у действий `Timeout` не ошибка).
pub(crate) fn pool_error(f: PoolFail) -> DesktopError {
    match f {
        PoolFail::Timeout | PoolFail::Busy => DesktopError::UiBusy,
        PoolFail::Dead => DesktopError::Unavailable,
    }
}

#[cfg(windows)]
impl WindowsDesktop {
    /// Где на экране поле с фокусом и всё окно `window`. `None`: в фокусе не редактор текста.
    ///
    /// # Errors
    /// Фокус или окно не прочитать.
    pub fn focused_field(
        &self,
        window: WindowRef,
    ) -> Result<Option<(alfred_desktop::UiRect, alfred_desktop::UiRect)>, DesktopError> {
        reading_focus(move |uia| uia.focused_field(window.handle))
    }

    /// В скольких местах области `area` окна стоит ровно один из этих текстов (именем или
    /// значением). Сравнивает сама система: другие тексты окна сюда не попадают.
    ///
    /// # Errors
    /// Окно не прочитать.
    pub fn count_text(
        &self,
        window: WindowRef,
        texts: &[String],
        area: alfred_desktop::UiRect,
    ) -> Result<usize, DesktopError> {
        let texts = texts.to_vec();
        reading(window.handle, FIND_BUDGET, move |uia| {
            uia.count_text(window.handle, &texts, area)
        })
    }
}

#[cfg(windows)]
pub(crate) fn uia_error(f: UiaFail) -> DesktopError {
    match f {
        UiaFail::WindowGone => DesktopError::WindowGone,
        UiaFail::ElementGone => DesktopError::ElementGone,
        UiaFail::Unsupported | UiaFail::Silent => DesktopError::UiUnsupported,
        UiaFail::Disabled => DesktopError::Refused(alfred_desktop::SWITCHED_OFF),
        UiaFail::Refused => DesktopError::ValueRefused,
        UiaFail::Guarded => {
            DesktopError::Refused("дерево этого окна не читается: программа от этого зависает")
        }
        UiaFail::Private => DesktopError::Refused(alfred_desktop::OWN_PRIVATE),
        UiaFail::Unavailable => DesktopError::Unavailable,
    }
}

#[cfg(any(windows, test))]
/// Результат действия: срок вышел → `TimedOut` (вызов продолжается в фоне), занятость → ошибка.
pub(crate) fn action_result(
    r: Result<Result<alfred_desktop::InvokeOutcome, DesktopError>, PoolFail>,
) -> Result<alfred_desktop::InvokeOutcome, DesktopError> {
    match r {
        Ok(inner) => inner,
        Err(PoolFail::Timeout) => Ok(alfred_desktop::InvokeOutcome::TimedOut),
        Err(other) => Err(pool_error(other)),
    }
}

#[cfg(windows)]
impl WindowsDesktop {
    /// Живое зеркало окна (`ALFRED_LIVE=1`): что изменилось с прошлого вызова и сколько узлов
    /// для этого прочитано. Те же отказы и тот же поток, что у `content`. Флаг выключен —
    /// `Unavailable`, и вызывающий читает окно прежним способом.
    ///
    /// # Errors
    /// Окно самого Альфреда или с повышенными правами, занятый поток чтения, окно под запретом.
    pub fn live_refresh(
        &self,
        window: WindowRef,
        deadline: Duration,
    ) -> Result<alfred_live::WindowDelta, DesktopError> {
        if window.pid == std::process::id() {
            return Err(DesktopError::Refused("окно самого Альфреда"));
        }
        if crate::sys::is_elevated(window.pid) {
            return Err(DesktopError::Refused(alfred_desktop::ELEVATED));
        }
        let r = CONTENT_POOL.run(deadline + FIND_MARGIN, move |uia| {
            uia.live_refresh(window.handle).map_err(uia_error)
        });
        r.map_err(pool_error)?
    }
}

#[cfg(all(test, windows))]
mod windows_tests {
    use super::*;
    use alfred_desktop::{Desktop, UiHands, UiQuery, UiRole};
    use alfred_domain::AppId;

    /// Находит пункт меню «Файл»/«File» открытого Блокнота. НЕ нажимает его.
    #[test]
    #[ignore = "нужен открытый Блокнот; только ищет, ничего не нажимает"]
    fn finds_notepad_file_menu() {
        let desk = WindowsDesktop::new();
        let app = AppId::new("notepad").unwrap_or_else(|| unreachable!());
        let Some(win) = desk.find_app(&app).ok().and_then(|w| w.first().copied()) else {
            return;
        };
        let mut hits = Vec::new();
        for name in ["файл", "file"] {
            let q = UiQuery::new(name, Some(UiRole::MenuItem));
            hits.extend(desk.find(win, &q).unwrap_or_default());
        }
        assert!(!hits.is_empty(), "меню «Файл» не найдено");
    }
}

#[cfg(test)]
mod tests;
