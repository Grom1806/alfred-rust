//! «Закрой все вкладки кроме этой», «закрой вкладки справа», «верни вкладки», «закрой эту и верни
//! прошлую», «закрой вкладку», «новая вкладка», «переключись на вкладку»: полоса вкладок
//! браузера, который впереди, чей бы он ни был. Пока дело идёт на сайте в браузере Альфреда, одиночные команды берут его руки;
//! впереди не браузер, новая вкладка открывается в браузере хозяина.
//!
//! Правила:
//! - вкладки закрываются по одной их собственными кнопками, каждая сверяется: исчезла ли она;
//! - из многих вкладок открытая остаётся. Непонятно, какая открыта, или хозяин переключился сам: не
//!   закрываем;
//! - последняя вкладка закрывается вместе с окном, только если просит сам хозяин и в полях страницы
//!   ничего не набрано;
//! - без кнопки закрытия вкладка закреплённая: остаётся;
//! - вкладка не исчезла (спрашивает «покинуть страницу?»): стоп, отвечает хозяин;
//! - полосы не видно: переход и закрытие одной открытой вкладки идут клавишами по заголовку окна
//!   (см. `keys`), а многие и названные местом не закрываются;
//! - названия вкладок хозяину не читаются, только числа; мозг узнаёт их, когда просьба может быть о них
//!   или названной нет.

mod keys;
mod list;
mod ops;

pub use list::TABS_BESIDE;
pub(crate) use list::{Beside, beside, list, tell_open};
use ops::{
    close_at, close_many, close_this, open_new, reopen_many, swap, switch, switch_from_afar,
};

use std::sync::PoisonError;

use alfred_app_commands::{Pack, Step};
use alfred_desktop::{
    Desktop, DesktopError, InvokeOutcome, UiElement, UiHands, UiOp, UiQuery, UiRole,
};
use alfred_domain::{
    ActionKind, ActionOutcome, ActionRequest, FailReason, LaunchRef, Proof, TabPlace, TabSide,
    WebTabOp, WindowRef,
};

use crate::app_cmd::books;
use crate::hands::{cancelled_before, done, no_hands};
use crate::open_app::fail;
use crate::services::TabsReport;
use crate::tab_close::{
    AWAKES_FRONT, Button, Tab, is_browser, own_button, strip_and_buttons, strip_soon, strip_tabs,
};
use crate::{CancelToken, Clock, Executor, IntentLog};

type Id = Box<[i32]>;

/// Больше вкладок за одну просьбу не закрываем: защита от круга без конца.
const MAX_TABS: usize = 500;
/// Команда пакета браузера, которая возвращает последнюю закрытую вкладку.
const REOPEN: &str = "reopen_tab";
/// Команда пакета браузера, которая открывает пустую вкладку.
const NEW: &str = "new_tab";

const NOT_BROWSER: &str = "Впереди не браузер, вкладки не трогаю.";
const OTHER_BROWSER: &str = "Впереди другой браузер, его не трогаю.";
const NO_ACTIVE: &str = "Не понял, какая вкладка открыта, поэтому ничего не закрыл.";
const NOTHING_BACK: &str = "Закрытых вкладок не вижу.";
const NO_KEYS: &str = "Не могу вернуть вкладку в этом браузере.";
const NO_STRIP: &str = "Не вижу полосу вкладок, поэтому ничего не трогаю.";
const CHANGED: &str = "Полоса вкладок изменилась, поэтому вкладку не закрыл.";
pub(crate) const LAST: &str = "Это последняя вкладка, без вашей просьбы не закрываю.";
pub(crate) const TYPED: &str =
    "Это последняя вкладка, и на странице, кажется, есть набранный текст. Не закрываю.";
const NO_BUTTON: &str = "У этой вкладки нет кнопки закрытия, наверное, она закреплена.";
pub(crate) const ASKS: &str = "Вкладка не закрылась, наверное, спрашивает вас. Ответьте ей сами.";
const NO_NEW: &str = "Новая вкладка не открылась.";

/// Почему закрывание кончилось раньше.
enum Stop {
    Cancelled,
    /// Вкладка не исчезла: скорее всего, спрашивает.
    Asks,
    /// Хозяин переключил вкладку или полоса пропала.
    Moved,
    /// Нажатие ушло, а полоса больше не читается: закрылась ли вкладка, не видно.
    Unseen,
    Error(DesktopError),
}

