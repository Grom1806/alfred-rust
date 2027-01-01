//! «Листай вниз», «назад», «найди на странице»: страница, которую видит хозяин, в чьём бы браузере
//! она ни была. Пока дело идёт на сайте в браузере Альфреда, эти слова берут его руки.
//!
//! Правила:
//! - «готово» говорится, когда страница сдвинулась, сменилась или нашла слово сама;
//! - искомое печатается только в строку поиска, которая появилась на наших глазах: иначе оно легло
//!   бы в форму на странице;
//! - текст страницы и её адрес только сравниваются и наружу не идут;
//! - у вкладки, которую открыл свой шаг, прошлого нет: «назад» возвращает во вкладку, откуда ушли.

use std::time::Duration;

use alfred_desktop::{
    Desktop, DesktopError, ElementState, Patterns, UiElement, UiHands, UiOp, UiQuery, UiRole,
};
use alfred_domain::{
    ActionKind, ActionOutcome, ActionRequest, FailReason, Origin, Proof, WebScroll, WindowRef,
};

use crate::hands::{cancelled_after, cancelled_before, done, no_hands, typing_refusal};
use crate::open_app::fail;
use crate::tab_close::{is_browser, own_parts, selected, strip_tabs};
use crate::ui_ops::scroll_key;
use crate::way_back::the_one;
use crate::{CancelToken, Clock, Executor, IntentLog};

/// Столько ждём, что страница сдвинется: дольше живёт сохранённый снимок окна.
const MOVE_WAIT: Duration = Duration::from_secs(2);
/// Столько ждём адреса у страницы, которая ещё открывается.
const ADDRESS_WAIT: Duration = Duration::from_millis(500);
/// Сколько ждём числа найденного: на большой странице один взгляд на окно это почти секунда.
const COUNT_WAIT: Duration = Duration::from_secs(4);
/// Столько оно должно простоять: пока слово печатается, оно меняется.
const STEADY: Duration = Duration::from_millis(250);
/// То же, когда в строке поиска было такое же число от прошлого слова.
const STEADY_AS_BEFORE: Duration = Duration::from_secs(1);
/// Слово короче [`SHORT`] букв Chrome ищет через столько после последней буквы, а до того в строке
/// может стоять число прошлого слова (`kDelayMs`, `kMinKeystrokesWithoutDelay` в его
/// `find_request_manager.cc`).
const SHORT_LATER: Duration = Duration::from_millis(400);
const SHORT: usize = 4;
/// Столько стоит на месте «0/0», чтобы ему поверить: рамка с рекламой отвечает раньше самой
/// страницы, и Chrome показывает ноль, пока остальные молчат (`HandleFinalUpdateForFrame` там же).
const STEADY_NONE: Duration = Duration::from_millis(600);
/// Столько мест окна пробуем пролистать.
const MAX_SHEETS: usize = 8;
const BACK: &str = "alt+left";
/// Как зовётся кнопка «Назад» у браузеров.
const BACK_NAMES: [&str; 3] = ["назад", "back", "zurück"];
const FIND: &str = "ctrl+f";
const CLOSE_FIND: &str = "escape";

const NOT_BACK: &str = "страница не сменилась, наверное, назад некуда";
const LEAVE: &str = "страница спрашивает, уйти ли с неё, ответьте ей сами";
const NOTHING: &str = "не вижу в этом окне, что листать";
const NOT_MOVED: &str = "страница не сдвинулась";
const NO_BAR: &str = "строка поиска по странице не открылась или уже была открыта";
const NO_COUNT: &str = "искомое ввёл в поиск по странице, но нашлось ли оно, не вижу";

/// Страница осталась как была: это не отказ и не вопрос хозяину, остальное в просьбе ещё можно
/// сделать.
#[must_use]
pub fn page_stayed(why: &str) -> bool {
    [NOT_BACK, NOTHING, NOT_MOVED, NO_BAR, NO_COUNT].contains(&why)
}

