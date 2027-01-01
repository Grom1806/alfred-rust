//! Команды программ из пакетов: «сохрани», «разрежь здесь», «перейди на строку 120».
//!
//! Пакет (`alfred-app-commands`) — это данные: для каждой команды шаги «клавиши», «набрать», «нажать
//! элемент». Здесь нет ни одного слова про конкретную программу. Окно впереди узнаётся по
//! исполняемому файлу, команда берётся из его пакета (или из общего, если у пакета такой нет).
//!
//! Правила:
//! - клавиши идут только окну впереди; фокус сюда не меняется никогда;
//! - вся цепочка клавиш проверяется до первой отправки: «ничего не нажато» или «нажато всё»;
//! - клавиша пункта меню, выученная у хозяина, сильнее клавиши пакета;
//! - доказательство слабое и честное: [`Proof::KeysSent`]; для команд, открывающих диалог,
//!   диалог ищется заново ([`Proof::DialogOpened`]).

use std::time::Duration;

use alfred_app_commands::{Command, Pack, PackBook, Step, learned, risk_of};
use alfred_desktop::{Desktop, UiHands};
use alfred_domain::{
    ActionKind, ActionOutcome, ActionRequest, AppId, FailReason, Proof, Reversibility, WindowRef,
};

use crate::hands::{
    Paper, cancelled_after, cancelled_before, clean_sheet, done, invoked, no_hands, vet_game,
};
use crate::journal::not_logged;
use crate::open_app::{FAST_POLL, fail};
use crate::{CancelToken, Clock, Executor, IntentLog};
use crate::{tab_many, ui_ops};

/// Сколько ждать диалог после команды, которая его открывает.
const DIALOG_WAIT: Duration = Duration::from_millis(200);

fn refuse(why: &str) -> ActionOutcome {
    ActionOutcome::Failed(FailReason::LaunchFailed {
        detail: why.to_owned(),
    })
}

/// Шаг, готовый к отправке: аргумент уже подставлен.
enum Ready<'a> {
    Keys(&'a str),
    Type(String),
    Ui(&'a str),
    Wait(Duration),
    /// Ждать новое поле ввода в фокусе, не дольше срока.
    WaitInput(Duration),
}

pub(crate) fn books<D: Desktop, C: Clock, L: IntentLog>(ex: &Executor<D, C, L>) -> &PackBook {
    match ex.maps.as_ref() {
        Some(m) => m.packs(),
        None => alfred_app_commands::builtin(),
    }
}

/// Имя команды из пакета, у которой есть пункт меню: клавиша хозяина из его карты.
fn learned_chord<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
    window: WindowRef,
    cmd: &Command,
) -> Option<Box<str>> {
    let menu = cmd.menu.as_deref()?;
    let maps = ex.maps.as_ref()?;
    let app: AppId = ex.desktop.observe(window).ok()?.app;
    let chord = maps.shortcut(&app, menu, ex.clock.now())?;
    hands.can_send_keys(&chord).then_some(chord)
}

/// Самая длинная строка списка команд в контексте мозга, знаков.
const IDS_MAX: usize = 420;

/// Самая длинная строка выученных команд в контексте мозга, знаков.
const LEARNED_MAX: usize = 400;

/// Команды для мозга: из рукописного пакета и выученные у этой программы.
pub(crate) fn front_commands<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    window: WindowRef,
) -> Option<String> {
    let app = ex.desktop.observe(window).ok().map(|s| s.app);
    let learned = app.and_then(|a| learned().hint(a.as_str(), LEARNED_MAX));
    match (hand_commands(ex, window), learned) {
        (Some(h), Some(l)) => Some(h + &l),
        (h, l) => h.or(l),
    }
}

/// Строка команд пакета окна впереди для контекста мозга: `save, find, go_line <number>`.
/// Только когда у программы есть свой пакет (общий список «любой программы» мозгу не нужен).
/// Длинный список обрезается по запятой.
fn hand_commands<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    window: WindowRef,
) -> Option<String> {
    let exe = ex.desktop.window_exe(window).ok().flatten()?;
    let pack = books(ex).by_exe(&exe)?;
    let mut line = pack.ids_line();
    if line.chars().count() > IDS_MAX {
        let cut = line
            .char_indices()
            .nth(IDS_MAX)
            .map_or(line.len(), |(i, _)| i);
        line.truncate(line[..cut].rfind(", ").unwrap_or(cut));
    }
    Some(format!("команды ({}, `cmd <команда>`): {line}\n", pack.app))
}