/// Что появилось после сочетания.
enum Summoned {
    Tab(Id),
    /// Новое окно того же браузера: последним закрывали окно, а не вкладку.
    Window,
    Nothing,
    /// Клавиши ушли, а полоса больше не читается.
    Unseen,
}

/// Сколько вкладок закрыто последней просьбой и в каком окне.
pub(crate) type Closed = Option<(WindowRef, usize)>;

/// Хозяин назвал один браузер, а впереди другой: его вкладки и страница не о том. Новая вкладка
/// открывается сразу в названном.
pub(crate) fn other_browser<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
) -> Option<ActionOutcome> {
    let about_front = match &req.kind {
        ActionKind::WebTab { op } => !matches!(op, WebTabOp::OpenIn { .. }),
        ActionKind::WebBack | ActionKind::WebScroll { .. } | ActionKind::FindOnPage { .. } => true,
        _ => false,
    };
    if !about_front || !ex.other_browser_in_front() {
        return None;
    }
    Some(match (&req.kind, ex.web.as_deref()) {
        (ActionKind::WebTab { op: WebTabOp::New }, Some(web)) => {
            ex.logged(req, || crate::world::shown_blank(web))
        }
        _ => told(OTHER_BROWSER.to_owned()),
    })
}

pub(crate) fn told(text: String) -> ActionOutcome {
    ActionOutcome::Failed(FailReason::LaunchFailed { detail: text })
}

/// Руки и окно одной просьбы.
struct Strip<'a, D: Desktop, C: Clock, L: IntentLog> {
    ex: &'a Executor<D, C, L>,
    hands: &'a dyn UiHands,
    window: WindowRef,
}

