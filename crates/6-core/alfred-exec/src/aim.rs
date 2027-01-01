//! Окно дела. Клавиши и нажатия без названной программы идут в окно впереди, а его меняет и
//! хозяин. Поэтому окно закрепляется за ходом и сверяется перед каждым шагом: дальше оно
//! переходит только туда, куда привёл свой шаг, а не щелчок хозяина.
//!
//! Вне хода (`turn_events`) закрепления нет: берётся окно впереди. Между кругами одного дела оно
//! остаётся: пока строится экран и думает мозг, хозяин щёлкает так же, как и во время шагов.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use alfred_desktop::{Desktop, OwnerHand};
use alfred_domain::{
    ActionId, ActionKind, ActionOutcome, ActionRequest, AppId, FailReason, LaunchRef, Proof,
    WebAppOp, WebTabOp, WindowCmd, WindowRef,
};

use crate::hands::{MOVED, cancelled_before, same_program};
use crate::open_app::{ASKS_FIRST, fail};
use crate::ready::inside;
use crate::{Clock, Executor, IntentLog};

mod awaited;
mod left;

use awaited::{Awaited, Before, opens_outside};
use left::Left;

/// Столько ждём, пока окно, открытое своим шагом, выйдет вперёд.
const FRONT_WAIT: Duration = Duration::from_millis(500);
/// Столько снимок ждёт вкладку сайта, который открыл свой шаг.
const SITE_WAIT: Duration = Duration::from_secs(3);

/// Отказ, когда хозяин взялся за клавиатуру.
const TYPING: &str = "вы печатаете, дальше не продолжаю";

/// Отказ, когда о руке хозяина ничего не известно: буквы могли бы смешаться с его буквами.
const UNSEEN: &str = "не вижу, печатаете ли вы, поэтому не печатаю";

/// Отказ набору сразу после смены документа.
pub(crate) const TURNED: &str = "документ мог смениться, сначала посмотрите на окно (look)";

/// Программа, которую открыла эта же просьба, пока сама в окнах ещё ничего не сделала.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Raised {
    /// Окно стояло и раньше.
    Shown,
    /// Только что запущена: прежние вкладки она может вернуть чуть позже самого окна.
    Launched,
}

/// Открыта ли программа этой просьбой после шага `kind`; `was`: до него.
fn raised_by(was: Option<Raised>, kind: &ActionKind, outcome: &ActionOutcome) -> Option<Raised> {
    match (kind, outcome) {
        (ActionKind::OpenApp { .. }, ActionOutcome::AlreadyDone { .. }) => Some(Raised::Shown),
        (ActionKind::OpenApp { .. }, ActionOutcome::Done { evidence })
            if evidence.proof == Proof::Shown =>
        {
            Some(Raised::Shown)
        }
        (
            ActionKind::OpenApp { .. },
            ActionOutcome::Done { .. }
            | ActionOutcome::Unknown
            | ActionOutcome::Failed(FailReason::StillStarting | FailReason::Timeout),
        ) => Some(Raised::Launched),
        (ActionKind::OpenApp { .. }, _) => None,
        // Шаг не вышел, только смотрел или двигал само окно: буквы легли бы туда же.
        (_, ActionOutcome::Failed(_) | ActionOutcome::Cancelled { .. })
        | (
            ActionKind::FrontWindow { .. }
            | ActionKind::MaximizeApp { .. }
            | ActionKind::ReadValue { .. }
            | ActionKind::LookImage
            | ActionKind::Scroll { .. },
            _,
        ) => was,
        _ => None,
    }
}

/// Меняет ли шаг текст там, где стоит курсор.
fn writes(kind: &ActionKind) -> bool {
    match kind {
        ActionKind::TypeText { .. } => true,
        // Правка узнаёт свой текст по словам, а конец есть у любого.
        ActionKind::EditText { edit } => edit.adds(),
        ActionKind::Key { key } => {
            let k = key.as_str();
            k.len() == 1 || k == "space" || alfred_app_maps::deletes(k)
        }
        ActionKind::AppCommand { cmd } => matches!(&*cmd.command, "paste" | "cut"),
        _ => false,
    }
}

/// Мог ли последний шаг сам сменить окно впереди.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Moved {
    /// Нет: набор, прокрутка, чтение.
    #[default]
    No,
    /// Нажатие или клавиша: новое окно видно сразу.
    Step,
    /// Запуск, файл, сайт: окно может прийти и к следующему кругу.
    Opening,
}

