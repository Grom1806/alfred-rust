//! `alfred --practice ПРОГРАММА [УМЕНИЕ]`: уроки мастерства в настоящей программе.
//!
//! Если карты нет или программа обновилась, урок сначала снимает карту в этом же своём окне.
//! Программу открывает сам Альфред, и только если её окон ещё нет: чужих документов на листе
//! быть не может. Лист должен быть доказанно своим ([`OwnSheet`]). Без команды то же самое
//! делает [`crate::lessons::solo`], когда хозяина нет за компьютером.

use std::cell::RefCell;
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

use alfred_app_maps::AppMap;
use alfred_desktop::{
    Desktop, DesktopError, Stop, ToggleState, UiHands, UiQuery, UiRect, UiRole, WindowEyes,
};
use alfred_domain::{ActionOutcome, AppId, FailReason, Proof, TurnEvent};
use alfred_exec::{controls, see};
use alfred_lessons::obstacle::{Cures, Kind};
use alfred_lessons::{
    Book, Cause, Expect, Key, Learned, Lexicon, Miss, POLL, Picture, Sheet, Skill, Steps, Trait,
    curriculum, remember, same_number, steady, summary, teaches, traits, zero_round_with,
};
use alfred_sight::{luma_at, snug};
use alfred_turn::{
    CancelToken, MASTERY_FILE, MapStore, MemoryIntentLog, SystemClock, TurnConfig, TurnEngine,
};
use alfred_windows::WindowsDesktop;

use crate::lessons::own_sheet::{OwnSheet, asks};
use crate::mind::config::Backend;
use crate::setup::engine::{CliEngine, pick_desktop, pick_settings};
use crate::setup::log::CliLog;

mod clear;
mod rounds;

/// Файл выученных синонимов рядом с книгой.
const LEXICON_FILE: &str = "lexicon.jsonl";
/// Что помогало от препятствий на уроках.
const CURES_FILE: &str = "cures.jsonl";
/// Сколько ждём после запуска из терминала, прежде чем следить за вводом хозяина.
const START_QUIET: Duration = Duration::from_secs(1);
/// Дольше этого после шага не ждём, что окно перестанет меняться.
const SETTLE: Duration = Duration::from_millis(350);
/// Столько окно должно простоять после перемены: сначала меняется нажатая кнопка, лист позже.
const REST: Duration = Duration::from_millis(120);
/// Дольше этого запоздавшей перерисовки не ждём; платит только способ без следа.
const LATE: Duration = Duration::from_millis(1500);
/// Полпериода мигания курсора.
const BLINK: Duration = Duration::from_millis(530);
/// Дольше этого состояние одной кнопки при сверке не ждём. Свободный поток чтения может ещё не
/// знать окна и сперва читает его целиком, у Excel это 2500 элементов.
const CHECK_WAIT: Duration = Duration::from_secs(4);
/// Сколько раз переспросить об итоге.
const CHECK_TRIES: usize = 4;
/// Подписей для мозга, знаков.
const LABELS: usize = 6000;

fn print(text: &str) {
    let _ = crate::setup::out::print_line(text);
}

/// Лист в окне, которое открыл Альфред.
struct LiveSheet<'a> {
    engine: &'a mut CliEngine,
    desktop: &'a WindowsDesktop,
    own: &'a OwnSheet,
    began: Instant,
    /// Пора уступить компьютер.
    stop: &'a dyn Fn() -> bool,
    /// Чем кончилась последняя проба каждого способа.
    misses: &'a RefCell<Vec<Miss>>,
    /// Окно на прошлом снимке: пока оно такое же, программа могла ещё не успеть перерисоваться.
    seen: Option<Picture>,
    /// Где лист был в прошлый раз и в каком окне.
    place: Option<(UiRect, UiRect)>,
    /// Каким лист нашла сетка и до чего доведены его края: пока сетка даёт то же, края те же.
    /// Иначе кнопка, сдвинувшаяся рядом на пиксель, меняла бы размер снимка и сходила за след.
    edges: Option<(UiRect, UiRect)>,
    /// Программа не отдаёт свои кнопки: обычно в ней не закончен ввод в ячейку или поле.
    editing: bool,
    /// Программа из ячеек: фокус хоть раз стоял в ячейке.
    cells: bool,
    /// Набор в ячейке не закончен: до его конца программа не принимает команд.
    pending: bool,
    /// Почему не вышло узнать, спрашивает ли программа; `None`: узнали.
    blind: Option<String>,
    /// Что было видно при последней сверке итога, числами: для отчёта.
    doubt: String,
    /// Что раньше помогало от препятствий.
    cures: Cures,
    /// Какими подписями программа зовёт понятия.
    lex: &'a Lexicon,
}