/// Почему эту команду нельзя выполнить не по прямым словам хозяина.
fn not_for_brain<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    window: WindowRef,
    cmd: &Command,
) -> Option<&'static str> {
    if matches!(req.origin, alfred_domain::Origin::Owner { .. }) {
        return None;
    }
    if cmd.owner_only {
        return Some("это делаю только по вашей прямой просьбе");
    }
    crate::hands::command_refusal(ex, window, &cmd.id)
}

/// Кому команда: программе, которую это дело только что открыло, иначе окну впереди. Игре команд
/// не даём: это клавиши.
fn command_window<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
) -> Result<WindowRef, ActionOutcome> {
    let window = if let Some(opened) = ex.just_opened() {
        opened?
    } else {
        let front = ex.desktop.foreground().map_err(|e| fail(&e))?;
        front.ok_or(ActionOutcome::Failed(FailReason::NotFound))?
    };
    vet_game(ex, window).map(|()| window)
}

/// Программа, которой идёт команда.
struct Front<'a> {
    exe: Option<Box<str>>,
    pack: Option<&'a Pack>,
    app: Option<AppId>,
}

impl<'a> Front<'a> {
    fn of<D: Desktop>(desk: &D, window: WindowRef, book: &'a PackBook) -> Self {
        let exe = desk.window_exe(window).ok().flatten();
        Self {
            pack: exe.as_deref().and_then(|exe| book.by_exe(exe)),
            app: desk.observe(window).ok().map(|s| s.app),
            exe,
        }
    }

    /// Её ли назвали: именем пакета, своим или файлом, `chrome` это `chrome.exe`.
    fn is(&self, name: &str) -> bool {
        let file = self.exe.as_ref().map(|exe| exe.to_lowercase());
        self.pack.is_some_and(|p| &*p.app == name)
            || self.app.as_ref().is_some_and(|app| app.as_str() == name)
            || file.is_some_and(|file| file.strip_suffix(".exe") == Some(name))
    }
}

/// Вкладки открывает полоса: она видит, что вкладка появилась. О голых клавишах мозг узнал бы только
/// «нажаты» и открыл бы вторую.
fn by_the_strip<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    pack: Option<&Pack>,
    command: &str,
    cancel: &CancelToken,
) -> Option<ActionOutcome> {
    let op = tab_many::by_command(pack?, command)?;
    let kind = ActionKind::WebTab { op };
    let req = ActionRequest {
        kind,
        ..req.clone()
    };
    Some(ex.execute_once(&req, cancel))
}

/// Команда записана в журнал и вот-вот уйдёт: в какое окно. «Вставь» кладёт новый текст, как и набор:
/// в программе, которую открыла эта же просьба, ему нужен чистый лист.
fn begun_in<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    window: WindowRef,
    command: &str,
    cancel: &CancelToken,
) -> Result<WindowRef, ActionOutcome> {
    ex.log.begin(req).map_err(|e| not_logged(&e))?;
    if command != "paste" {
        return Ok(window);
    }
    match clean_sheet(ex, window, cancel) {
        Ok(Paper::Same) => Ok(window),
        Ok(Paper::New(sheet)) => Ok(sheet),
        Err(refused) => {
            ex.log.finish(req.id, &refused);
            Err(refused)
        }
    }
}

