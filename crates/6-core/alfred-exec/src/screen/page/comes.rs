//! Сайт, который открыл свой шаг: его заголовок, адрес и содержимое приходят порознь.
//!
//! 24.12 на медленной машине мозг четыре раза из четырёх прочёл вместо открытой статьи «страница
//! закрыта, скажи это хозяину»: взгляд застал её, пока она грузилась.

use std::time::Duration;

use alfred_desktop::{Desktop, DesktopError, UiElement, UiRole};

use super::{PageRefusal, PageSeen, TURNED_PAGE, WAKE_PAGE, WAKE_STEP};
use crate::aim::clicks;
use crate::screen::ScreenBuilt;
use crate::screen::material::{PAGE_LOADS, PAGE_SHUT};
use crate::tab_close::own_parts;
use crate::{Clock, Executor, IntentLog};

/// Место страницы в окне браузера. Пустое у той, что ещё не пришла.
pub(super) fn is_page(e: &UiElement) -> bool {
    e.role == UiRole::Document && e.rect.is_some_and(|r| !r.is_empty())
}

/// Почему страницы нет на экране, хотя показывать её не запрещено.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(in crate::screen) enum Comes {
    /// Она на экране, или показать её нельзя.
    #[default]
    No,
    /// Нет адреса или содержимого. У пустой вкладки и страниц самого браузера их не будет вовсе,
    /// поэтому ждут их только у сайта, который открыл свой шаг.
    Blank,
    /// Сменилась, пока её читали: скоро встанет, кто бы её ни открыл.
    Turned,
}

/// Приходит ли ещё страница, которую только что прочли.
pub(in crate::screen) fn still_loads(page: &Result<PageSeen, PageRefusal>) -> Comes {
    let blank = match page {
        Ok(page) => page.bare(),
        Err(why) => matches!(why, PageRefusal::NoAddress | PageRefusal::NoText),
    };
    if blank { Comes::Blank } else { Comes::No }
}

/// Дождаться не вышло. «Страница закрыта» было бы неправдой, и мозг сказал бы её хозяину.
fn say_it_loads(mut screen: ScreenBuilt) -> ScreenBuilt {
    for text in [&mut screen.full, &mut screen.redacted] {
        if text.contains(PAGE_SHUT) {
            *text = text.replace(PAGE_SHUT, PAGE_LOADS);
        } else {
            text.push('\n');
            text.push_str(PAGE_LOADS);
        }
    }
    screen
}

impl<D: Desktop, C: Clock, L: IntentLog> Executor<D, C, L> {
    /// Экран следующего круга. `site`: когда свой шаг открыл сайт; тогда ждём саму страницу, а не
    /// один её заголовок. Страница, сменившаяся под чтением, читается заново и без этого: иначе мозгу
    /// ушли бы одни счётчики, и целый круг пропал бы на новый `look`. Если тем временем щёлкнул хозяин,
    /// вкладку мог сменить он: её не читают.
    pub(in crate::screen) fn once_page_comes(
        &self,
        site: Option<Duration>,
        build: impl Fn() -> ScreenBuilt,
    ) -> ScreenBuilt {
        let until = site.map_or_else(|| self.clock.now() + WAKE_PAGE, |at| at + TURNED_PAGE);
        let waits = |until| self.clock.now() < until && !self.stop.is_cancelled();
        let clicked = || clicks(self.desktop.owner_hand());
        let before = clicked();
        // Остаток срока уйдёт самому экрану: он ждёт спящую страницу ещё раз.
        while site.is_some() && waits(until.saturating_sub(WAKE_PAGE)) && !self.page_came() {
            self.clock.sleep(self.cfg.poll_every);
        }
        loop {
            let screen = build();
            let ready = match self.screen.lock().comes {
                Comes::No => true,
                Comes::Blank => site.is_none(),
                Comes::Turned => clicked() != before,
            };
            if ready {
                return screen;
            }
            if !waits(until) {
                self.site_told();
                return say_it_loads(screen);
            }
            self.clock.sleep(WAKE_STEP);
        }
    }

    /// Есть ли уже страница в браузере впереди. Читаются только его собственные части: вся страница
    /// заняла бы браузер на секунды как раз тогда, когда он её грузит.
    fn page_came(&self) -> bool {
        let Some((window, hands)) = self.front_browser().zip(self.hands.as_ref()) else {
            return true;
        };
        match own_parts(hands.as_ref(), window) {
            Ok(Some(own)) => own.iter().any(is_page),
            Err(DesktopError::UiBusy) => false,
            // Отдельно от страницы окно не читается: решит сам экран.
            Ok(None) | Err(_) => true,
        }
    }
}