impl LiveSheet<'_> {
    /// Что говорят сейчас кнопки и поля этого понятия. Несколько похожих подписей: верим только
    /// единодушному ответу.
    fn ask_buttons(&mut self, what: Expect, concept: &str, roles: &[UiRole]) -> Option<bool> {
        let window = self.own.window;
        let all = match self.desktop.find(window, &UiQuery::new("", None)) {
            Ok(all) => all,
            Err(e) => {
                self.doubt = format!("окно не прочитано: {e}");
                return None;
            }
        };
        let (mut yes, mut no, mut mute, mut failed) = (0, 0, 0, 0);
        let mut why = String::new();
        for e in &all {
            if !roles.contains(&e.role) || !self.lex.is(concept, &e.name) {
                continue;
            }
            let state = match UiHands::read(self.desktop, window, e, CHECK_WAIT) {
                Ok(state) => state,
                Err(e) => {
                    failed += 1;
                    why = format!(" ({e})");
                    continue;
                }
            };
            let holds = match what {
                Expect::Field(_, want) => state.value.as_deref().map(|v| same_number(v, want)),
                _ => state.toggle.map(|t| t == ToggleState::On),
            };
            match holds {
                Some(true) => yes += 1,
                Some(false) => no += 1,
                None => mute += 1,
            }
        }
        self.doubt = format!(
            "элементов {}, верно {yes}, неверно {no}, без состояния {mute}, не ответили {failed}{why}",
            all.len()
        );
        match (yes, no) {
            (1.., 0) => Some(true),
            (0, 1..) => Some(false),
            _ => None,
        }
    }
}