/// Выполнить команду пакета.
pub(crate) fn run<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    app: Option<&str>,
    command: &str,
    arg: Option<&str>,
    cancel: &CancelToken,
) -> ActionOutcome {
    if cancel.is_cancelled() {
        return cancelled_before();
    }
    let Some(hands) = ex.hands.as_deref() else {
        return no_hands();
    };
    let window = match command_window(ex) {
        Ok(w) => w,
        Err(refused) => return refused,
    };
    let book = books(ex);
    let front = Front::of(&ex.desktop, window, book);
    // Названная программа обязана быть впереди: клавиши чужому окну не шлём.
    if app.is_some_and(|name| !front.is(name)) {
        return refuse("программа не впереди");
    }
    if let Some(outcome) = by_the_strip(ex, req, front.pack, command, cancel) {
        return outcome;
    }
    let Front {
        pack, app: front, ..
    } = front;
    let store = learned();
    // Рукописные команды главнее выученных.
    let hand = pack
        .and_then(|p| p.command(command))
        .or_else(|| book.generic().and_then(|g| g.command(command)));
    let taught = match (hand, &front) {
        (None, Some(f)) => store.command(f.as_str(), command),
        _ => None,
    };
    let Some(cmd) = hand.or(taught.as_ref()) else {
        return ActionOutcome::Failed(FailReason::NotFound);
    };
    if let Some(why) = not_for_brain(ex, req, window, cmd) {
        return refuse(why);
    }
    // Опасную выученную команду защита должна была спросить: иначе не делаем.
    let asked = matches!(&req.kind, ActionKind::AppCommand { cmd } if cmd.risk != Reversibility::Reversible);
    if taught.is_some() && !asked && risk_of(cmd) != Reversibility::Reversible {
        return refuse("опасная команда без подтверждения");
    }
    if !cmd.arg.accepts(arg) {
        return refuse("у команды неверный аргумент");
    }
    let learned = match cmd.steps.as_ref() {
        [Step::Keys(_)] => learned_chord(ex, hands, window, cmd),
        _ => None,
    };
    let ready = prepared(cmd, learned.as_deref(), arg);
    // Всё или ничего: непонятная клавиша или руки без клавиш отказывают до первой отправки.
    if !ready.iter().all(|s| match s {
        Ready::Keys(k) if learned.is_some() => hands.can_send_keys(k),
        Ready::Keys(k) => hands.can_send_sequence(k),
        Ready::Type(t) => !t.is_empty(),
        _ => true,
    }) {
        return refuse("клавиши недоступны");
    }
    let window = match begun_in(ex, req, window, command, cancel) {
        Ok(window) => window,
        Err(refused) => return refused,
    };
    let trial = cmd.unverified && taught.is_some();
    // Одна клавиша пункта меню: «сделано» без видимой перемены не говорим.
    let item = cmd.menu.is_some() && matches!(ready.as_slice(), [Ready::Keys(_)]);
    let seen = (trial || item).then(|| look(ex, hands, window));
    let mut begun = false;
    let mut outcome = steps(
        ex,
        req,
        hands,
        window,
        &ready,
        learned.is_some(),
        cmd,
        cancel,
        &mut begun,
    );
    let mut moved = false;
    if let (Some(seen), [Ready::Keys(chord)]) = (&seen, ready.as_slice())
        && matches!(&outcome, ActionOutcome::Done { evidence } if evidence.proof == Proof::KeysSent)
    {
        moved = changed(ex, hands, window, seen);
        if item {
            let sure = confirmed(ex, front.as_ref(), chord, learned.is_some());
            outcome = judged(ex, window, outcome, moved, sure);
        }
    }
    ex.log.finish(req.id, &outcome);
    // Первая живая проба непроверенной клавиши: отказ удаляет команду, видимая перемена в окне
    // подтверждает; тишина не говорит ничего, команда остаётся непроверенной.
    if trial && let (Some(seen), Some(front)) = (seen, &front) {
        match &outcome {
            o if proves_useless(o) => store.settle(front.as_str(), command, false),
            ActionOutcome::Done { .. } if moved || changed(ex, hands, window, &seen) => {
                store.settle(front.as_str(), command, true);
            }
            _ => {}
        }
    }
    // Не нашёлся поздний шаг, а начало уже сделано: «ничего не сделано» было бы неправдой, и
    // мозг повторил бы его.
    if proves_useless(&outcome) && begun {
        return refuse("начал, но следующего шага в окне не нашёл");
    }
    outcome
}