#[derive(Debug, Clone, Default)]
struct Target {
    window: Option<WindowRef>,
    /// Окна той же программы в миг закрепления: среди них другие документы хозяина.
    known: Vec<WindowRef>,
    /// Программа, которую открывал шаг: годится только её окно.
    app: Option<AppId>,
    /// Эта программа ещё может показать окно: запуск не отказан.
    starting: bool,
    /// Окно, которое открывает сама Windows и которого ещё не видели.
    awaited: Option<Awaited>,
    /// Программа, чьё окно закрылось после своего шага: новое она может показать позже.
    left: Option<Left>,
    moved: Moved,
    /// Рука хозяина перед этим шагом.
    hand: Option<OwnerHand>,
    /// Окно, чей вопрос не дал программе открыться: отвечать на него со следующего круга, когда
    /// мозг его увидит.
    asks: Option<WindowRef>,
    /// Последнее открытие программы: независимые идут разом, целью остаётся последнее по плану.
    opened: Option<ActionId>,
    /// Шаг уже отказан: остаток плана писался под потерянное окно.
    stopped: bool,
}

/// Дело остановлено из-за хозяина: причина словами для ответа ему.
#[must_use]
pub fn owner_reason(detail: &str) -> Option<&'static str> {
    [MOVED, TYPING, UNSEEN]
        .into_iter()
        .chain(crate::full::REASONS)
        .find(|why| detail.ends_with(why))
}

#[derive(Debug, Default)]
struct State {
    on: bool,
    now: Target,
    /// Чем кончился прошлый ход: следующий круг того же дела продолжает отсюда.
    last: Target,
    /// После снимка экрана для мозга свой шаг уже менял окна.
    past_screen: bool,
    /// Когда свой шаг последний раз что-то нажал или открыл в этом деле.
    stepped_at: Option<Duration>,
    /// Когда свой шаг открыл сайт, если после него в окнах ничего не сделали.
    site_at: Option<Duration>,
    /// Когда свой шаг поставил вперёд уже открытую вкладку, если после него ничего не сделали.
    tab_at: Option<Duration>,
    /// Экран перед шагом, который открывает окно через саму Windows.
    before: Option<Before>,
    /// Последний шаг в браузере был в браузере Альфреда: дело идёт на его странице.
    site: bool,
    /// Браузер, который хозяин назвал в этой просьбе.
    named: Option<alfred_domain::WebBrowser>,
    /// Окно, в котором хозяин был, когда просил.
    asked_in: Option<WindowRef>,
    /// Программа, которой не дал открыться вопрос, и окно, где он задан.
    question: Option<(AppId, WindowRef)>,
    /// Файлы, которые открыла эта просьба, свежий последним.
    files: Vec<Box<str>>,
    /// Эта просьба открыла программу, а в окнах после этого ещё ничего не делала.
    raised: Option<Raised>,
}

#[derive(Debug, Default)]
pub(crate) struct Aim {
    state: Mutex<State>,
    /// Клавиша сменила документ в том же окне, а мозг экрана с тех пор не видел.
    turned: AtomicBool,
    /// Идёт набор, и перед ним впереди было своё окно.
    writing: AtomicBool,
    /// Дело ведёт мозг: чего не нашлось, он следующим кругом увидит в окне сам.
    led: AtomicBool,
    /// Мозг видел экран, и в окнах после этого ничего не делали: ни нажатий, ни набора.
    fresh: AtomicBool,
    /// Следующий ход доделывает ту же просьбу: её начало сделал код.
    goes_on: AtomicBool,
}

impl Aim {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Мозгу показан свежий экран.
    pub(crate) fn screen_taken(&self) {
        self.lock().past_screen = false;
        self.turned.store(false, Ordering::Relaxed);
        self.fresh.store(true, Ordering::Relaxed);
    }

    /// Программу `app` держит вопрос в окне `window`, оно впереди.
    pub(crate) fn asked(&self, app: &AppId, window: WindowRef) {
        self.lock().question = Some((app.clone(), window));
    }

    /// Менял ли что-то в окнах свой шаг после последнего экрана.
    pub(crate) fn stepped(&self) -> bool {
        self.lock().past_screen
    }

    /// Впереди вкладка, которая у хозяина уже была: её поставил вперёд последний свой шаг.
    pub(crate) fn at_tab(&self) -> bool {
        self.lock().tab_at.is_some()
    }

    /// Когда в этом деле свой шаг последний раз что-то нажал или открыл.
    pub(crate) fn stepped_at(&self) -> Option<Duration> {
        self.lock().stepped_at
    }

    /// Ведёт ли дело мозг, который после каждого срыва смотрит на окно.
    pub(crate) fn led(&self) -> bool {
        self.led.load(Ordering::Relaxed)
    }

    /// Мозг только что видел это окно, и своих шагов с тех пор не было: чего в окне нет, тому и
    /// появиться неоткуда. Набор тоже шаг: по нему показываются подсказки и найденное.
    pub(crate) fn nothing_new(&self) -> bool {
        self.led() && self.fresh.load(Ordering::Relaxed)
    }

    /// Открыла ли эта просьба программу, в которую теперь пишет первое.
    pub(crate) fn raised(&self) -> Option<Raised> {
        self.lock().raised
    }