impl Sheet for LiveSheet<'_> {
    fn run(&mut self, plan: &str) -> Steps {
        let mut steps = Steps {
            total: plan.lines().count(),
            ..Steps::default()
        };
        let (mut at, mut why, mut cause) = (None, String::new(), Cause::NoTrace);
        // Прошлый способ мог оставить вопрос или незаконченный ввод.
        let clear = self.clear_way();
        self.back_to_cell();
        // Построчно: перед каждым шагом окно обязано быть впереди, иначе шаг ушёл бы хозяину.
        for line in plan.lines() {
            if clear.is_err() || self.interrupted() {
                at = Some(line.to_owned());
                match (&clear, self.blind.take()) {
                    // Отдельно от настоящего вопроса: лечится иначе.
                    (Err(Kind::Message | Kind::Question), Some(e)) => {
                        why = format!("could not check whether the program asks something: {e}");
                    }
                    (Err(kind), _) => blocked(*kind).clone_into(&mut why),
                    (Ok(()), _) => NOT_FRONT.clone_into(&mut why),
                }
                cause = self.trouble().unwrap_or(Cause::Interrupted);
                break;
            }
            if self.pending && !continues(line) {
                PENDING.clone_into(&mut why);
                cause = Cause::Other;
                at = Some(line.to_owned());
                break;
            }
            let in_cell = self.in_cell();
            let mut last = self.step(line);
            let typed = |l: &str| l.starts_with("type ") || l.starts_with("set ");
            // Только сразу после ввода: любой другой удачный шаг значит, что ввод уже закончен.
            let typed = plan.lines().take(steps.done).last().is_some_and(typed);
            // Кнопки спят, пока в ячейке или поле не закончен ввод: заканчиваем его и повторяем.
            if typed && last.as_ref().is_some_and(unfinished) && self.commit() {
                last = self.step(line);
            }
            let Some(ActionOutcome::Done { evidence } | ActionOutcome::AlreadyDone { evidence }) =
                last
            else {
                why = last
                    .as_ref()
                    .map_or_else(|| "not executed".to_owned(), reason);
                cause = self.trouble().unwrap_or_else(|| cause_of(last.as_ref()));
                // Дальше шаги опираются на этот: продолжать вслепую незачем.
                at = Some(line.to_owned());
                break;
            };
            if self.refused_by_message() {
                MESSAGE.clone_into(&mut why);
                cause = Cause::Question;
                at = Some(line.to_owned());
                break;
            }
            // Набор начинается вводом из ячейки и кончается, когда фокус снова в ней.
            self.pending = (self.pending || in_cell && line.starts_with("type "))
                && !if line.starts_with("key ") {
                    self.cell_again()
                } else {
                    self.in_cell()
                };
            steps.done += 1;
            if matches!(evidence.proof, Proof::StateRead | Proof::ValueRead) {
                steps.proven += 1;
            }
        }
        self.drop_input(&mut steps, &mut at, &mut why);
        // Сообщение об ошибке появляется не сразу: последний шаг тоже мог быть отвергнут.
        if at.is_none() {
            std::thread::sleep(REST);
            if self.refused_by_message() {
                MESSAGE.clone_into(&mut why);
                cause = Cause::Question;
                at = plan.lines().last().map(str::to_owned);
                steps.done = steps.done.saturating_sub(1);
            }
        }
        let mut misses = self.misses.borrow_mut();
        misses.retain(|m| m.way != plan);
        misses.push(Miss {
            way: plan.to_owned(),
            at,
            why,
            cause,
        });
        steps
    }

    fn picture(&mut self) -> Option<Picture> {
        let window = self.own.window;
        // Ждём, пока окно перестанет меняться. Если оно вовсе не
        // изменилось с прошлого раза, ждём до конца: возможно, ещё не перерисовано.
        let before = self.seen.take();
        self.seen = steady(
            REST,
            SETTLE,
            POLL,
            || {
                let frame = WindowEyes::frame(self.desktop, window)?;
                let (width, luma) = luma_at(&frame, frame.rect)?;
                Some(Picture { width, luma })
            },
            |a, b| {
                let (Some(a), Some(b)) = (a, b) else {
                    return false;
                };
                !a.differs(b) && before.as_ref().is_none_or(|old| b.differs(old))
            },
        );
        let elements = self.desktop.find(window, &UiQuery::new("", None));
        // Запрет читать дерево — не ввод: «Escape» вместо отмены оставил бы сделанное на листе.
        self.editing = matches!(elements, Err(DesktopError::UiBusy));
        let unread = elements.is_err();
        // Только лист: кнопки меняют вид и сами. Пока ввод не закончен, кнопок не узнать: лист
        // там же, где был. Лист не найден — судим по всему окну.
        let found = elements.ok().and_then(|e| {
            let taken = controls(&e);
            let (frame, area) = see(self.desktop, window, &taken)?;
            let snugged = match self.edges {
                Some((grid, edges)) if grid == area => edges,
                _ => snug(frame.rect, &taken, area),
            };
            self.edges = Some((area, snugged));
            Some((frame, snugged))
        });
        let (frame, area) = found.or_else(|| {
            let frame = WindowEyes::frame(self.desktop, window)?;
            let area = match self.place {
                Some((area, rect)) if unread && rect == frame.rect => area,
                _ => frame.rect,
            };
            Some((frame, area))
        })?;
        self.place = Some((area, frame.rect));
        let (width, luma) = luma_at(&frame, area)?;
        Some(Picture { width, luma })
    }

    fn count(&mut self, words: &[String]) -> Option<usize> {
        // Только на листе: набранное в поиск ленты или в боковое поле отменяется там же и сошло
        // бы за след.
        let (area, _) = self.place?;
        self.desktop.count_text(self.own.window, words, area).ok()
    }

    fn holds(&mut self, what: Expect) -> Option<bool> {
        let (concept, roles): (_, &[UiRole]) = match what {
            Expect::On(c) => (c, &[UiRole::Button, UiRole::CheckBox]),
            Expect::Field(c, _) => (c, &[UiRole::Edit, UiRole::ComboBox]),
            Expect::Shown(_) => return None,
        };
        // Лента обновляет кнопки с опозданием, а занятая программа отвечает не с первого раза:
        // «нет» и «не прочитано» переспрашиваются.
        let mut told = None;
        for ask in 0..CHECK_TRIES {
            if ask > 0 {
                std::thread::sleep(REST);
            }
            if (self.stop)() {
                return None;
            }
            told = self.ask_buttons(what, concept, roles);
            if told == Some(true) {
                break;
            }
        }
        told
    }

    fn unread(&mut self, what: Expect) {
        let doubt = std::mem::take(&mut self.doubt);
        print(&format!(
            "проверка пропущена, итог не прочитан ({what:?}): {doubt}"
        ));
    }

    fn wrong(&mut self, what: Expect) {
        if let Some(last) = self.misses.borrow_mut().last_mut() {
            last.at = Some("the end".to_owned());
            last.why = match what {
                Expect::On(c) => format!("the program shows {c} is off for the result"),
                Expect::Shown(v) => format!("the program does not show {v} on the sheet"),
                Expect::Field(c, v) => format!("the field {c} does not show {v}"),
            };
        }
    }

    fn no_trace(&mut self, seen: String) {
        if let Some(last) = self.misses.borrow_mut().last_mut() {
            last.why = seen;
        }
    }

    fn blink(&mut self) {
        std::thread::sleep(BLINK);
    }

    fn linger(&mut self) {
        let window = self.own.window;
        let until = Instant::now() + LATE;
        while Instant::now() < until && !(self.stop)() {
            std::thread::sleep(REST);
            let now = WindowEyes::frame(self.desktop, window)
                .and_then(|frame| luma_at(&frame, frame.rect))
                .map(|(width, luma)| Picture { width, luma });
            if let (Some(now), Some(old)) = (&now, &self.seen)
                && now.differs(old)
            {
                return;
            }
        }
    }

    fn undo(&mut self) -> bool {
        let window = self.own.window;
        // Правку закрывает сама отмена ниже: здесь «Escape» отменил бы только её.
        let editing = std::mem::take(&mut self.editing);
        let clear = self.clear_for_undo();
        self.editing |= editing;
        clear
            // Незаконченный ввод отменяет «Escape»: «отменить» до него ещё не дошло бы.
            && if std::mem::take(&mut self.editing) {
                self.desktop.send_sequence(window, "escape").is_ok()
            } else {
                self.desktop.send_keys(window, "ctrl+z").is_ok()
            }
    }

    fn now_ms(&self) -> u64 {
        u64::try_from(self.began.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn interrupted(&mut self) -> bool {
        // Другое окно или другой документ впереди: компьютер хозяйский.
        (self.stop)() || !self.own.in_front(self.desktop)
    }
}

/// Для мозга: сам текст сообщения чужой, он не пересказывается.
const MESSAGE: &str = "the program showed an error message and refused this step";

const PENDING: &str =
    "the typed text is still being entered in the cell, finish it with `key enter` first";

/// Продолжает ли строка набор в ячейке: клавиши без сочетаний и сам текст.
fn continues(line: &str) -> bool {
    line.starts_with("type ")
        || line
            .strip_prefix("key ")
            .is_some_and(|k| !k.contains("ctrl") && !k.contains("alt") && !k.contains("f2"))
}

/// Сколько раз после клавиши переспросить, вернулся ли фокус в ячейку.
const FOCUS_TRIES: usize = 6;
/// Сколько раз перечитать окно перед отменой, если оно не прочиталось.
const BLIND_TRIES: usize = 4;

const NOT_FRONT: &str = "the sheet is no longer in front";

/// Что не дало даже начать способ, словами для мозга и отчёта.
const fn blocked(kind: Kind) -> &'static str {
    match kind {
        Kind::Foreign => NOT_FRONT,
        Kind::Hung => "the program does not respond",
        Kind::Message | Kind::Question => "the program asks a question and waits for an answer",
        _ => "the previous input could not be finished",
    }
}

