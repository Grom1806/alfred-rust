//! Личное окно, которое открыла сама просьба хозяина. Переписка и чаты с ИИ закрыты от мозга, пока о
//! них не говорит хозяин. Узнавать об этом только по словам значит дописывать слова под каждую
//! программу: 24.12 окно Claude Code мозгу так и не показали, хотя хозяин просил о нём. Поэтому окно
//! открывает и просьба: хозяин назвал его программу, или оно стояло перед ним, когда он говорил, и
//! мозг, не видевший ещё ничего чужого, о нём спросил. Открыто оно до её конца. Банк, пароли, частное окно и чужой экран так не
//! открываются: их решает таблица защиты.

use std::sync::{MutexGuard, PoisonError};

use alfred_desktop::Desktop;
use alfred_domain::{AppId, WindowRef};

use super::leave::{Leave, about_letters};
use super::page::{PageGate, PageRefusal};
use crate::{Clock, Executor, IntentLog};

/// Что открыла эта просьба.
#[derive(Debug, Default)]
pub(crate) struct Loan {
    /// Программа, которая была перед хозяином, когда он говорил.
    stood: Option<AppId>,
    open: Option<Opened>,
}

/// Открытое просьбой окно.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Opened {
    window: WindowRef,
    /// Сайт первой показанной страницы, если это браузер: чужие слова на ней не откроют другой.
    site: Option<String>,
}

impl<D: Desktop, C: Clock, L: IntentLog> Executor<D, C, L> {
    fn loan(&self) -> MutexGuard<'_, Loan> {
        self.loan.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Просьба открывает окно впереди: программу назвал хозяин.
    pub fn lend_front(&self) {
        let front = self.desktop.foreground().ok().flatten();
        let mut loan = self.loan();
        if loan.open.as_ref().map(|o| o.window) != front {
            loan.open = front.map(|window| Opened { window, site: None });
        }
    }

    /// То же для окна программы, на которую хозяин смотрел, когда говорил. До прочих личных окон
    /// мозг доходит сам, и они остаются закрыты.
    pub fn lend_stood(&self) {
        let app = self.foreground_app();
        if app.is_some() && self.loan().stood == app {
            self.lend_front();
        }
    }

    /// Слова хозяина, которые открывают окно программы `app` до конца просьбы. «Тут» сказано о том,
    /// что стояло перед ним, а не о чате, до которого дело дошло само.
    pub(super) fn told_of(&self, app: &AppId) -> Option<&str> {
        let told = self.told.as_ref().map(|(told, _)| &**told)?;
        (about_letters(told) || self.loan().stood.as_ref() == Some(app)).then_some(told)
    }

    /// Начинается другая просьба: открытое прошлой снова закрыто.
    pub(crate) fn end_loan(&self) {
        let stood = self.foreground_app();
        *self.loan() = Loan { stood, open: None };
    }

    /// Разрешение на окно `window`: слова хозяина `told` или сама просьба.
    pub(super) fn leave_in(&self, window: Option<WindowRef>, told: Option<&str>) -> Leave {
        let mut leave = Leave::of(told, self.safety);
        if let Some(w) = window.filter(|w| self.browser_in(*w))
            && let Ok(Some(title)) = self.desktop.window_title(w)
        {
            leave = leave.over(told, &title);
        }
        let open = window.is_some() && self.loan().open.as_ref().map(|o| o.window) == window;
        if open && !leave.asked {
            Leave::lent(self.safety)
        } else {
            leave
        }
    }

    /// Личная страница, открытая просьбой: дальше в этом окне открыт только её сайт.
    pub(super) fn same_site(
        &self,
        window: WindowRef,
        gate: PageGate,
        leave: Leave,
    ) -> Result<PageGate, PageRefusal> {
        if !leave.is_lent() || gate.open_to(Leave::of(None, self.safety)) {
            return Ok(gate);
        }
        let site = gate.site();
        match self.loan().open.as_mut().filter(|o| o.window == window) {
            Some(opened) if opened.site.is_none() || opened.site == site => {
                opened.site = site;
                Ok(gate)
            }
            _ => Err(PageRefusal::Private),
        }
    }

    /// Назвал ли хозяин в `text` сайт этой программы: «клод» значит и сайт, и саму программу.
    pub fn named_by_site(&self, app: &AppId, text: &str) -> bool {
        let text = text.to_lowercase();
        let named = |name: &str| {
            text.split(|c: char| !c.is_alphanumeric())
                .any(|w| w.starts_with(name))
        };
        self.twins
            .iter()
            .filter(|t| t.app == *app)
            .any(|t| t.names.split(',').any(|n| !n.is_empty() && named(n)))
    }
}