impl<D: Desktop, C: Clock, L: IntentLog> Strip<'_, D, C, L> {
    fn tabs(&self) -> Result<Vec<Tab>, DesktopError> {
        strip_tabs(self.hands, self.window)
    }

    fn is_open(&self, el: &UiElement) -> bool {
        self.hands
            .read(self.window, el, self.ex.cfg.press_deadline)
            .is_ok_and(|s| s.selected == Some(true))
    }

    /// Единственная открытая вкладка. `None`: полосы не видно.
    fn active(&self) -> Result<Option<Id>, ActionOutcome> {
        let tabs = strip_soon(self.ex, self.hands, self.window, AWAKES_FRONT);
        let tabs = tabs.map_err(|e| fail(&e))?;
        if tabs.is_empty() {
            return Ok(None);
        }
        let mut open = tabs.iter().filter(|t| self.is_open(&t.el));
        match (open.next(), open.next()) {
            (Some(t), None) => Ok(Some(t.el.runtime_id.clone())),
            _ => Err(told(NO_ACTIVE.to_owned())),
        }
    }

    fn select(&self, el: &UiElement) -> Result<(), DesktopError> {
        self.hands
            .act(self.window, el, &UiOp::Select, self.ex.cfg.press_deadline)
            .map(drop)
    }

    /// Открыть вкладку и дождаться этого.
    fn open(&self, el: &UiElement) -> ActionOutcome {
        if let Err(e) = self.select(el) {
            return fail(&e);
        }
        let deadline = self.deadline();
        while !self.is_open(el) {
            if self.ex.clock.now() >= deadline {
                return ActionOutcome::Unknown;
            }
            self.ex.clock.sleep(self.ex.cfg.poll_every);
        }
        self.ok()
    }

    /// Снова открыть вкладку с этим номером, если она ещё есть.
    fn show(&self, id: &Id) {
        if let Ok(tabs) = self.tabs()
            && let Some(t) = tabs.iter().find(|t| t.el.runtime_id == *id)
            && !self.is_open(&t.el)
        {
            let _ = self.select(&t.el);
        }
    }

    /// Вкладки и их кнопки закрытия. После закрытия полоса ещё едет, и кнопка соседней вкладки
    /// оказалась бы на чужом месте, поэтому места должны совпасть до и после чтения кнопок.
    fn steady(&self) -> Result<(Vec<Tab>, Vec<Button>), Stop> {
        let deadline = self.deadline();
        let look = || strip_and_buttons(self.hands, self.window).map_err(Stop::Error);
        let (mut before, mut buttons) = look()?;
        loop {
            let (after, next) = look()?;
            let same = before.len() == after.len()
                && before
                    .iter()
                    .zip(&after)
                    .all(|(a, b)| a.el.runtime_id == b.el.runtime_id && a.rect == b.rect);
            if same {
                return Ok((after, buttons));
            }
            if self.ex.clock.now() >= deadline {
                return Err(Stop::Moved);
            }
            self.ex.clock.sleep(self.ex.cfg.poll_every);
            (before, buttons) = (after, next);
        }
    }

    fn deadline(&self) -> std::time::Duration {
        self.ex.clock.now().saturating_add(self.ex.cfg.act_timeout)
    }

    /// Нажать кнопку вкладки и дождаться, что вкладка исчезла.
    fn close(&self, id: &Id, button: &UiElement) -> Result<(), Stop> {
        match self
            .hands
            .invoke(self.window, button, self.ex.cfg.press_deadline)
        {
            // Ответ опоздал, но вкладка могла закрыться: решает полоса ниже.
            Ok(InvokeOutcome::Done | InvokeOutcome::TimedOut) => {}
            Ok(InvokeOutcome::DialogOpened { .. }) => return Err(Stop::Asks),
            Err(e) => return Err(Stop::Error(e)),
        }
        let deadline = self.deadline();
        loop {
            let tabs = self.tabs().map_err(|_| Stop::Unseen)?;
            if !tabs.is_empty() && tabs.iter().all(|t| t.el.runtime_id != *id) {
                return Ok(());
            }
            if self.ex.clock.now() >= deadline {
                return Err(Stop::Asks);
            }
            self.ex.clock.sleep(self.ex.cfg.poll_every);
        }
    }

    /// Может ли в полях страницы пропасть набранное. Не прочиталось: может. Строка поиска не форма.
    fn half_written(&self) -> bool {
        let look = |role| self.hands.find(self.window, &UiQuery::new("", Some(role)));
        let page = look(UiRole::Document).ok().and_then(|found| {
            found
                .into_iter()
                .find_map(|d| d.rect.filter(|r| !r.is_empty()))
        });
        let (Some(page), Ok(fields)) = (page, look(UiRole::Edit)) else {
            return true;
        };
        self.hands.partial(self.window)
            || fields
                .iter()
                .filter(|f| f.rect.is_none_or(|r| r.top >= page.top))
                .filter(|f| !crate::key::is_search(f.role, &f.name))
                .any(|f| {
                    let state = self.hands.read(self.window, f, self.ex.cfg.press_deadline);
                    let value = state.ok().and_then(|s| s.value);
                    value.is_none_or(|v| !v.trim().is_empty())
                })
    }

    /// Закрыть окно с последней вкладкой и дождаться, что его нет. Осталось: спрашивает страница.
    fn close_window(&self) -> Result<(), Stop> {
        // Пока читались поля, хозяин мог открыть ещё одну вкладку: она закрылась бы вместе с окном.
        if self.tabs().map_err(Stop::Error)?.len() != 1 {
            return Err(Stop::Moved);
        }
        match self.ex.desktop.close(self.window) {
            Ok(()) | Err(DesktopError::WindowGone) => {}
            Err(e) => return Err(Stop::Error(e)),
        }
        let deadline = self.deadline();
        loop {
            match self.ex.desktop.observe(self.window) {
                Err(DesktopError::WindowGone) => return Ok(()),
                _ if self.ex.clock.now() >= deadline => return Err(Stop::Asks),
                _ => self.ex.clock.sleep(self.ex.cfg.poll_every),
            }
        }
    }

    /// Закрыть одну вкладку, даже если кнопка видна только у открытой. `false`: кнопки нет.
    fn close_shown(&self, id: &Id, keep: &Id) -> Result<bool, Stop> {
        let (tabs, _) = self.steady()?;
        let Some(t) = tabs.iter().find(|t| t.el.runtime_id == *id) else {
            return Ok(true);
        };
        self.select(&t.el).map_err(Stop::Error)?;
        let (tabs, buttons) = self.steady()?;
        let Some(button) = own_button(&tabs, &buttons, id, Some(keep)) else {
            return Ok(false);
        };
        self.close(id, button).map(|()| true)
    }

    /// Закрыть вкладки с этой стороны от открытой. Числа верны и при остановке.
    fn sweep(
        &self,
        side: TabSide,
        active: &Id,
        report: &mut TabsReport,
        cancel: &CancelToken,
    ) -> Result<(), Stop> {
        let mut pinned: Vec<Id> = Vec::new();
        for _ in 0..MAX_TABS {
            if cancel.is_cancelled() {
                return Err(Stop::Cancelled);
            }
            let (tabs, buttons) = self.steady()?;
            let me = tabs
                .iter()
                .find(|t| t.el.runtime_id == *active)
                .filter(|t| self.is_open(&t.el))
                .ok_or(Stop::Moved)?;
            // Справа налево: места остальных вкладок при этом не меняются.
            let mut targets: Vec<&Tab> = tabs
                .iter()
                .filter(|t| t.el.runtime_id != *active && !pinned.contains(&t.el.runtime_id))
                .filter(|t| match side {
                    TabSide::Others => true,
                    TabSide::Left => t.rect.left < me.rect.left,
                    TabSide::Right => t.rect.left > me.rect.left,
                })
                .collect();
            targets.sort_by_key(|t| std::cmp::Reverse(t.rect.left));
            let Some(last) = targets.first() else {
                return Ok(());
            };
            let ready = targets.iter().find_map(|t| {
                let id = &t.el.runtime_id;
                own_button(&tabs, &buttons, id, Some(active)).map(|b| (id, b))
            });
            if let Some((id, button)) = ready {
                self.close(id, button)?;
                report.count += 1;
                continue;
            }
            // Узкая вкладка показывает кнопку, только когда открыта; закреплённая никогда.
            let id = last.el.runtime_id.clone();
            if self.close_shown(&id, active)? {
                report.count += 1;
            } else {
                report.pinned += 1;
                pinned.push(id);
            }
            self.show(active);
        }
        Ok(())
    }

    /// Нажать сочетание, от которого появляется вкладка, и дождаться её.
    fn summon(&self, chord: &str) -> Result<Summoned, DesktopError> {
        let windows = self.windows();
        let before: Vec<Id> = self.tabs()?.into_iter().map(|t| t.el.runtime_id).collect();
        self.hands.send_sequence(self.window, chord)?;
        let deadline = self.deadline();
        loop {
            let Ok(now) = self.tabs() else {
                return Ok(Summoned::Unseen);
            };
            let new = now
                .into_iter()
                .map(|t| t.el.runtime_id)
                .find(|id| !before.contains(id));
            if let Some(id) = new {
                return Ok(Summoned::Tab(id));
            }
            let front = self.ex.desktop.foreground().ok().flatten();
            if front.is_some_and(|w| !windows.contains(&w) && self.windows().contains(&w)) {
                return Ok(Summoned::Window);
            }
            if self.ex.clock.now() >= deadline {
                return Ok(Summoned::Nothing);
            }
            self.ex.clock.sleep(self.ex.cfg.poll_every);
        }
    }

    /// Окна этого браузера.
    fn windows(&self) -> Vec<WindowRef> {
        let launch = LaunchRef {
            pid: self.window.pid,
        };
        self.ex.desktop.windows_of(launch).unwrap_or_default()
    }

    /// Сочетание браузера из его пакета команд.
    fn chord(&self, id: &str) -> Option<&str> {
        let exe = self.ex.desktop.window_exe(self.window).ok().flatten()?;
        let book = books(self.ex);
        let command = book
            .by_exe(&exe)
            .and_then(|p| p.command(id))
            .or_else(|| book.packs().iter().find_map(|p| p.command(id)))?;
        match command.steps.as_ref() {
            [Step::Keys(k)] if self.hands.can_send_sequence(k) => Some(k),
            _ => None,
        }
    }

    /// Столько вкладок вернёт следующее «верни вкладки».
    fn closed(&self, count: usize) {
        *self
            .ex
            .closed_tabs
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some((self.window, count));
    }

    fn ok(&self) -> ActionOutcome {
        done(&self.ex.desktop, self.window, Proof::StateRead)
    }
}