    /// Лист, на который пишет эта просьба, теперь её: дальше печатается туда же.
    pub(crate) fn sheet_taken(&self) {
        self.lock().raised = None;
    }

    /// Нажата клавиша, после которой в том же окне может быть другой документ, или нажатие закрыло
    /// окно дела, и впереди чужое.
    pub(crate) fn document_turned(&self) {
        self.turned.store(true, Ordering::Relaxed);
    }
}

fn refuse(why: &str) -> ActionOutcome {
    ActionOutcome::Failed(FailReason::LaunchFailed {
        detail: why.to_owned(),
    })
}

/// Щёлкал ли хозяин с тех пор: только так он и уводит окно, набор дело останавливает.
pub(crate) fn clicks(hand: Option<OwnerHand>) -> u32 {
    hand.map_or(0, |h| h.clicks)
}

/// Как действие меняет окно впереди. `None`: никак и ни о чём не говорит (память, таймеры).
const fn moves(kind: &ActionKind) -> Option<Moved> {
    Some(match kind {
        ActionKind::Remember { .. }
        | ActionKind::Recall { .. }
        | ActionKind::Forget { .. }
        | ActionKind::Remind { .. }
        | ActionKind::RemindAt { .. }
        | ActionKind::Timer { .. }
        | ActionKind::Timers { .. }
        | ActionKind::Wait { .. }
        | ActionKind::FindFile { .. }
        | ActionKind::CopyFile { .. }
        | ActionKind::MoveFile { .. }
        | ActionKind::RenameFile { .. }
        | ActionKind::DeleteFile { .. }
        | ActionKind::RunFile { .. }
        | ActionKind::FindPackage { .. }
        | ActionKind::InstallPackage { .. }
        | ActionKind::FindInstalled { .. }
        | ActionKind::RemovePackage { .. }
        | ActionKind::RestoreFile { .. }
        | ActionKind::CreateFolder { .. }
        | ActionKind::SortFiles { .. }
        | ActionKind::EachFile { .. }
        | ActionKind::AskFolder { .. }
        | ActionKind::WriteFile { .. }
        | ActionKind::Pdf { .. }
        | ActionKind::SetSetting(_)
        | ActionKind::OwnPlayer { .. }
        | ActionKind::OwnWindow { .. }
        | ActionKind::WebTab {
            op: alfred_domain::WebTabOp::List,
        }
        | ActionKind::UndoLast => return None,
        ActionKind::TypeText { .. }
        | ActionKind::EditText { .. }
        | ActionKind::SetValue { .. }
        | ActionKind::ReadValue { .. }
        | ActionKind::LookImage
        | ActionKind::Scroll { .. }
        | ActionKind::Drag { .. } => Moved::No,
        ActionKind::Mouse { act } if act.act.only_looks() => Moved::No,
        ActionKind::Press { .. }
        | ActionKind::MenuSelect { .. }
        | ActionKind::Toggle { .. }
        | ActionKind::Select { .. }
        | ActionKind::Expand { .. }
        | ActionKind::ClickPoint { .. }
        | ActionKind::Mouse { .. }
        | ActionKind::ClickNumber { .. }
        | ActionKind::Key { .. }
        | ActionKind::AppCommand { .. } => Moved::Step,
        _ => Moved::Opening,
    })
}

/// Меняет ли действие что-то в окнах; память, таймеры, файлы и настройки нет.
pub(crate) const fn in_windows(kind: &ActionKind) -> bool {
    moves(kind).is_some()
}

/// Может ли шаг сменить то, что впереди: нажатие, клавиша, открытие.
pub(crate) const fn may_leave(kind: &ActionKind) -> bool {
    matches!(moves(kind), Some(Moved::Step | Moved::Opening))
}

/// Шаг удался или, возможно, удался.
const fn may_have_worked(outcome: &ActionOutcome) -> bool {
    outcome.is_success() || matches!(outcome, ActionOutcome::Unknown)
}

impl State {
    /// Свой шаг `kind` в `now` мог изменить окна; `worked`: похоже, что он вышел.
    fn stepped(&mut self, now: Duration, kind: &ActionKind, worked: bool) {
        self.stepped_at = Some(now);
        if worked {
            self.site_at = kind.shows_site().then_some(now);
            self.tab_at = turns_to_tab(kind).then_some(now);
        }
    }
}

/// Ставит ли шаг вперёд вкладку, открытую раньше: сам или вместе с окном браузера.
fn turns_to_tab(kind: &ActionKind) -> bool {
    match kind {
        ActionKind::FocusApp { .. } => true,
        ActionKind::WebTab { op } => matches!(op, WebTabOp::Switch(_) | WebTabOp::Swap),
        _ => false,
    }
}

