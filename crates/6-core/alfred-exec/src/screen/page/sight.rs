//! Страница браузера картинкой: где она в окне и можно ли её снять.
//!
//! Пропускает её та же проверка, что и слова страницы ([`Executor::page_seen`]): частное окно, вход,
//! личный сайт и попытка теста закрыты, почту и переписку открывает просьба о них. Сверх неё закрыты
//! банк, оплата и любое поле пароля, что бы ни разрешала таблица защиты: их картинкой хозяин не
//! отдавал.

use alfred_app_maps::pay_path;
use alfred_desktop::{Desktop, UiElement, UiRect};
use alfred_domain::{Guard, WindowRef};

use super::address::{Address, password_field, within};
use super::{PageGate, WAKE_SCREEN};
use crate::screen::{ELEMENTS_WAIT, browser_soon};
use crate::{Clock, Executor, IntentLog};

/// Страница, которую можно снять.
pub(crate) struct PageSight {
    gate: PageGate,
    /// Её место на экране.
    pub(crate) area: UiRect,
    /// Элементы на ней, без неё самой.
    pub(crate) inside: Vec<UiElement>,
    /// Окошки самого браузера поверх неё: «Сохранить пароль?», поиск по странице.
    pub(crate) over: Vec<UiRect>,
}

impl PageSight {
    /// На странице почта или переписка.
    pub(crate) const fn letters(&self) -> bool {
        self.gate.letters
    }
}

impl<D: Desktop, C: Clock, L: IntentLog> Executor<D, C, L> {
    /// Страница в окне браузера `window`. `None`: снимать её нельзя или её ещё нет.
    pub(in crate::screen) fn page_sight(&self, window: WindowRef) -> Option<PageSight> {
        let hands = self.hands.as_ref()?;
        let told = self.told.as_ref().map(|(told, _)| &**told);
        let leave = self.leave_in(Some(window), told);
        let title = self.title_to_read(window, leave).ok()?;
        let seen = browser_soon(hands, window, ELEMENTS_WAIT);
        let seen = self.awake(hands, window, seen, (WAKE_SCREEN, true));
        // «Открыть файл» показывает папки хозяина, и снимок окна берёт его вместе со страницей.
        if seen.all.iter().any(|e| e.over) {
            return None;
        }
        let page = self.page_seen(window, &title, &seen, leave).ok()?;
        let (gate, mut inside) = page.apart();
        let money = gate
            .address
            .guards(&title, leave.shows_work())
            .is_none_or(|found| found.iter().any(|g| *g != Guard::Chats))
            || matches!(&gate.address, Address::Site(url) if pay_path(url));
        if money || seen.all.iter().chain(&inside).any(password_field) {
            return None;
        }
        let document = gate.document()?;
        let area = document.rect.filter(|r| !r.is_empty())?;
        let mut over: Vec<&UiElement> = seen.all.iter().collect();
        over.retain(|e| {
            within(e, Some(area))
                && !e.rect.is_some_and(|r| most_of(r, area))
                && !inside.iter().any(|own| own.runtime_id == e.runtime_id)
        });
        let over = over.iter().filter_map(|e| e.rect).collect();
        let page = document.runtime_id.clone();
        inside.retain(|e| e.runtime_id != page);
        Some(PageSight {
            gate,
            area,
            inside,
            over,
        })
    }

    /// Впереди всё ещё эта страница, поверх неё ничего, и пароль на ней не вводят.
    pub(in crate::screen) fn still_page(&self, window: WindowRef, page: &PageSight) -> bool {
        self.hands.as_ref().is_some_and(|hands| {
            matches!(hands.focused_is_password(), Ok(false))
                && matches!(self.desktop.front_dialog(), Ok(None))
                && self.same_page(hands, window, &page.gate)
        })
    }
}

/// Занимает ли место `part` хотя бы половину `whole`: рамка вокруг страницы, а не вещь на ней.
pub(in crate::screen) fn most_of(part: UiRect, whole: UiRect) -> bool {
    let size = |r: UiRect| i64::from(r.right - r.left) * i64::from(r.bottom - r.top);
    size(part) * 2 >= size(whole)
}