/// Итог клавиши пункта меню: перемена видна — «сделано»; не видна, но клавишу знает сама
/// программа — «клавиши нажаты»; иначе «не уверен».
fn judged<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    window: WindowRef,
    sent: ActionOutcome,
    moved: bool,
    confirmed: bool,
) -> ActionOutcome {
    if moved {
        done(&ex.desktop, window, Proof::Observed)
    } else if confirmed {
        sent
    } else {
        ActionOutcome::Unknown
    }
}

/// Шаги команды с подставленным аргументом; выученная клавиша заменяет шаги пакета.
fn prepared<'a>(cmd: &'a Command, learned: Option<&'a str>, arg: Option<&str>) -> Vec<Ready<'a>> {
    if let Some(chord) = learned {
        return vec![Ready::Keys(chord)];
    }
    cmd.steps
        .iter()
        .map(|s| match s {
            Step::Keys(k) => Ready::Keys(k),
            Step::Type(t) => Ready::Type(t.replace("{arg}", arg.unwrap_or(""))),
            Step::Ui(n) => Ready::Ui(n),
            Step::Wait(ms) => Ready::Wait(Duration::from_millis(u64::from(*ms))),
            Step::WaitInput(ms) => Ready::WaitInput(Duration::from_millis(u64::from(*ms))),
        })
        .collect()
}

/// Подтверждает ли сама программа эту клавишу: выучена из её карты или стоит у пункта в окне.
fn confirmed<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    app: Option<&AppId>,
    chord: &str,
    learned: bool,
) -> bool {
    learned
        || app
            .zip(ex.maps.as_ref())
            .is_some_and(|(a, m)| m.has_chord(a, chord, ex.clock.now()))
}

/// Доказывает ли отказ, что команда бесполезна: нужного элемента нет. Отмена, пропавшее окно,
/// чужой фокус, «руки заняты» и тайм-аут говорят о моменте, а не о команде: верную выученную
/// команду из-за них не удаляем.
const fn proves_useless(o: &ActionOutcome) -> bool {
    matches!(o, ActionOutcome::Failed(FailReason::NotFound))
}

#[allow(clippy::too_many_arguments)]
fn steps<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    hands: &dyn UiHands,
    window: WindowRef,
    ready: &[Ready<'_>],
    learned: bool,
    cmd: &Command,
    cancel: &CancelToken,
    begun: &mut bool,
) -> ActionOutcome {
    // Диалоги, бывшие до первой отправки: «открылся» значит «появился новый», не «был».
    let before: Vec<WindowRef> = ex.desktop.dialogs_of(window.pid).unwrap_or_default();
    // Что было в фокусе до клавиш: «палитра открылась» — это новое поле, а не прежнее.
    let mut focus_before = hands.focused_element().ok().flatten();
    for (i, step) in ready.iter().enumerate() {
        if i > 0 && cancel.is_cancelled() {
            return cancelled_after();
        }
        // Перед каждым шагом после первого окно впереди должно быть тем же: ввод и нажатия
        // идут «в фокус», и если он ушёл, текст попал бы в чужое окно.
        if i > 0
            && !matches!(step, Ready::Wait(_) | Ready::WaitInput(_))
            && !still_front(ex, window)
        {
            return refuse("окно впереди сменилось, дальше не продолжаю");
        }
        match step {
            Ready::Keys(k) => {
                if i > 0 {
                    focus_before = hands.focused_element().ok().flatten();
                }
                let sent = if learned {
                    hands.send_keys(window, k)
                } else {
                    hands.send_sequence(window, k)
                };
                if let Err(e) = sent {
                    return fail(&e);
                }
            }
            Ready::Type(t) => {
                let owner = matches!(req.origin, alfred_domain::Origin::Owner { .. });
                if let Some(why) = crate::hands::typing_refusal(ex, window, t, owner) {
                    return refuse(why);
                }
                if let Err(e) = crate::hands::type_into(ex, window, t) {
                    return fail(&e);
                }
            }
            Ready::Ui(name) => {
                let el = match ui_ops::locate(ex, hands, None, window, name, ui_ops::PRESS, true) {
                    Ok(el) => el,
                    Err(o) => return o,
                };
                let allowed = ui_ops::vet(req, &el)
                    .and_then(|()| crate::question::vet(ex, req, hands, window, &el.name));
                if let Err(o) = allowed {
                    return o;
                }
                ex.pressed.pressing(&el.name);
                let r = hands.invoke(window, &el, ex.cfg.press_deadline);
                // «Нет такого» только про пропавший элемент: из-за занятой программы верную
                // выученную команду не удаляем.
                let pressed = invoked(&ex.desktop, window, r);
                if !matches!(pressed, ActionOutcome::Done { .. }) {
                    return pressed;
                }
            }
            Ready::Wait(d) => ex.clock.sleep(*d),
            Ready::WaitInput(d) => wait_new_input(ex, hands, window, focus_before.as_ref(), *d),
        }
        *begun = true;
    }
    if cmd.dialog && dialog_appeared(ex, window, &before) {
        return done(&ex.desktop, window, Proof::DialogOpened);
    }
    done(&ex.desktop, window, Proof::KeysSent)
}