/// Оставил ли шаг дело в браузере Альфреда. `None`: место не изменилось.
fn in_own_browser(kind: &ActionKind) -> Option<bool> {
    match kind {
        ActionKind::ReadPage | ActionKind::ClickText { .. } => Some(true),
        // «Назад», прокрутка и поиск по странице бывают и в браузере хозяина: см. `browse`.
        ActionKind::WebApp { op } => {
            let elsewhere = matches!(**op, WebAppOp::Lookup(_) | WebAppOp::Attach { .. });
            (!elsewhere).then_some(true)
        }
        // Сайт «просто показать» открывается у хозяина, программа выводит вперёд своё окно.
        ActionKind::OpenApp { .. } | ActionKind::FocusApp { .. } => Some(false),
        kind if kind.shows_site() => Some(false),
        _ => None,
    }
}

impl<D, C, L> Executor<D, C, L> {
    /// Файлы, которые открыла эта просьба.
    pub(crate) fn files_opened(&self) -> Vec<Box<str>> {
        self.aim.lock().files.clone()
    }
}

impl<D: Desktop, C: Clock, L: IntentLog> Executor<D, C, L> {
    fn target(&self, window: Option<WindowRef>) -> Target {
        let known = window.and_then(|w| self.desktop.windows_of(LaunchRef { pid: w.pid }).ok());
        Target {
            window,
            known: known.unwrap_or_default(),
            ..Target::default()
        }
    }

    /// Начало и конец хода: окно впереди становится окном дела.
    pub(crate) fn aim_turn(&self, on: bool) {
        self.desktop.watch_hand(on);
        self.pressed.new_deed();
        if let Some(web) = &self.web {
            web.new_deed();
        }
        self.aim.turned.store(false, Ordering::Relaxed);
        self.aim.led.store(false, Ordering::Relaxed);
        {
            let mut s = self.aim.lock();
            (s.site, s.named) = (false, None);
        }
        if on {
            let now = self.target(self.desktop.foreground().ok().flatten());
            let mut s = self.aim.lock();
            s.on = true;
            s.now = now;
            (s.stepped_at, s.site_at, s.tab_at) = (None, None, None);
            if !self.aim.goes_on.swap(false, Ordering::Relaxed) {
                s.raised = None;
            }
            return;
        }
        let mut s = self.aim.lock();
        s.on = false;
        s.last = std::mem::take(&mut s.now);
    }

    /// Впереди не тот браузер, который хозяин назвал: «закрой вкладку в эдже» не о нём.
    pub(crate) fn other_browser_in_front(&self) -> bool {
        let Some(named) = self.aim.lock().named else {
            return false;
        };
        let exe = self
            .front_browser()
            .and_then(|w| self.desktop.window_exe(w).ok().flatten());
        exe.is_some_and(|exe| {
            let exe = exe.to_lowercase();
            let file = exe.rsplit(['\\', '/']).next().unwrap_or(&exe);
            file.strip_suffix(".exe").unwrap_or(file) != named.exe_stem()
        })
    }

    /// Хозяин просил в этом окне: дело может открыть по дороге другое, а «это» останется в этом.
    /// Рабочий стол таким окном не бывает.
    pub fn asked_in(&self, window: Option<WindowRef>) {
        let window = window.filter(|w| !self.on_shell(*w));
        let mut s = self.aim.lock();
        s.asked_in = window;
        s.files.clear();
    }

    /// Окна, где может стоять текст, который хозяин зовёт «это»: впереди и то, в котором он просил.
    pub(crate) fn his_windows(&self) -> Result<Vec<WindowRef>, ActionOutcome> {
        let front = self.aimed()?;
        let asked = self.aim.lock().asked_in.filter(|w| *w != front);
        Ok([Some(front), asked].into_iter().flatten().collect())
    }

    /// Идёт ли это дело на странице в браузере Альфреда.
    pub fn on_site(&self) -> bool {
        self.aim.lock().site
    }

    /// Вкладку открыли или нашли в браузере Альфреда: дело продолжается там.
    pub(crate) fn enter_site(&self, outcome: &ActionOutcome) {
        if may_have_worked(outcome) {
            self.aim.lock().site = true;
        }
    }

    /// Начало просьбы сделал код, а следующий ход доделывает её остаток: программа, открытая в
    /// начале, открыта этой же просьбой.
    pub fn same_request(&self) {
        self.aim.goes_on.store(true, Ordering::Relaxed);
    }

    /// Начало круга дела с мозгом. Счёт руки хозяина начинается заново только в первом: щелчок
    /// между кругами иначе забылся бы, и чужое окно сошло бы за открытое своим шагом.
    pub fn begin_round(&self, first: bool) {
        self.hand_events(true);
        if first || !self.aim.lock().on {
            if !first {
                self.same_request();
            }
            self.aim_turn(true);
            self.aim_round(first);
        } else {
            self.aim_at_question();
        }
        self.aim.led.store(true, Ordering::Relaxed);
    }