fn told(text: &str) -> ActionOutcome {
    ActionOutcome::Failed(FailReason::LaunchFailed {
        detail: text.to_owned(),
    })
}

/// Заголовок окна и адрес страницы.
type Place = (Option<Box<str>>, Option<Box<str>>);

/// Почему дело кончилось раньше.
enum Stop {
    /// Хозяин сказал «стоп».
    Cancelled,
    Error(DesktopError),
}

impl From<DesktopError> for Stop {
    fn from(e: DesktopError) -> Self {
        Self::Error(e)
    }
}

struct Page<'a, D: Desktop, C: Clock, L: IntentLog> {
    ex: &'a Executor<D, C, L>,
    hands: &'a dyn UiHands,
    window: WindowRef,
    cancel: &'a CancelToken,
}

pub(crate) fn run<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    cancel: &CancelToken,
) -> ActionOutcome {
    if cancel.is_cancelled() {
        return cancelled_before();
    }
    let window = match ex.aimed() {
        Ok(w) => Some(w),
        Err(ActionOutcome::Failed(FailReason::NotFound)) => None,
        Err(o) => return o,
    };
    // Листается и таблица, и документ: то, что видит хозяин.
    let any = matches!(req.kind, ActionKind::WebScroll { .. }) && ex.hands.is_some();
    let Some(window) = window.filter(|w| any || is_browser(&ex.desktop, *w)) else {
        // Браузера впереди нет: страница может быть только в открытом окне Альфреда, само оно ради
        // этого не поднимается.
        let outcome = crate::world::run(ex, req, cancel);
        ex.enter_site(&outcome);
        return outcome;
    };
    let Some(hands) = ex.hands.as_deref() else {
        return no_hands();
    };
    drop(ex.take_detail());
    let page = Page {
        ex,
        hands,
        window,
        cancel,
    };
    ex.logged(req, || {
        let result = match &req.kind {
            ActionKind::WebScroll { dir } => page.scroll(*dir),
            ActionKind::WebBack => page.back(),
            ActionKind::FindOnPage { text } => {
                page.find(text.as_str(), matches!(req.origin, Origin::Owner { .. }))
            }
            _ => Ok(ActionOutcome::Unknown),
        };
        result.unwrap_or_else(|stop| match stop {
            Stop::Cancelled => cancelled_after(),
            Stop::Error(e) => fail(&e),
        })
    })
}

/// Сам браузер и узел открытой страницы, но не то, что внутри неё: страница на тысячи мест читается
/// до секунды. Так страницы не видно: всё окно.
pub(crate) fn browser_parts(
    hands: &dyn UiHands,
    window: WindowRef,
) -> Result<Vec<UiElement>, DesktopError> {
    match own_parts(hands, window)? {
        Some(own) if page_of(&own).is_some() => Ok(own),
        _ => hands.find(window, &UiQuery::new("", None)),
    }
}

/// Открытая страница: в дереве она стоит раньше своих рамок.
pub(crate) fn page_of(all: &[UiElement]) -> Option<&UiElement> {
    all.iter()
        .find(|e| e.role == UiRole::Document && e.rect.is_some_and(|r| !r.is_empty()))
}

/// Адрес страницы, как его называет она сама.
pub(crate) fn address_of(
    hands: &dyn UiHands,
    window: WindowRef,
    limit: Duration,
) -> Result<Option<Box<str>>, DesktopError> {
    let all = browser_parts(hands, window)?;
    Ok(address_in(hands, window, &all, limit))
}

/// То же из уже прочитанного окна. Пустой адрес у страницы, которая ещё только приходит: это не адрес.
fn address_in(
    hands: &dyn UiHands,
    window: WindowRef,
    all: &[UiElement],
    limit: Duration,
) -> Option<Box<str>> {
    let state = hands.read(window, page_of(all)?, limit).ok()?;
    state.value.filter(|at| !at.is_empty())
}