/// Ждать, пока в фокусе окажется поле ввода, которого не было до клавиш. Не дождались
/// за срок (или программа фокус не отдаёт) — прошёл весь срок, как фиксированная пауза.
fn wait_new_input<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
    window: WindowRef,
    before: Option<&alfred_desktop::Focused>,
    limit: Duration,
) {
    let start = ex.clock.now();
    loop {
        let elapsed = ex.clock.now().saturating_sub(start);
        if elapsed >= limit {
            return;
        }
        let now = hands.focused_element().ok().flatten();
        if now
            .as_ref()
            .is_some_and(|f| f.role == alfred_desktop::UiRole::Edit && Some(f) != before)
            && still_front(ex, window)
        {
            return;
        }
        ex.clock.sleep(FAST_POLL.min(limit.saturating_sub(elapsed)));
    }
}

/// Что видно в окне: фокус, диалоги, заголовок, окно впереди.
pub(crate) type Look = (
    Option<alfred_desktop::Focused>,
    Vec<WindowRef>,
    Option<Box<str>>,
    Option<WindowRef>,
);

pub(crate) fn look<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
    window: WindowRef,
) -> Look {
    (
        hands.focused_element().ok().flatten(),
        ex.desktop.dialogs_of(window.pid).unwrap_or_default(),
        ex.desktop.window_title(window).ok().flatten(),
        ex.desktop.foreground().ok().flatten(),
    )
}

/// Появилась ли видимая перемена за срок ожидания диалога.
fn changed<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
    window: WindowRef,
    before: &Look,
) -> bool {
    let limit = DIALOG_WAIT.min(ex.cfg.verify_wait);
    let start = ex.clock.now();
    loop {
        if look(ex, hands, window) != *before {
            return true;
        }
        if ex.clock.now().saturating_sub(start) >= limit {
            return false;
        }
        ex.clock.sleep(ex.cfg.poll_every);
    }
}

/// Окно впереди всё то же.
fn still_front<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    window: WindowRef,
) -> bool {
    matches!(ex.desktop.foreground(), Ok(Some(w)) if w == window)
}

/// Новый диалог над окном появился (ищется несколько раз, пока не выйдет срок).
fn dialog_appeared<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    window: WindowRef,
    before: &[WindowRef],
) -> bool {
    let limit = DIALOG_WAIT.min(ex.cfg.verify_wait);
    let start = ex.clock.now();
    loop {
        if ex
            .desktop
            .dialogs_of(window.pid)
            .is_ok_and(|d| d.iter().any(|w| !before.contains(w)))
        {
            return true;
        }
        if ex.clock.now().saturating_sub(start) >= limit {
            return false;
        }
        ex.clock.sleep(ex.cfg.poll_every);
    }
}

#[cfg(test)]
mod settle_tests {
    use super::*;

    #[test]
    fn only_a_missing_element_deletes_a_learned_command() {
        assert!(proves_useless(&ActionOutcome::Failed(FailReason::NotFound)));
        for o in [
            ActionOutcome::Failed(FailReason::Timeout),
            ActionOutcome::Failed(FailReason::LaunchFailed {
                detail: "окно впереди сменилось".into(),
            }),
            ActionOutcome::Cancelled {
                before_start: false,
                observed: None,
            },
            ActionOutcome::Unknown,
        ] {
            assert!(!proves_useless(&o), "{o:?}");
        }
    }
}