    /// Круг последний: на окно мозг больше не посмотрит, и нужного ждут и ищут как без него.
    pub fn last_round(&self) {
        self.aim.led.store(false, Ordering::Relaxed);
    }

    /// Открыться программе не дал вопрос другого окна: мозг его уже увидел, и новый круг отвечает
    /// ему, а не ждёт программу дальше.
    fn aim_at_question(&self) {
        let now = self.aim.lock().now.clone();
        if let Some(question) = now.asks.filter(|_| now.window.is_none()) {
            let next = Target {
                hand: now.hand,
                opened: now.opened,
                stopped: now.stopped,
                ..self.target(Some(question))
            };
            self.aim.lock().now = next;
        }
    }

    /// Конец круга. Если дело идёт дальше, окно дела и слежение за рукой хозяина остаются до
    /// следующего круга или до [`Self::end_rounds`].
    pub fn end_round(&self, more: bool) {
        self.hand_events(false);
        if !more {
            self.aim_turn(false);
        }
    }

    /// Следующего круга не будет: снять слежение, если оно ещё держится.
    pub fn end_rounds(&self) {
        self.unseen.forget();
        if self.aim.lock().on {
            self.aim_turn(false);
        }
    }

    /// Первый круг работает в окне, которое мозг видел, следующий там, где кончил прошлый.
    fn aim_round(&self, first: bool) {
        if first {
            let past = self.aim.lock().past_screen;
            if let Some(seen) = self.screen_window().filter(|_| !past) {
                let now = self.target(Some(seen));
                self.aim.lock().now = now;
            }
            return;
        }
        // Слежение прерывалось, и что делал хозяин, неизвестно: годится только прежнее окно.
        let last = std::mem::take(&mut self.aim.lock().last);
        let unseen = last.window.is_none() && last.asks.is_none();
        let now = if unseen && (last.app.is_some() || last.awaited.is_some()) {
            // Окна программы или файла так и не видели: ждём её же, окно впереди всё ещё не наше.
            Target {
                hand: self.desktop.owner_hand(),
                ..last
            }
        } else {
            Target {
                stopped: last.stopped,
                hand: self.desktop.owner_hand(),
                ..self.target(last.window.or(last.asks))
            }
        };
        self.aim.lock().now = now;
    }

    /// Остановлено ли последнее дело самим хозяином: он ушёл в другое окно или взялся печатать.
    /// Тогда дело не продолжает никто, и мозг тоже: он начал бы в новом окне хозяина.
    #[must_use]
    pub fn owner_took_over(&self) -> bool {
        let s = self.aim.lock();
        if s.on { s.now.stopped } else { s.last.stopped }
    }

    /// Перед действием: рука хозяина сейчас. `Err`: дело уже остановлено.
    pub(crate) fn aim_before(&self, kind: &ActionKind) -> Result<Option<OwnerHand>, ActionOutcome> {
        let hand = self.desktop.owner_hand();
        let before = opens_outside(kind).then(|| Before::now(&self.desktop, self.clock.now()));
        let mut s = self.aim.lock();
        if !s.on {
            return Ok(hand);
        }
        s.before = before;
        if s.now.stopped {
            return Err(cancelled_before());
        }
        if inside(kind).0 && hand.is_some_and(OwnerHand::typing) {
            s.now.stopped = true;
            return Err(refuse(TYPING));
        }
        // Вкладка или лист могли смениться: текст лёг бы в другой документ хозяина. Дело не
        // останавливается, мозг смотрит на окно и пишет дальше.
        if self.aim.turned.load(Ordering::Relaxed) && writes(kind) {
            return Err(refuse(TURNED));
        }
        let by_keys = matches!(
            kind,
            ActionKind::TypeText { .. } | ActionKind::EditText { .. } | ActionKind::Key { .. }
        );
        if by_keys && hand.is_none() {
            s.now.stopped = true;
            return Err(refuse(UNSEEN));
        }
        Ok(hand)
    }

    /// Прямо перед набором. Нажатие закрыло окно дела, хоть бы и пока ждали занятую программу: тогда
    /// впереди то, что стояло за ним, и мозг сначала смотрит на экран.
    pub(crate) fn may_write(&self, kind: &ActionKind) -> Result<(), ActionOutcome> {
        self.aim.writing.store(false, Ordering::Relaxed);
        let going = {
            let s = self.aim.lock();
            s.on && !s.now.stopped
        };
        if !going || !writes(kind) {
            return Ok(());
        }
        self.await_left();
        if self.aim.turned.load(Ordering::Relaxed) {
            return Err(refuse(TURNED));
        }
        self.aim.writing.store(true, Ordering::Relaxed);
        Ok(())
    }

