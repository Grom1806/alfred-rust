//! Окно урока в настоящей программе.

use std::cell::RefCell;
use std::time::{Duration, Instant};

use alfred_desktop::{Desktop, UiElement, UiHands, UiQuery, UiRole};
use alfred_domain::{AppId, WindowRef};
use alfred_lessons::tasks::away;
use alfred_turn::CancelToken;
use alfred_windows::WindowsDesktop;

use super::super::{Front, Room, settled_front};
use super::exam::own_shot;
use super::patience::{self, Patience};
use super::print;
use crate::lessons::own_sheet::{MainScreen, OwnSheet, Unproven, asks, who};
use crate::lessons::practice::stoppable;
use crate::lessons::working::stopped;

/// Сколько ждём, пока программа закроется совсем.
const GONE_WAIT: Duration = Duration::from_secs(12);
const GLANCE: Duration = Duration::from_millis(200);

/// Поля ввода одного окна.
const FIELDS: [UiRole; 2] = [UiRole::Edit, UiRole::ComboBox];

/// Стоит ли поверх листа окно, которое уводит с него: выбор файла, запуск программы. Узнаётся по
/// заголовку и подписям полей. `None`: окно не прочитать, оно могло ещё не достроиться.
fn leads_away(desktop: &WindowsDesktop) -> Option<bool> {
    let Some(dialog) = desktop.front_dialog().ok()? else {
        return Some(false);
    };
    let title = desktop.window_title(dialog).ok().flatten();
    if title.is_some_and(|t| away(&t)) {
        return Some(true);
    }
    let all = desktop.find(dialog, &UiQuery::new("", None)).ok()?;
    let field = |e: &UiElement| FIELDS.contains(&e.role) && away(&e.name);
    if all.iter().any(field) {
        return Some(true);
    }
    (!desktop.partial(dialog)).then_some(false)
}

thread_local! {
    /// Лист, который прерванный урок не закрыл. Живёт между уроками одного потока.
    pub(super) static LEFT: RefCell<Option<(AppId, OwnSheet)>> = const { RefCell::new(None) };
}

/// Окно настоящей программы.
pub(super) struct LiveRoom<'a> {
    pub(super) desktop: &'a WindowsDesktop,
    pub(super) app: &'a AppId,
    pub(super) main: Option<&'a MainScreen>,
    pub(super) own: Option<OwnSheet>,
    /// Окна, где лист доказать не успели.
    pub(super) unproven: Option<Unproven>,
    pub(super) patience: &'a Patience<'a>,
}

/// Открыта ли программа, хотя бы в фоне. Не узнать: открыта.
pub(super) fn is_open(desktop: &WindowsDesktop, app: &AppId) -> bool {
    desktop.find_app(app).map_or(true, |w| !w.is_empty())
        || desktop.background_running(app).unwrap_or(true)
}

/// Программа закрылась совсем: следующий лист откроется с чистого запуска.
pub(super) fn gone(desktop: &WindowsDesktop, app: &AppId) -> bool {
    let until = Instant::now() + GONE_WAIT;
    while is_open(desktop, app) {
        if stopped() || Instant::now() > until {
            return false;
        }
        std::thread::sleep(GLANCE);
    }
    true
}

impl LiveRoom<'_> {
    /// Закрыть всё своё, что осталось на экране.
    fn clean(&mut self) -> Result<(), String> {
        if let Some(own) = self.own.take()
            && let Err((own, why)) = own.close_left(self.desktop, &stopped)
        {
            self.own = Some(*own);
            return Err(format!("{why}: оставил учебный лист открытым"));
        }
        if let Some(left) = self.unproven.take() {
            left.close(self.desktop);
        }
        if gone(self.desktop, self.app) {
            Ok(())
        } else {
            Err("учебное окно не закрылось: новый лист не открыть".to_owned())
        }
    }
}

impl Drop for LiveRoom<'_> {
    fn drop(&mut self) {
        if let Some(own) = self.own.take() {
            print("окно с учебным листом осталось открытым");
            LEFT.set(Some((self.app.clone(), own)));
        }
        if self.unproven.take().is_some() {
            print("окно программы, которое я открыл, осталось: закройте его сами");
        }
    }
}

impl Room for LiveRoom<'_> {
    fn fresh(&mut self) -> Result<WindowRef, &'static str> {
        let own = OwnSheet::open_or_leave(self.desktop, self.app, &stopped, self.main, &print);
        let own = own.map_err(|(why, left)| {
            self.unproven = left;
            why
        })?;
        Ok(self.own.insert(own).window)
    }

    fn leave(&mut self) -> bool {
        // Хозяин здесь: лист не закрыть, его приберёт следующий урок.
        if self.stopped() {
            return false;
        }
        if let Some(own) = self.own.take() {
            // Диалог, оставшийся после дела, не дал бы листу закрыться.
            own.dismiss(self.desktop);
            self.own = own.close_or_keep(self.desktop);
        }
        self.own.is_none() && gone(self.desktop, self.app)
    }

    fn front(&self) -> Front {
        let Some(own) = &self.own else {
            return Front::Lost;
        };
        let look = || {
            if own.in_front(self.desktop) {
                return match leads_away(self.desktop) {
                    Some(false) => (Front::Own, true),
                    away => (Front::Away, away.is_some()),
                };
            }
            match self.desktop.foreground().ok().flatten() {
                Some(w) if w.pid != own.window.pid => {
                    (Front::Stranger(who(self.desktop, w)), false)
                }
                _ => (Front::Lost, false),
            }
        };
        let front = settled_front(look, stopped);
        if matches!(front, Front::Own) {
            own.note_text(self.desktop, &stopped);
        }
        front
    }

    fn will_type(&self, text: &str) {
        if let Some(own) = &self.own {
            own.will_type(text);
        }
    }

    fn asks(&self) -> bool {
        asks(self.desktop)
    }

    fn recover(&mut self, pause: Duration) -> Result<(), String> {
        let until = Instant::now() + pause;
        while Instant::now() < until {
            if stopped() {
                return Ok(());
            }
            std::thread::sleep(GLANCE);
        }
        if patience::watching(self.desktop, self.main.is_some()) {
            return Err("на экране урока окно во весь экран".to_owned());
        }
        self.clean()
    }

    fn shot(&self) -> Option<Vec<u8>> {
        own_shot(self.own.as_ref()?, self.desktop)
    }

    fn resume(&mut self) -> Result<(), String> {
        // Хозяин мог вернуться и посреди уборки: тогда ждём снова.
        while stopped() {
            self.patience.wait(self.main.is_some())?;
            if let Err(why) = self.clean()
                && !stopped()
            {
                return Err(why);
            }
        }
        Ok(())
    }

    fn stopped(&self) -> bool {
        stopped()
    }

    fn watched(&self, step: &mut dyn FnMut(&CancelToken)) {
        stoppable(|cancel| step(cancel));
    }
}