/// Программа не отдаёт свои кнопки: обычно в ней не закончен ввод.
fn unfinished(outcome: &ActionOutcome) -> bool {
    matches!(outcome, ActionOutcome::Failed(FailReason::LaunchFailed { detail })
        if *detail == DesktopError::UiBusy.to_string())
}

impl LiveSheet<'_> {
    /// Вернулся ли фокус в ячейку. После клавиши программа переставляет его не мгновенно.
    fn cell_again(&mut self) -> bool {
        for _ in 0..FOCUS_TRIES {
            if self.in_cell() {
                return true;
            }
            std::thread::sleep(GLANCE);
        }
        self.in_cell()
    }

    /// Препятствия перед отменой. «Не прочитали» бывает на мгновение, настоящий вопрос нет.
    fn clear_for_undo(&mut self) -> bool {
        for left in (0..BLIND_TRIES).rev() {
            let Err(kind) = self.clear_way() else {
                return true;
            };
            let Some(e) = self.blind.take() else {
                print(&format!("отмену не нажать: {}", blocked(kind)));
                return false;
            };
            if left == 0 || self.interrupted() {
                print(&format!("отмену не нажать: окно не прочиталось ({e})"));
                return false;
            }
            std::thread::sleep(SETTLE);
        }
        false
    }

    /// Стоит ли фокус в ячейке таблицы. Не прочитать — нет.
    fn in_cell(&mut self) -> bool {
        let cell = self.desktop.focused_is_cell().unwrap_or(false);
        self.cells |= cell;
        cell
    }

    /// В программе из ячеек прошлый способ мог оставить фокус на ленте: набранное ушло бы туда.
    fn back_to_cell(&mut self) {
        self.pending = false;
        if !self.in_cell() && self.cells && !asks(self.desktop) && !self.interrupted() {
            let _ = self.desktop.send_sequence(self.own.window, "escape");
            std::thread::sleep(REST);
        }
    }

    /// Незаконченный набор снять, а способ, который на нём кончился, не засчитывать: иначе
    /// следующий дописал бы своё в ту же ячейку.
    fn drop_input(&mut self, steps: &mut Steps, at: &mut Option<String>, why: &mut String) {
        if !std::mem::take(&mut self.pending) {
            return;
        }
        if at.is_none() {
            steps.done = steps.done.saturating_sub(1);
            *at = Some("the end".to_owned());
            PENDING.clone_into(why);
        }
        if !asks(self.desktop) && !self.interrupted() {
            let _ = self.desktop.send_sequence(self.own.window, "escape");
            std::thread::sleep(REST);
        }
    }

    /// Исполнить одну строку способа.
    fn step(&mut self, line: &str) -> Option<ActionOutcome> {
        let reply = stoppable(|cancel| self.engine.run_plan([format!("{line}\n")], false, cancel));
        reply.events.into_iter().rev().find_map(|e| match e {
            TurnEvent::Outcome { outcome, .. } => Some(outcome),
            _ => None,
        })
    }

    /// Закончить ввод на своём листе клавишей «Enter». На вопрос программы она не отвечает и
    /// кнопку в фокусе не нажимает; фокус не прочитать — не нажимаем вовсе.
    fn commit(&mut self) -> bool {
        let command = |role| {
            matches!(
                role,
                UiRole::Button
                    | UiRole::MenuItem
                    | UiRole::Hyperlink
                    | UiRole::Tab
                    | UiRole::CheckBox
                    | UiRole::RadioButton
            )
        };
        !asks(self.desktop)
            && matches!(self.desktop.focused_element(), Ok(Some(f)) if !command(f.role))
            && !self.interrupted()
            && self.desktop.send_sequence(self.own.window, "enter").is_ok()
    }

    /// Не показала ли программа сообщение с одной кнопкой «ОК»; такое сразу закрывается.
    fn refused_by_message(&mut self) -> bool {
        let shown = !(self.stop)() && self.own.acknowledge(self.desktop);
        // Поле или ячейка после отказа остаются в правке: первым нужен «Escape».
        self.editing |= shown;
        shown
    }

    /// Что с самой программой: зависла или задала вопрос.
    fn trouble(&self) -> Option<Cause> {
        let window = self.own.window;
        if !alfred_windows::wait_until_responsive(window.handle, 1) {
            return Some(Cause::Hang);
        }
        let asked = self
            .desktop
            .dialogs_of(window.pid)
            .is_ok_and(|d| !d.is_empty());
        asked.then_some(Cause::Question)
    }
}