    /// Окно, куда пойдёт шаг. Своё могло закрыться и после проверки перед набором.
    fn landed(&self, window: WindowRef) -> Result<WindowRef, ActionOutcome> {
        let left = self.aim.lock().now.left.clone();
        let foreign = left.is_some_and(|l| l.unseen()) || self.aim.turned.load(Ordering::Relaxed);
        if foreign && self.aim.writing.load(Ordering::Relaxed) {
            self.uncovered();
            return Err(refuse(TURNED));
        }
        Ok(window)
    }

    /// Открытое ещё по ходу речи: дело продолжается в этом окне, а не в том, что впереди сейчас.
    pub fn resume_opened(&self, req: &ActionRequest, outcome: &ActionOutcome) {
        self.aim_after(req, outcome, self.desktop.owner_hand());
    }

    /// Вкладка нашлась в другом окне: дело продолжается в нём.
    fn other_window(&self, req: &ActionRequest, outcome: &ActionOutcome) -> Option<Target> {
        let ActionOutcome::Done { evidence } = outcome else {
            return None;
        };
        let window = evidence.window;
        let same = window == WindowRef::NONE || self.aim.lock().now.window == Some(window);
        (!same).then(|| Target {
            opened: Some(req.id),
            ..self.target(Some(window))
        })
    }

    /// Хозяин взял мышь или оборвал набор: остаток плана лёг бы туда, где он теперь работает сам.
    fn owner_cut_in(&self, req: &ActionRequest, outcome: &ActionOutcome) -> bool {
        let taken = matches!(outcome, ActionOutcome::Failed(FailReason::LaunchFailed { detail })
            if detail.ends_with(alfred_desktop::MOUSE_TAKEN));
        // Набор оборвался посередине: это сделал хозяин, если он печатает или ушёл из окна.
        // Ушедшего текста в поле не видно: причина может быть та же.
        let cut = match (&req.kind, outcome) {
            (kind, ActionOutcome::Failed(_)) => inside(kind).0,
            (
                ActionKind::TypeText { .. }
                | ActionKind::EditText { .. }
                | ActionKind::SetValue { .. },
                ActionOutcome::Unknown,
            ) => true,
            _ => false,
        };
        let typing = || self.desktop.owner_hand().is_some_and(OwnerHand::typing);
        taken || (cut && (typing() || self.strayed()))
    }

    /// После действия: куда оно могло привести.
    pub(crate) fn aim_after(
        &self,
        req: &ActionRequest,
        outcome: &ActionOutcome,
        hand: Option<OwnerHand>,
    ) {
        self.aim.writing.store(false, Ordering::Relaxed);
        let Some(moved) = moves(&req.kind) else {
            return;
        };
        self.aim.fresh.store(false, Ordering::Relaxed);
        {
            let mut s = self.aim.lock();
            if matches!(req.kind, ActionKind::OpenFile { folder: false, .. })
                && may_have_worked(outcome)
            {
                s.files.extend(self.opened_file());
            }
            s.raised = raised_by(s.raised, &req.kind, outcome);
            match &req.kind {
                ActionKind::UseBrowser { browser } if outcome.is_success() => {
                    s.named = Some(*browser);
                }
                ActionKind::OpenApp { .. } | ActionKind::FocusApp { .. } => s.named = None,
                _ => {}
            }
            match in_own_browser(&req.kind) {
                // Страница долго отвечала: дело всё равно в браузере Альфреда.
                Some(true) if may_have_worked(outcome) => s.site = true,
                Some(false) if outcome.is_success() => s.site = false,
                _ => {}
            }
            if moved != Moved::No {
                s.past_screen = true;
                s.stepped(self.clock.now(), &req.kind, may_have_worked(outcome));
            }
            if !s.on || s.now.stopped {
                return;
            }
        }
        if self.owner_cut_in(req, outcome) {
            self.aim.lock().now.stopped = true;
            return;
        }
        // Программу назвали: дальше работаем только в ней, даже если открыть не вышло.
        let opened = match &req.kind {
            ActionKind::OpenApp { app } | ActionKind::FocusApp { app } => {
                let window = match outcome {
                    ActionOutcome::Done { evidence } | ActionOutcome::AlreadyDone { evidence } => {
                        Some(evidence.window).filter(|w| *w != WindowRef::NONE)
                    }
                    _ => None,
                };
                let held = matches!(outcome, ActionOutcome::Failed(FailReason::LaunchFailed { detail }) if detail == ASKS_FIRST);
                let question = self.aim.lock().question.take();
                Some(Target {
                    asks: question
                        .filter(|(by, _)| held && by == app)
                        .map(|(_, window)| window),
                    app: Some(app.clone()),
                    starting: may_have_worked(outcome)
                        || matches!(
                            outcome,
                            ActionOutcome::Failed(FailReason::StillStarting | FailReason::Timeout)
                        ),
                    opened: Some(req.id),
                    ..self.target(window)
                })
            }
            ActionKind::WebTab {
                op: WebTabOp::Switch(_),
            } => self.other_window(req, outcome),
            kind if opens_outside(kind) && may_have_worked(outcome) => {
                let before = self.aim.lock().before.take().unwrap_or_default();
                Some(Target {
                    starting: true,
                    awaited: Some(Awaited::new(kind, self.opened_file(), before)),
                    opened: Some(req.id),
                    ..Target::default()
                })
            }
            _ => None,
        };
        {
            let mut s = self.aim.lock();
            if let Some(next) = opened {
                if s.now.opened > next.opened {
                    return;
                }
                s.now = next;
            } else if s.now.window.is_none() && (s.now.app.is_some() || s.now.awaited.is_some()) {
                // Нужного окна ещё нет: ждём его же, что бы ни сделал этот шаг. Впереди не наше.
                return;
            } else if moved != Moved::No {
                // Дальше шаг мог открыть и другую программу. Окна прошлой больше не ждём, но и
                // чужого, которое за ним открылось, мозг ещё не видел.
                s.now.app = None;
                if s.now.left.take().is_some_and(|l| l.unseen()) {
                    self.aim.document_turned();
                }
            }
            s.now.moved = moved;
            s.now.hand = hand;
        }
        // Новое окно уже видно: закрепить его, пока хозяин не ушёл в другое.
        if moved == Moved::Step {
            self.settle();
        }
    }