/// Закрыть открытую вкладку окна впереди, в котором полосы не видно.
pub(crate) fn close_by_keys<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
    window: WindowRef,
    owner: bool,
) -> ActionOutcome {
    Strip { ex, hands, window }.close_unseen(owner)
}

/// Команда пакета браузера, которую делает полоса вкладок: эта видит, что получилось.
pub(crate) fn by_command(pack: &Pack, id: &str) -> Option<WebTabOp> {
    let op = match id {
        NEW => WebTabOp::New,
        REOPEN => WebTabOp::Reopen,
        _ => return None,
    };
    pack.command(id).map(|_| op)
}

/// Работа с вкладками хозяина. `None`: дело идёт на сайте в браузере Альфреда, вкладка его.
pub(crate) fn job(op: &WebTabOp, on_site: bool) -> Option<Job<'_>> {
    match op {
        WebTabOp::CloseMany(side) => Some(Job::Close(*side)),
        WebTabOp::Reopen => Some(Job::Reopen),
        WebTabOp::Swap => Some(Job::Swap),
        _ if on_site => None,
        WebTabOp::Close => Some(Job::CloseThis),
        WebTabOp::New => Some(Job::New),
        WebTabOp::Switch(q) => Some(Job::Switch(q.as_str())),
        WebTabOp::CloseSite(q) => TabPlace::of(q.as_str()).map(Job::CloseAt),
        WebTabOp::CloseAll(_) | WebTabOp::List | WebTabOp::OpenIn { .. } => None,
    }
}