/// Код причины по итогу шага.
fn cause_of(outcome: Option<&ActionOutcome>) -> Cause {
    match outcome {
        Some(ActionOutcome::Failed(FailReason::NotFound)) => Cause::NoElement,
        Some(ActionOutcome::Ambiguous { .. }) => Cause::Ambiguous,
        Some(ActionOutcome::Failed(FailReason::WaitingForOwner)) => Cause::Question,
        Some(ActionOutcome::Cancelled { .. }) => Cause::Interrupted,
        _ => Cause::Other,
    }
}

/// Как часто во время шага смотреть, не вернулся ли хозяин.
const GLANCE: Duration = Duration::from_millis(50);

/// Шаг, который прерывается посередине, если хозяин тронул мышь или клавиатуру.
pub(super) fn stoppable<T>(step: impl FnOnce(&CancelToken) -> T) -> T {
    let cancel = CancelToken::new();
    let (done, wait) = std::sync::mpsc::channel::<()>();
    std::thread::scope(|s| {
        let token = cancel.clone();
        s.spawn(move || {
            while wait.recv_timeout(GLANCE) == Err(RecvTimeoutError::Timeout) {
                if crate::lessons::working::stopped() {
                    token.cancel();
                    return;
                }
            }
        });
        let out = step(&cancel);
        drop(done);
        out
    })
}

/// Снять карту в своём окне: раскрыть меню и вкладки, ничего не нажимая. `false` — вернулся
/// хозяин. `strict`: у чужого окна впереди фокус не забирать. Опасные пункты обход не раскрывает, а с первым касанием ввода всё возвращает.
pub(super) fn map_own(
    maps: &MapStore,
    id: &AppId,
    desktop: &WindowsDesktop,
    own: &OwnSheet,
    stop: &dyn Fn() -> bool,
    strict: bool,
) -> Result<bool, &'static str> {
    if stop() {
        return Ok(false);
    }
    if !own.in_front(desktop) {
        return Err("свой лист ушёл из-под окна: карту не снимаю");
    }
    let version = desktop.version_hint(own.window);
    remark(maps, id, &version, AppMap::begin_on_sheet)?;
    let explore = || {
        alfred_app_maps::explore_app(
            maps,
            id,
            &version,
            own.window,
            desktop,
            true,
            crate::lessons::learn::unix_now(),
            &alfred_windows::owner_came,
        )
        .map_err(|_| "карту снять не вышло")
    };
    let mut report = explore()?;
    // Без прежней карты отметить начало было негде: раздел, погубивший окно, иначе забылся бы.
    remark(maps, id, &version, AppMap::begin_on_sheet_kept)?;
    // У большой программы одного захода мало: меню съели бы всё время, а вкладки остались бы
    // непрочитанными. Изученные разделы второй раз не раскрываются.
    for _ in 1..MAP_ROUNDS {
        if report.stop != Some(Stop::Budget) || stop() {
            break;
        }
        report = explore()?;
    }
    if stop() {
        return Ok(false);
    }
    if report.stop == Some(Stop::Gone) {
        return Err("программа пропала во время изучения: этот раздел в следующий раз пропущу");
    }
    if report.stop == Some(Stop::Aborted) {
        return Err("обход прерван чужим вводом, хотя хозяина не видно: карта неполная");
    }
    // Обход листает вкладки и раскрывает меню: дальше можно, только вернувшись к своему листу.
    if let Err(why) = own.come_back(desktop, stop, strict) {
        return if stop() { Ok(false) } else { Err(why) };
    }
    remark(maps, id, &version, AppMap::finish_on_sheet)?;
    Ok(true)
}