    /// Впереди чужое окно, и привёл туда не свой шаг. Запуск программы ещё может не кончиться:
    /// его окна ждут, а чужим впереди не считают, пока хозяин не щёлкал.
    fn strayed(&self) -> bool {
        let (moved, before) = {
            let s = self.aim.lock();
            (s.now.moved, clicks(s.now.hand))
        };
        let hand = self.desktop.owner_hand();
        // Рука не видна: ушёл ли хозяин, неизвестно, и ждать окно под видом своего нельзя.
        let opening = moved == Moved::Opening && hand.is_some() && clicks(hand) == before;
        !opening && self.settle().is_none() && matches!(self.desktop.foreground(), Ok(Some(_)))
    }

    /// Ничего ли это дело ещё не делало в окнах. Файлам и напоминаниям не мешает, что хозяин печатает
    /// или ушёл в другое окно.
    pub fn outside_windows(&self) -> bool {
        self.aim.stepped_at().is_none()
    }

    /// Можно ли смотреть на экран дальше: хозяин дело не занял, не печатает и из его
    /// окна не ушёл.
    pub fn still_ours(&self) -> bool {
        if self.owner_took_over() {
            return false;
        }
        self.await_left();
        // Пока вкладки сайта не видно, впереди прежнее окно, хоть бы и переписка: по нему решили бы,
        // что показывать нечего.
        self.let_site_open();
        let typing = self.desktop.owner_hand().is_some_and(OwnerHand::typing);
        if self.aim.lock().on && (typing || self.strayed()) {
            self.aim.lock().now.stopped = !self.outside_windows();
            return false;
        }
        true
    }

    /// Окно впереди, если это окно дела или окно, открытое своим шагом.
    pub(crate) fn settle(&self) -> Option<WindowRef> {
        let front = self.desktop.foreground().ok().flatten()?;
        let t = self.aim.lock().now.clone();
        if t.window == Some(front) {
            return Some(front);
        }
        // Новое окно той же программы: диалог, созданный документ. Окно, пришедшее после щелчка
        // хозяина, открыл он. В начале хода впереди могло не быть ничего: тогда окно дела
        // первое, что вышло.
        let quiet = clicks(self.desktop.owner_hand()) == clicks(t.hand);
        let sibling = match t.window {
            Some(w) => quiet && !t.known.contains(&front) && same_program(&self.desktop, w, front),
            None => t.app.is_none() && t.awaited.is_none(),
        };
        let ours = || match (&t.app, t.moved) {
            (_, Moved::No) => false,
            // Окно открытой программы уже известно: другое её окно после щелчка открыл хозяин.
            (Some(app), _) => {
                (quiet || t.window.is_none())
                    && self
                        .desktop
                        .find_app(app)
                        .is_ok_and(|all| all.contains(&front))
            }
            // Рука хозяина не видна: своему шагу чужое окно не приписываем.
            (None, _) => {
                let ours = t.awaited.as_ref();
                quiet
                    && self.desktop.owner_hand().is_some()
                    && ours.is_none_or(|wait| wait.came(&self.desktop, front))
            }
        };
        let later = || {
            t.left
                .as_ref()
                .is_some_and(|l| l.returned(&self.desktop, front))
        };
        if !sibling && !ours() && !later() {
            return None;
        }
        let next = Target {
            opened: t.opened,
            left: self.left_behind(&t, front),
            ..self.target(Some(front))
        };
        self.aim.lock().now = next;
        Some(front)
    }

