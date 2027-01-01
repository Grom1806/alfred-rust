//! Ссылка в браузере: куда она привела, видно по самому окну, и это доказывает нажатие. Снимка окна
//! браузера нет, и без этого после каждой ссылки звучало бы «Не смог проверить, что получилось».

use std::time::Duration;

use alfred_desktop::{Desktop, UiElement, UiHands, UiRole};
use alfred_domain::WindowRef;

use crate::browse::address_of;
use crate::tab_close::is_browser;
use crate::{Clock, Executor, IntentLog};

/// Столько страница может начинать открываться; дольше не ждём, итог остаётся непроверенным.
const TURN_WAIT: Duration = Duration::from_millis(1200);

/// Окно до нажатия и адрес ссылки.
pub(super) struct Before {
    title: Option<Box<str>>,
    to: Box<str>,
}

impl Before {
    /// `None`: это не ссылка с адресом или не браузер.
    pub(super) fn of<D: Desktop, C: Clock, L: IntentLog>(
        ex: &Executor<D, C, L>,
        hands: &dyn UiHands,
        window: WindowRef,
        el: &UiElement,
    ) -> Option<Self> {
        if el.role != UiRole::Hyperlink || !is_browser(&ex.desktop, window) {
            return None;
        }
        let state = hands.read(window, el, ex.cfg.press_deadline).ok()?;
        let to = state.value.filter(|v| v.contains("://"))?;
        crate::video::expect(ex, &to);
        Some(Self {
            to,
            title: ex.desktop.window_title(window).ok().flatten(),
        })
    }

    /// Открылась ли страница: у окна другой заголовок. Ссылка на раздел той же страницы его не
    /// меняет, зато страница встаёт на её адрес.
    pub(super) fn led<D: Desktop, C: Clock, L: IntentLog>(
        &self,
        ex: &Executor<D, C, L>,
        hands: &dyn UiHands,
        window: WindowRef,
    ) -> bool {
        let limit = ex.cfg.press_deadline;
        let there = || {
            let title = ex.desktop.window_title(window).ok().flatten();
            title.is_some() && title != self.title
                || self.to.contains('#')
                    && address_of(hands, window, limit)
                        .is_ok_and(|at| at.as_ref() == Some(&self.to))
        };
        let until = ex.clock.now().saturating_add(TURN_WAIT);
        while !there() {
            if ex.clock.now() >= until {
                return false;
            }
            ex.clock.sleep(ex.cfg.poll_every);
        }
        true
    }
}