/// Изменить отметки урока в карте этой версии программы. Карты нет — менять нечего.
fn remark(
    maps: &MapStore,
    id: &AppId,
    version: &str,
    change: fn(&mut AppMap),
) -> Result<(), &'static str> {
    if let Ok(Some(mut map)) = maps.load(id)
        && *map.version_hint == *version
    {
        change(&mut map);
        maps.save(&map).map_err(|_| "карта не записалась")?;
    }
    Ok(())
}

/// Движок рук без мозга, с картами программ.
pub(super) fn engine(maps: &MapStore) -> CliEngine {
    let desktop = pick_desktop(true);
    let apps = desktop.windows().map(crate::setup::apps::start);
    let mut engine = TurnEngine::new(
        desktop,
        SystemClock::new(),
        CliLog::Memory(MemoryIntentLog::new()),
        TurnConfig::default(),
    )
    .with_settings(pick_settings(true))
    .with_hands(Arc::new(WindowsDesktop::new()))
    .with_eyes(Arc::new(WindowsDesktop::new()))
    .with_maps(maps.clone());
    if let Some(apps) = apps {
        engine.extend_apps(apps.first);
    }
    engine
}

/// Почему шаг не вышел, коротко: для мозга и для отчёта об уроке.
fn reason(outcome: &ActionOutcome) -> String {
    match outcome {
        busy if unfinished(busy) => {
            "the program is busy: a cell or field is still being edited, finish it with `key enter` \
             first"
                .to_owned()
        }
        ActionOutcome::Failed(FailReason::LaunchFailed { detail }) => detail.clone(),
        ActionOutcome::Failed(why) => format!("{why:?}"),
        ActionOutcome::Ambiguous { .. } => "several elements with this name".to_owned(),
        ActionOutcome::Cancelled { .. } => "cancelled".to_owned(),
        _ => "result unknown".to_owned(),
    }
}

/// Почему умение не далось; `None` — далось. `learned` — то, что пойдёт в книгу.
fn blame(end: &Outcome, learned: Learned, stopped: bool) -> Option<Cause> {
    if end.learned == Learned::Stopped && stopped {
        Some(Cause::Interrupted)
    } else if !end.clean {
        Some(Cause::NotCleared)
    } else if matches!(learned, Learned::Best { .. }) {
        None
    } else {
        Some(end.misses.last().map_or(Cause::Other, |m| m.cause))
    }
}

/// Строка отчёта: способ и место, где он встал.
fn stuck(miss: &Miss) -> String {
    let way = miss.way.replace('\n', "; ");
    miss.at.as_ref().map_or_else(
        || format!("  {way}: следа на листе нет ({})", miss.why),
        |line| format!("  {way}: встал на «{line}», {}", miss.why),
    )
}

fn describe(skill: &Skill, learned: Learned) -> String {
    match learned {
        Learned::Best { trial, .. } => format!(
            "{}: освоено, оценка {:.0}, {} мс",
            skill.id, trial.score, trial.cost
        ),
        Learned::Limit(Some((_, t))) => {
            format!("{}: пока граница, лучшая оценка {:.0}", skill.id, t.score)
        }
        Learned::Limit(None) => format!("{}: ни один способ не сработал", skill.id),
        Learned::Stopped => format!("{}: прервано", skill.id),
    }
}

/// `alfred --practice ПРОГРАММА [УМЕНИЕ]`.
pub(crate) fn run(order: &[Backend], app: &str, only: Option<&str>) -> ExitCode {
    let Some(dir) = crate::lessons::learn::maps_dir(std::env::var_os("LOCALAPPDATA")) else {
        print("practice: нет LOCALAPPDATA");
        return ExitCode::FAILURE;
    };
    let plan = LessonPlan {
        order,
        dir: &dir,
        only,
        again: true,
    };
    // Отпускание Enter, которым запустили урок, ещё не рука хозяина.
    std::thread::sleep(START_QUIET);
    let _watch = alfred_windows::watch_owner();
    match plan.teach(app, &alfred_windows::owner_came) {
        Ok(end) => {
            for line in &end.lines {
                print(line);
            }
            if let Some(line) = summary(&end.causes) {
                print(&line);
            }
            if alfred_windows::owner_came() {
                print("прервано: вернулся хозяин, окно с пробным листом осталось");
                if let Some(why) = crate::lessons::working::why_stopped() {
                    print(&format!("  {why}"));
                }
            }
            ExitCode::SUCCESS
        }
        Err(why) => {
            print(&format!("practice {app}: {why}"));
            if why == PRIVATE
                && let Some(line) = summary(&[Cause::Private])
            {
                print(&line);
            }
            ExitCode::FAILURE
        }
    }
}

/// Что вышло из урока одной программы.
pub(crate) struct Taught {
    /// Строка на умение.
    pub(crate) lines: Vec<String>,
    /// Причина на каждое неудавшееся умение.
    causes: Vec<Cause>,
}