    /// Окно файла без его имени в заголовке, если его так и не дождались.
    fn settle_unnamed(&self, t: &Target) -> Option<WindowRef> {
        let wait = t.awaited.as_ref()?;
        let hand = self.desktop.owner_hand();
        let front = self.desktop.foreground().ok().flatten()?;
        if hand.is_none()
            || clicks(hand) != clicks(t.hand)
            || !wait.came_unnamed(&self.desktop, front)
        {
            return None;
        }
        let next = Target {
            opened: t.opened,
            ..self.target(Some(front))
        };
        self.aim.lock().now = next;
        Some(front)
    }

    /// Окно программы, которую это же дело только что открыло, если впереди оно ещё не побывало.
    /// `None`: такого открытия не было, и «окно впереди» значит окно впереди.
    pub(crate) fn just_opened(&self) -> Option<Result<WindowRef, ActionOutcome>> {
        let pending = {
            let s = self.aim.lock();
            let named = s.now.app.is_some() || s.now.awaited.is_some();
            s.on && named && s.now.moved != Moved::No
        };
        pending.then(|| self.aimed())
    }

    /// Перед экраном следующего круга: вкладка сайта, который открыл свой шаг, выходит вперёд не
    /// сразу, и мозг увидел бы вместо неё прежнюю страницу. Ответ: с какого времени открывается сам
    /// сайт, хотя бы вкладку его уже и видели; `None`: последний шаг открывал не сайт.
    pub(crate) fn let_site_open(&self) -> Option<Duration> {
        // Срок один на все вопросы об этом сайте: его могут задать несколько раз подряд.
        let from = self.aim.lock().site_at;
        let until = from.unwrap_or_else(|| self.clock.now()) + SITE_WAIT;
        let waits = || {
            let hand = clicks(self.desktop.owner_hand());
            let s = self.aim.lock();
            let site = s.now.awaited.as_ref().is_some_and(Awaited::site);
            // Хозяин щёлкнул сам: окно, которое придёт теперь, за своё уже не считается.
            s.on && !s.now.stopped && site && clicks(s.now.hand) == hand
        };
        while waits()
            && self.settle().is_none()
            && self.clock.now() < until
            && !self.stop.is_cancelled()
        {
            self.clock.sleep(self.cfg.poll_every);
        }
        let s = self.aim.lock();
        s.site_at.filter(|_| s.on && !s.now.stopped)
    }

    /// Мозгу сказано, что открытый сайт ещё грузится. Второй раз так не говорят: страница, которой и
    /// не будет, заняла бы все круги дела.
    pub(crate) fn site_told(&self) {
        self.aim.lock().site_at = None;
    }

    /// Окно дела, если оно впереди.
    pub(crate) fn aimed(&self) -> Result<WindowRef, ActionOutcome> {
        self.await_left();
        let front = self.desktop.foreground().map_err(|e| fail(&e))?;
        let t = {
            let s = self.aim.lock();
            if !s.on {
                return front.ok_or(ActionOutcome::Failed(FailReason::NotFound));
            }
            s.now.clone()
        };
        if t.stopped {
            return Err(refuse(MOVED));
        }
        if let Some(w) = self.settle() {
            return self.landed(w);
        }
        // Программа открыта этим же делом, а впереди другая: вывести её.
        if t.app.is_some()
            && t.moved != Moved::No
            && clicks(t.hand) == clicks(self.desktop.owner_hand())
            && let Some(window) = t.window
        {
            let _ = self.desktop.set_state(window, WindowCmd::Focus);
        }
        // Открытие окна самой Windows нигде раньше не ждали.
        let wait = if t.awaited.is_some() {
            self.cfg.window_timeout
        } else {
            FRONT_WAIT
        };
        let until = self.clock.now().saturating_add(wait);
        loop {
            if let Some(w) = self.settle() {
                return self.landed(w);
            }
            if t.moved == Moved::No || self.clock.now() >= until {
                break;
            }
            self.clock.sleep(self.cfg.poll_every);
        }
        if let Some(w) = self.settle_unnamed(&t) {
            return Ok(w);
        }
        if self.desktop.foreground().ok().flatten().is_none() {
            return Err(ActionOutcome::Failed(FailReason::NotFound));
        }
        let hand = self.desktop.owner_hand();
        // Программа ещё не показала окна, а хозяин ничего не трогал: чужое окно впереди стояло
        // и до неё. В него не пишем, но и дело не бросаем.
        if t.starting && t.window.is_none() && hand.is_some() && clicks(hand) == clicks(t.hand) {
            return Err(ActionOutcome::Failed(FailReason::StillStarting));
        }
        let mut s = self.aim.lock();
        s.now.moved = Moved::No;
        s.now.stopped = true;
        Err(refuse(MOVED))
    }
}

#[cfg(test)]
mod tests;