/// Погашена ли кнопка «Назад» самого браузера: прошлого у вкладки нет, и ждать нечего.
fn no_past(all: &[UiElement]) -> bool {
    let page = page_of(all).and_then(|p| p.rect);
    // Кнопка с таким именем бывает и на странице: своя у браузера вся выше неё.
    let own = |e: &&UiElement| {
        e.role == UiRole::Button
            && page.is_some_and(|p| e.rect.is_some_and(|r| !r.is_empty() && r.bottom <= p.top))
            && BACK_NAMES.contains(&e.name.trim().to_lowercase().as_str())
    };
    all.iter().find(own).is_some_and(|b| !b.enabled)
}

impl<D: Desktop, C: Clock, L: IntentLog> Page<'_, D, C, L> {
    fn all(&self) -> Result<Vec<UiElement>, DesktopError> {
        self.hands.find(self.window, &UiQuery::new("", None))
    }

    /// Перед каждым ожиданием, клавишей и набором: не сказал ли хозяин «стоп».
    fn going(&self) -> Result<(), Stop> {
        if self.cancel.is_cancelled() {
            Err(Stop::Cancelled)
        } else {
            Ok(())
        }
    }

    /// Дождаться, что `ready` ответит. `None`: не дождались.
    fn wait<T>(
        &self,
        limit: Duration,
        mut ready: impl FnMut() -> Result<Option<T>, DesktopError>,
    ) -> Result<Option<T>, Stop> {
        let until = self.ex.clock.now().saturating_add(limit);
        loop {
            self.going()?;
            if let Some(got) = ready()? {
                return Ok(Some(got));
            }
            if self.ex.clock.now() >= until {
                return Ok(None);
            }
            self.ex.clock.sleep(self.ex.cfg.poll_every);
        }
    }

    fn scroll(&self, dir: WebScroll) -> Result<ActionOutcome, Stop> {
        // Страница сама говорит, докуда пролистана: читать её целиком ради этого незачем. У программ
        // с лентой своих мест сотни, там это не быстрее.
        if is_browser(&self.ex.desktop, self.window)
            && let Some(own) = own_parts(self.hands, self.window)?
            && let Some(page) = page_of(&own)
            && let Some(moved) = self.scroll_page(page, dir)?
        {
            return Ok(moved);
        }
        let all = self.all()?;
        let limit = self.ex.cfg.press_deadline;
        let mut by_page = None;
        for sheet in sheets(&all) {
            self.going()?;
            // Окно могло не знать наперёд, листается ли это место: отказало, значит, следующее.
            if self
                .hands
                .act(self.window, &sheet, &UiOp::Scroll(dir), limit)
                .is_ok()
            {
                by_page = Some(sheet.role == UiRole::Document);
                break;
            }
        }
        if by_page.is_none() {
            // Клавиша в игре, выпадающем списке или консоли сделала бы другое.
            let reads =
                |f: alfred_desktop::Focused| matches!(f.role, UiRole::Document | UiRole::Hyperlink);
            if !self.hands.focused_element()?.is_some_and(reads) {
                return Ok(told(NOTHING));
            }
            if let Some(why) = typing_refusal(self.ex, self.window, "", false) {
                return Ok(told(why));
            }
            self.going()?;
            self.hands.send_keys(self.window, scroll_key(dir))?;
        }
        let place = |all: &[UiElement]| -> Vec<_> {
            all.iter().map(|e| (e.runtime_id.clone(), e.rect)).collect()
        };
        let before = place(&all);
        let moved = self.wait(MOVE_WAIT, || {
            Ok((place(&self.all()?) != before).then_some(()))
        })?;
        Ok(match (moved, by_page) {
            (Some(()), _) => self.seen(),
            // Страница приняла прокрутку и осталась на месте: она у края.
            (None, Some(true)) => self.at_edge(),
            (None, _) => told(NOT_MOVED),
        })
    }

    /// Пролистать страницу, которая называет, докуда пролистана. `None`: не называет или вниз не
    /// листается, тогда листается что-то внутри неё.
    fn scroll_page(&self, page: &UiElement, dir: WebScroll) -> Result<Option<ActionOutcome>, Stop> {
        let limit = self.ex.cfg.press_deadline;
        let at = || self.hands.read(self.window, page, limit).ok()?.scrolled;
        let Some(before) = at() else {
            return Ok(None);
        };
        let edge = match dir {
            WebScroll::Up | WebScroll::Top => 0,
            WebScroll::Down | WebScroll::Bottom => ElementState::BOTTOM,
        };
        if before == edge {
            return Ok(Some(self.at_edge()));
        }
        self.going()?;
        let op = UiOp::Scroll(dir);
        if self.hands.act(self.window, page, &op, limit).is_err() {
            return Ok(None);
        }
        let moved = self.wait(MOVE_WAIT, || {
            Ok(at().is_some_and(|now| now != before).then_some(()))
        })?;
        Ok(Some(
            moved.map_or_else(|| told(NOT_MOVED), |()| self.seen()),
        ))
    }

    /// Дальше листать некуда.
    fn at_edge(&self) -> ActionOutcome {
        match self.seen() {
            ActionOutcome::Done { evidence } => ActionOutcome::AlreadyDone { evidence },
            other => other,
        }
    }

    /// Где стоит вкладка, по уже прочитанному окну.
    fn place(&self, all: &[UiElement]) -> Result<Place, DesktopError> {
        let title = self.ex.desktop.window_title(self.window)?;
        let limit = self.ex.cfg.press_deadline;
        Ok((title, address_in(self.hands, self.window, all, limit)))
    }

    fn back(&self) -> Result<ActionOutcome, Stop> {
        let look = || browser_parts(self.hands, self.window);
        let all = look()?;
        if no_past(&all) {
            return self.to_tab_left();
        }
        let mut before = self.place(&all)?;
        if before.1.is_none() {
            // Страница ещё приходит. Без её адреса «сменилась» видно только по заголовку, а он
            // сменится и сам, когда она придёт.
            let named = self.wait(ADDRESS_WAIT, || {
                let now = self.place(&look()?)?;
                Ok(now.1.is_some().then_some(now))
            })?;
            before = named.unwrap_or(before);
        }
        self.going()?;
        self.hands.send_sequence(self.window, BACK)?;
        let gone = match self.wait(self.ex.cfg.act_timeout, || {
            // Пока страница меняется, её может не быть вовсе: это ещё не «вернулся».
            // Заголовок меняется и сам («(3) Почта»): есть адрес, верим только ему.
            let now = self.place(&look()?)?;
            let left = if before.1.is_some() {
                now.1.is_some() && now.1 != before.1
            } else {
                now.0.is_some() && now.0 != before.0
            };
            Ok(left.then_some(()))
        }) {
            // Клавиша ушла, а окно не читается: повтор увёл бы на две страницы назад.
            Err(Stop::Error(_)) => return Ok(ActionOutcome::Unknown),
            other => other?,
        };
        let asks = || {
            matches!(self.hands.dialog_in_focus(), Ok(Some(_)))
                || matches!(self.ex.desktop.front_dialog(), Ok(Some(_)))
        };
        Ok(match gone {
            Some(()) => self.seen(),
            None if asks() => told(LEAVE),
            None => return self.to_tab_left(),
        })
    }

    /// Вернуться во вкладку, из которой ушёл свой шаг. Её больше нет: остаёмся на месте.
    fn to_tab_left(&self) -> Result<ActionOutcome, Stop> {
        let tabs = strip_tabs(self.hands, self.window)?;
        let now = self.ex.clock.now();
        while let Some(title) = self.ex.way_back.take(self.window, now) {
            let Some(tab) = the_one(&tabs, &title) else {
                continue;
            };
            let open = || selected(self.ex, self.hands, tab);
            if open() {
                continue;
            }
            self.going()?;
            let limit = self.ex.cfg.press_deadline;
            self.hands.act(self.window, &tab.el, &UiOp::Select, limit)?;
            let there = self.wait(self.ex.cfg.act_timeout, || Ok(open().then_some(())))?;
            return Ok(there.map_or(ActionOutcome::Unknown, |()| self.seen()));
        }
        Ok(told(NOT_BACK))
    }

    fn find(&self, text: &str, owner: bool) -> Result<ActionOutcome, Stop> {
        self.going()?;
        match self.show(text)? {
            Some(true) => return Ok(self.seen()),
            // Слово в другой форме или рядом по смыслу найдёт мозг: ждать строку поиска незачем.
            Some(false) if owner => return Ok(ActionOutcome::Failed(FailReason::NotFound)),
            _ => {}
        }
        let focus = || self.hands.focused_runtime_id();
        // Поле формы дерево отдаёт и не сразу: строка поиска это то, куда курсор перешёл.
        let Some(was) = focus()? else {
            return Ok(told(NO_BAR));
        };
        let old = self.all()?;
        // Число есть и у самой страницы («1 из 5»): верим только тому, что пришло со строкой поиска.
        let of_page = counts(&old);
        self.going()?;
        self.hands.send_sequence(self.window, FIND)?;
        // Своя строка поиска и число стоят у самого браузера, и читать ради них страницу на тысячи
        // мест незачем. Строка, которую открыла сама страница, видна только во всём окне.
        let own = || own_parts(self.hands, self.window);
        let bar = self.wait(self.ex.cfg.act_timeout, || {
            let Some(id) = focus()? else {
                return Ok(None);
            };
            let is = |e: &UiElement| e.role == UiRole::Edit && e.runtime_id == id;
            if id == was || old.iter().any(is) {
                return Ok(None);
            }
            if own()?.is_some_and(|all| all.iter().any(is)) {
                return Ok(Some((id, true)));
            }
            Ok(self.all()?.iter().any(is).then_some((id, false)))
        })?;
        let Some((bar, apart)) = bar else {
            return Ok(told(NO_BAR));
        };
        let look = || {
            let own = if apart { own()? } else { None };
            own.map_or_else(|| self.all(), Ok)
        };
        if let Some(why) = typing_refusal(self.ex, self.window, text, owner) {
            return Ok(told(why));
        }
        let before = counts(&look()?);
        self.going()?;
        if focus()?.as_ref() != Some(&bar) {
            return Ok(told(NO_BAR));
        }
        self.ex.desktop.type_unsent(text)?;
        let mut asked = self.ex.clock.now();
        if text.chars().count() < SHORT {
            asked = asked.saturating_add(SHORT_LATER);
        }
        let mut last = None;
        let count = self.wait(COUNT_WAIT, || {
            let seen = counts(&look()?).into_iter().find(|c| !of_page.contains(c));
            let now = self.ex.clock.now();
            let since = last
                .take()
                .filter(|(was, _)| Some(was) == seen.as_ref())
                .map_or(now, |(_, since)| since);
            last = seen.map(|c| (c, since));
            Ok(last.as_ref().and_then(|(c, since)| {
                let need = match c.1 {
                    _ if before.contains(c) => STEADY_AS_BEFORE,
                    0 => STEADY_NONE,
                    _ => STEADY,
                };
                let since = asked.max(*since);
                (now >= since.saturating_add(need)).then_some(c.1)
            }))
        })?;
        // Строка поиска своё сделала: найденное остаётся выделенным, а следующий поиск снова
        // откроет её на наших глазах.
        if focus()? == Some(bar) {
            self.hands.send_sequence(self.window, CLOSE_FIND)?;
        }
        Ok(match count {
            Some(0) => ActionOutcome::Failed(FailReason::NotFound),
            Some(_) => self.seen(),
            None => told(NO_COUNT),
        })
    }

    /// Показать слова на самой странице, без строки поиска, клавиш и набора. `None`: она этого не
    /// умеет. `false`: в её тексте их нет, но в рамке внутри неё ещё могут быть.
    fn show(&self, text: &str) -> Result<Option<bool>, Stop> {
        let own = own_parts(self.hands, self.window)?;
        let Some(page) = own.as_deref().and_then(page_of) else {
            return Ok(None);
        };
        let limit = self.ex.cfg.act_timeout;
        let shown = self
            .hands
            .act(self.window, page, &UiOp::ShowText(text.into()), limit);
        Ok(shown.ok().and_then(|now| now.state.selected))
    }

    fn seen(&self) -> ActionOutcome {
        done(&self.ex.desktop, self.window, Proof::StateRead)
    }
}