/// Кого и чему учить.
pub(crate) struct LessonPlan<'a> {
    /// Порядок мозгов: способы придумывает подписочный.
    pub(crate) order: &'a [Backend],
    /// Папка карт и книги.
    pub(crate) dir: &'a Path,
    /// Только это умение.
    pub(crate) only: Option<&'a str>,
    /// Повторять и умения, граница которых в этой версии уже признана.
    pub(crate) again: bool,
}

/// Чем кончился урок умения.
struct Outcome {
    learned: Learned,
    /// Не удалось проверить обязательный итог и нет подтверждённого победителя.
    unverified: bool,
    /// Способы последнего круга.
    ways: Vec<String>,
    /// Сколько раз спрошен мозг.
    asked: usize,
    /// Лист снова чист.
    clean: bool,
    /// Где встали способы, которые не вышли.
    misses: Vec<Miss>,
}

/// Чему ещё можно научиться в программе.
struct Syllabus {
    has: Vec<Trait>,
    labels: String,
    version: String,
    map: AppMap,
}

/// Сколько заходов даём изучению программы на своём листе.
const MAP_ROUNDS: usize = 4;

fn key(app: &str, skill: &str) -> Key {
    Key {
        app: app.to_owned(),
        skill: skill.to_owned(),
    }
}

const PRIVATE: &str = "в этой программе личные данные: не учусь";

fn syllabus(maps: &MapStore, id: &AppId) -> Result<Syllabus, &'static str> {
    if !alfred_app_maps::teachable(id) {
        return Err(PRIVATE);
    }
    let map = maps.load(id).ok().flatten().ok_or("нет карты")?;
    Ok(Syllabus {
        has: traits(map.nodes.iter().map(|n| &*n.name)),
        labels: alfred_app_maps::lesson_labels(&map, LABELS).ok_or("в карте нет подписей")?,
        version: map.version_hint.to_string(),
        map,
    })
}

/// Готовый курс есть только по карте, снятой на своём листе; иначе она снимется на уроке.
fn ready_course(maps: &MapStore, id: &AppId) -> Option<Syllabus> {
    let map = maps.load(id).ok().flatten()?;
    map.seen_on_sheet().then(|| syllabus(maps, id).ok())?
}

impl Taught {
    /// Записать итог умения в отчёт. Отдаёт то, что пойдёт в книгу, и причину неудачи.
    fn add(&mut self, skill: &Skill, end: &Outcome, stopped: bool) -> (Learned, Option<Cause>) {
        self.lines.push(format!(
            "{}, просьб к мозгу {}",
            describe(skill, end.learned),
            end.asked
        ));
        if !matches!(end.learned, Learned::Best { .. }) {
            self.lines.extend(end.misses.iter().map(stuck));
        }
        // Лист испортило само умение, а не хозяин: это тоже итог, иначе оно каждый день
        // закрывало бы дорогу следующим.
        let learned = if end.learned == Learned::Stopped && !stopped {
            Learned::Limit(None)
        } else {
            end.learned
        };
        let cause = blame(end, learned, stopped);
        self.causes.extend(cause);
        (learned, cause)
    }
}