/// Что сделать с полосой вкладок.
#[derive(Clone, Copy)]
pub(crate) enum Job<'a> {
    /// Открытую вкладку.
    CloseThis,
    /// Вкладку на названном месте.
    CloseAt(TabPlace),
    New,
    /// Номер или слова заголовка; названия одного сайта через запятую.
    Switch(&'a str),
    Close(TabSide),
    Reopen,
    Swap,
}

pub(crate) fn run<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    job: Job<'_>,
    cancel: &CancelToken,
) -> ActionOutcome {
    let outcome = run_job(ex, req, job, cancel);
    if let Job::Switch(asked) = job {
        tell_open(ex, req, asked, &outcome);
    }
    outcome
}

fn run_job<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    job: Job<'_>,
    cancel: &CancelToken,
) -> ActionOutcome {
    if cancel.is_cancelled() {
        return cancelled_before();
    }
    drop(ex.take_detail());
    // Окно дела: хозяин мог посреди дела перейти в другое окно браузера.
    let window = match ex.aimed() {
        Ok(w) if is_browser(&ex.desktop, w) => w,
        Ok(_) | Err(ActionOutcome::Failed(FailReason::NotFound)) => {
            if !matches!(job, Job::New | Job::Switch(_)) {
                return told(NOT_BROWSER.to_owned());
            }
            if let Job::Switch(query) = job
                && let Some(outcome) = switch_from_afar(ex, req, query, cancel)
            {
                return outcome;
            }
            // Хозяин хочет браузер, а впереди его нет.
            if let Job::New = job {
                let Some(web) = ex.web.as_deref() else {
                    return told(NO_NEW.to_owned());
                };
                return ex.logged(req, || crate::world::shown_blank(web));
            }
            // Такой вкладки у хозяина нет: она может быть лишь в открытом окне Альфреда.
            let outcome = crate::world::run(ex, req, cancel);
            ex.enter_site(&outcome);
            return outcome;
        }
        Err(o) => return o,
    };
    let Some(hands) = ex.hands.as_deref() else {
        return no_hands();
    };
    let strip = Strip { ex, hands, window };
    let owner = matches!(req.origin, alfred_domain::Origin::Owner { .. });
    // Этим двум открытая вкладка не нужна.
    match job {
        Job::New => return ex.logged(req, || open_new(&strip)),
        Job::Switch(query) => return ex.logged(req, || switch(&strip, query, owner, cancel)),
        _ => {}
    }
    let active = match strip.active() {
        Ok(Some(id)) => id,
        Ok(None) if matches!(job, Job::CloseThis) => {
            return ex.logged(req, || strip.close_unseen(owner));
        }
        Ok(None) => return told(NO_STRIP.to_owned()),
        Err(o) => return o,
    };
    ex.logged(req, || match job {
        Job::New => open_new(&strip),
        Job::Switch(query) => switch(&strip, query, owner, cancel),
        Job::CloseThis => close_this(&strip, &active, owner),
        Job::CloseAt(place) => close_at(&strip, place, &active, owner),
        Job::Close(side) => close_many(&strip, side, &active, cancel),
        Job::Reopen => reopen_many(&strip, &active, cancel),
        Job::Swap => swap(&strip, &active),
    })
}