/// Числа найденного и чьи они.
fn counts(all: &[UiElement]) -> Vec<(Box<[i32]>, usize)> {
    all.iter()
        .filter_map(|e| Some((e.runtime_id.clone(), found(&e.name)?)))
        .collect()
}

/// Что в окне листается: сперва страница, затем самое большое.
fn sheets(all: &[UiElement]) -> Vec<UiElement> {
    let area = |e: &UiElement| {
        e.rect.map_or(0, |r| {
            i64::from(r.right - r.left) * i64::from(r.bottom - r.top)
        })
    };
    let mut sheets: Vec<&UiElement> = all
        .iter()
        .filter(|e| e.patterns.contains(Patterns::SCROLL) && area(e) > 0)
        .filter(|e| matches!(e.role, UiRole::Document | UiRole::Other | UiRole::Edit))
        .collect();
    sheets.sort_by_key(|e| (e.role != UiRole::Document, std::cmp::Reverse(area(e))));
    sheets.into_iter().take(MAX_SHEETS).cloned().collect()
}

/// Сколько нашёл браузер: «3/17», «1 из 5 совпадений», «Фраза не найдена». Chrome показывает «3/17»
/// глазами, а программам отдаёт слова для чтения вслух: «Результат 3, всего 17».
fn found(label: &str) -> Option<usize> {
    let low = label.trim().to_lowercase();
    if [
        "фраза не найдена",
        "phrase not found",
        "ausdruck nicht gefunden",
        "нет результатов",
        "no results",
        "keine ergebnisse",
    ]
    .contains(&low.as_str())
    {
        return Some(0);
    }
    let low = ["результат ", "result ", "ergebnis "]
        .iter()
        .find_map(|word| low.strip_prefix(word))
        .unwrap_or(&low);
    let digits = |s: &str| s.bytes().take_while(u8::is_ascii_digit).count();
    let first = digits(low);
    let rest = low.get(first..).filter(|_| first > 0)?.trim_start();
    let rest = ["/", "из ", "of ", "von ", ", всего "]
        .iter()
        .find_map(|sep| rest.strip_prefix(sep))?
        .trim_start();
    let (all, tail) = rest.split_at(digits(rest));
    // «1/5/2026» это дата, «2 из 5 звёзд» оценка.
    let tail = tail.trim();
    let ours = ["совпад", "match", "treffer", "übereinstimm"];
    (tail.is_empty() || ours.iter().any(|w| tail.starts_with(w)))
        .then(|| all.parse().ok())
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::found;

    #[test]
    fn only_a_count_of_matches_is_a_count() {
        for (label, count) in [
            ("3/17", Some(17)),
            ("0/0", Some(0)),
            ("1 из 5 совпадений", Some(5)),
            ("1 of 5 matches", Some(5)),
            ("Фраза не найдена", Some(0)),
            ("Результат 3, всего 17", Some(17)),
            ("Result 3 of 17", Some(17)),
            ("Ergebnis 3 von 17", Some(17)),
            ("Нет результатов", Some(0)),
            ("1/5/2026", None),
            ("2 из 5 звёзд", None),
            ("Глава 1/5", None),
            ("3", None),
            ("", None),
        ] {
            assert_eq!(found(label), count, "{label}");
        }
    }
}