impl LessonPlan<'_> {
    /// Следующее умение, которого ещё не было в этом уроке.
    fn next(&self, book: &Book, app: &str, s: &Syllabus, seen: &[&str]) -> Option<Skill> {
        curriculum(&s.has, |id| book.mastered(&key(app, id), &s.version))
            .into_iter()
            .find(|k| {
                !k.task.is_empty()
                    && !seen.contains(&k.id)
                    && self.only.is_none_or(|o| o == k.id)
                    && (self.again || book.open_question(&key(app, k.id), &s.version))
            })
    }

    /// Почему урока не будет, хотя карта есть.
    fn idle(&self, s: &Syllabus) -> String {
        if !teaches(&s.has) {
            "учиться нечему: по карте не видно ни одного знакомого умения"
        } else if self.only.is_some() {
            "учиться нечему: умение освоено, не подходит программе или ждёт опорных"
        } else {
            "учиться нечему: всё подходящее уже освоено или его граница известна"
        }
        .to_owned()
    }

    /// Есть ли чему учиться: без запуска программы, только по карте и книге. Карту, увиденную
    /// лишь мимоходом, урок дочитает сам — если в программе вообще есть документы.
    pub(crate) fn wants(&self, maps: &MapStore, book: &Book, id: &AppId) -> bool {
        if !alfred_app_maps::teachable(id) {
            return false;
        }
        match maps.load(id) {
            Ok(Some(map)) if !map.seen_on_sheet() => alfred_app_maps::has_documents(&map),
            _ => syllabus(maps, id).is_ok_and(|s| self.next(book, id.as_str(), &s, &[]).is_some()),
        }
    }

    /// Открыть программу, пройти умения и закрыть её.
    pub(crate) fn teach(&self, app: &str, stop: &dyn Fn() -> bool) -> Result<Taught, &'static str> {
        let id = AppId::new(app).ok_or("имя программы: строчные латинские буквы, цифры, -")?;
        if !alfred_app_maps::teachable(&id) {
            return Err(PRIVATE);
        }
        let maps = MapStore::new(self.dir);
        let mut book = Book::open(&self.dir.join(MASTERY_FILE)).map_err(|_| "книга не читается")?;
        // Без словаря урок идёт: пропадут только синонимы.
        let mut lex = Lexicon::open(&self.dir.join(LEXICON_FILE)).unwrap_or_default();
        let mut taught = Taught {
            lines: Vec::new(),
            causes: Vec::new(),
        };
        let ready = ready_course(&maps, &id);
        if let Some(c) = &ready
            && self.next(&book, app, c, &[]).is_none()
        {
            taught.lines.push(self.idle(c));
            return Ok(taught);
        }
        // Сначала движок: он отдаёт столу список программ, без него окно не найти.
        let mut engine = engine(&maps);
        let desktop = crate::setup::apps::draw_desktop();
        let own = OwnSheet::open(&desktop, &id, stop, None, &|_| {})?;
        let version = desktop.version_hint(own.window);
        let course = if let Some(course) = ready.filter(|c| *c.version == *version) {
            course
        } else {
            let mapped = map_own(&maps, &id, &desktop, &own, stop, false)
                .and_then(|go| go.then(|| syllabus(&maps, &id)).transpose());
            match mapped {
                Ok(Some(course)) => course,
                // Хозяин вернулся: под его рукой ничего не нажимаем.
                Ok(None) => return Ok(taught),
                Err(why) => {
                    own.close(&desktop);
                    return Err(why);
                }
            }
        };
        let mut next = self.next(&book, app, &course, &[]);
        if next.is_none() {
            taught.lines.push(self.idle(&course));
        }
        let mut seen: Vec<&str> = Vec::new();
        let mut mute = None;
        while let Some(skill) = next {
            seen.push(skill.id);
            let first = zero_round_with(&skill, &course.map, &book, &lex, |a| {
                AppId::new(a).and_then(|id| maps.load(&id).ok().flatten())
            });
            let mut room = rounds::Room {
                engine: &mut engine,
                desktop: &desktop,
                own: &own,
                lex: &lex,
                stop,
                mute,
                rejected: book.rejected(&key(app, skill.id)).to_vec(),
            };
            let end = match self.skill(&skill, &course, first, &mut room) {
                Ok(end) => end,
                Err(why) => {
                    own.close(&desktop);
                    return Err(why);
                }
            };
            let end = match end {
                Ok(end) => end,
                Err(why) => {
                    if stop() {
                        break;
                    }
                    taught
                        .lines
                        .push(format!("{}: мозг не ответил ({why})", skill.id));
                    // Остальные умения получили бы тот же отказ: дальше только без мозга.
                    mute = crate::lessons::school::hopeless(why).then_some(why);
                    next = self.next(&book, app, &course, &seen);
                    continue;
                }
            };
            if !Self::record(
                (app, &skill, &course),
                &end,
                &mut taught,
                &mut book,
                &mut lex,
                stop,
            )? {
                break;
            }
            next = self.next(&book, app, &course, &seen);
        }
        // Хозяин вернулся: окно с пробным листом остаётся, но вопросов ему не задаём и ничего не
        // нажимаем под его рукой.
        if !stop() {
            own.close(&desktop);
        }
        Ok(taught)
    }

    /// Записать итог умения. `false`: дальше на этом листе учиться нельзя.
    fn record(
        (app, skill, course): (&str, &Skill, &Syllabus),
        end: &Outcome,
        taught: &mut Taught,
        book: &mut Book,
        lex: &mut Lexicon,
        stop: &dyn Fn() -> bool,
    ) -> Result<bool, &'static str> {
        // Сбой чтения не должен давать ни освоение, ни запись о пределе умений.
        if end.unverified {
            taught.lines.push(format!(
                "{}: итог не удалось проверить, запись в книге не изменена",
                skill.id
            ));
            return Ok(end.learned != Learned::Stopped && end.clean && !stop());
        }
        let (learned, cause) = taught.add(skill, end, stop());
        book.learn(key(app, skill.id), &course.version, &end.ways, learned)
            .map_err(|_| "книга не записалась")?;
        if let Learned::Best { way, .. } = learned
            && let Some(way) = end.ways.get(way)
        {
            // Файл не записался: синоним останется до конца урока.
            let _ = remember(lex, skill, &course.map, way);
        }
        if let Some(cause) = cause {
            book.blame(&key(app, skill.id), cause)
                .map_err(|_| "книга не записалась")?;
        }
        if end.learned == Learned::Stopped || !end.clean {
            taught
                .lines
                .push("лист не очистился: дальше не учусь".to_owned());
            return Ok(false);
        }
        Ok(true)
    }
}
