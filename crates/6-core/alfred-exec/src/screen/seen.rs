//! Окно, прочитанное для мозга. У браузера это его кнопки и поля, а со страницы только то, что сейчас
//! на экране, и все её поля ввода.
//!
//! Со страницы мозгу и раньше шло только видимое, но читалась ради него вся: в статье это тысячи мест
//! и до двух секунд. Поля ввода нужны и за краем экрана: по ним страница входа и переписка остаются
//! закрытыми.

use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use alfred_desktop::{DesktopError, UiElement, UiHands, UiQuery};
use alfred_domain::WindowRef;

use super::page::the_page;
use crate::tab_close::own_parts;

/// Прочитанное окно.
#[derive(Debug, Clone, Default)]
pub(super) struct Seen {
    pub(super) all: Vec<UiElement>,
    /// Где в `all` стоит страница браузера и с какого места идёт то, что на ней видно. `None`: окно
    /// прочитано целиком или страницы в нём нет.
    page: Option<(usize, usize)>,
}

impl From<Vec<UiElement>> for Seen {
    fn from(all: Vec<UiElement>) -> Self {
        Self { all, page: None }
    }
}

impl Seen {
    /// Страница и то, что на ней видно, если это прочли отдельно.
    pub(super) fn page(&self) -> Option<(&UiElement, &[UiElement])> {
        let (page, from) = self.page?;
        Some((self.all.get(page)?, self.all.get(from..)?))
    }
}

/// Прочитать окно не дольше `wait`; `browser`: это браузер. Отказ рук отдаётся как есть: окно
/// администратора не прочесть, сколько ни жди.
pub(super) fn read_soon(
    hands: &Arc<dyn UiHands>,
    window: WindowRef,
    wait: Duration,
    browser: bool,
) -> Result<Seen, DesktopError> {
    let (tx, rx) = mpsc::channel();
    let hands = Arc::clone(hands);
    let spawned = std::thread::Builder::new()
        .name("alfred-screen".into())
        .spawn(move || {
            let _ = tx.send(read(&hands, window, wait, browser));
        });
    if spawned.is_err() {
        return Err(DesktopError::Unavailable);
    }
    rx.recv_timeout(wait).unwrap_or(Err(DesktopError::UiBusy))
}

/// То же в этом потоке; дочитывает до конца, даже если `wait` вышел.
pub(super) fn read(
    hands: &Arc<dyn UiHands>,
    window: WindowRef,
    wait: Duration,
    browser: bool,
) -> Result<Seen, DesktopError> {
    if browser && let Some(seen) = without_unseen(hands, window, wait)? {
        return Ok(seen);
    }
    let all = hands.find(window, &UiQuery::new("", None))?;
    Ok(all.into())
}

/// Окно браузера без того, чего на странице не видно. `None`: так его сейчас не прочесть.
fn without_unseen(
    hands: &Arc<dyn UiHands>,
    window: WindowRef,
    wait: Duration,
) -> Result<Option<Seen>, DesktopError> {
    let until = Instant::now() + wait;
    let Some(mut all) = own_parts(hands.as_ref(), window)? else {
        return Ok(None);
    };
    let page = match the_page(hands, window, &all, until) {
        Ok(Some(page)) => page,
        // Страница ещё спит: спросивший прочтёт окно снова.
        Ok(None) => return Ok(Some(all.into())),
        // Их две рядом. Когда спросят, страница может быть уже одна, а поля пароля на ней здесь нет:
        // читается всё окно.
        Err(_) if Instant::now() < until => return Ok(None),
        // Срок вышел, ответа уже не ждут, а чтение всего окна заняло бы браузер ещё на секунды.
        Err(_) => return Err(DesktopError::UiBusy),
    };
    let left = until.saturating_duration_since(Instant::now());
    let inside = match hands.in_view(window, page, left) {
        Ok(inside) => inside,
        Err(DesktopError::UiUnsupported | DesktopError::ElementGone) => return Ok(None),
        Err(e) => return Err(e),
    };
    // Не видно ничего: страница ещё пуста, или браузер не говорит, что на экране.
    let at = all.iter().position(|e| e.runtime_id == page.runtime_id);
    let Some(at) = at.filter(|_| !inside.is_empty()) else {
        return Ok(None);
    };
    let from = all.len();
    all.extend(inside);
    Ok(Some(Seen {
        all,
        page: Some((at, from)),
    }))
}
