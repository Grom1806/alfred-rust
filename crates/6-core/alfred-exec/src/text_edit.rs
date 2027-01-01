//! Заменить, убрать или дописать кусок текста, открытого в окне впереди.
//!
//! Текст поля читается целиком, место находит код, программа выделяет ровно его, и набор ложится
//! только туда: остальное, оформление и «отменить» самой программы остаются. После правки текст
//! читается заново и сверяется с тем, каким он должен был стать.

use std::ops::Range;
use std::time::Duration;

use alfred_desktop::{Desktop, DesktopError, FieldText, TOO_LONG, UiHands, one_break};
use alfred_domain::{
    ActionOutcome, ActionRequest, FailReason, Origin, Proof, TextEdit, WindowCmd, WindowRef,
};

use crate::hands::{cancelled_before, done, no_hands, resolve_window, type_into, typing_refusal};
use crate::input_home::{self, Home};
use crate::journal::not_logged;
use crate::open_app::fail;
use crate::services::Detail;
use crate::settings::{UndoEntry, part_back};
use crate::{CancelToken, Clock, Executor, IntentLog};
use alfred_web::ForeignText;

/// Сколько ждём текст поля и выделение.
const READ: Duration = Duration::from_secs(2);
/// Сколько окно выходит вперёд перед «верни».
const FRONT: Duration = Duration::from_millis(500);
/// Сколько мест называть мозгу, когда их несколько.
const SHOWN: usize = 8;
/// Сколько знаков строки показывать у каждого места.
const LINE: usize = 100;
/// Сколько текста показать мозгу, когда названного в нём нет.
const HEAD: usize = 3000;

const IN_BROWSER: &str =
    "это страница или программа на движке браузера, документ там бывает общим: сам в нём не правлю";
const BUILT: &str = "документ здесь правит своя рука (draw)";
const NO_OPEN_TEXT: &str = "впереди нет текста, который можно сохранить целиком";
const NO_FIELD: &str = "эта программа не отдаёт свой текст целиком";
/// Отказ дописать там, где весь текст коду не виден: до конца его дойдёт клавиша.
pub const NO_END: &str = "конец этого текста мне отсюда не виден";
const OTHERWISE: &str = "текст поменялся не так, как нужно: посмотри на него, прежде чем менять дальше, или верни как было";
const SINCE: &str = "текст с тех пор изменился, прежний кусок сам не верну";
const NOT_IN_FRONT: &str = "окно с этим текстом не вышло вперёд";

fn refuse(why: &str) -> ActionOutcome {
    ActionOutcome::Failed(FailReason::LaunchFailed {
        detail: why.to_owned(),
    })
}

/// Буква для сравнения: хозяин говорит вслух, регистра и «ё» в его словах нет.
fn folded(c: char) -> char {
    match c.to_lowercase().next().unwrap_or(c) {
        'ё' => 'е',
        '\u{a0}' => ' ',
        c => c,
    }
}

/// Все места со словами `find`. Целые слова важнее: «пять» внутри «пятьдесят» берётся, только если
/// отдельно его нет.
fn places(text: &str, find: &str) -> Vec<Range<usize>> {
    let all: Vec<(usize, char)> = text.char_indices().collect();
    let want: Vec<char> = find.chars().map(folded).collect();
    if want.is_empty() {
        return Vec::new();
    }
    let byte = |n: usize| all.get(n).map_or(text.len(), |(at, _)| *at);
    let word = |n: Option<usize>| {
        n.and_then(|n| all.get(n))
            .is_some_and(|(_, c)| c.is_alphanumeric())
    };
    let (mut found, mut n) = (Vec::new(), 0);
    while n + want.len() <= all.len() {
        let end = n + want.len();
        if all[n..end]
            .iter()
            .map(|(_, c)| folded(*c))
            .eq(want.iter().copied())
        {
            let inside =
                word(n.checked_sub(1)) && word(Some(n)) || word(Some(end - 1)) && word(Some(end));
            found.push((byte(n)..byte(end), inside));
            n = end;
        } else {
            n += 1;
        }
    }
    let whole = found.iter().any(|(_, inside)| !inside);
    found.retain(|(_, inside)| !(whole && *inside));
    found.into_iter().map(|(at, _)| at).collect()
}

/// Места куска из строки мозга. Перевод строки с краю тоже его часть: «\nУчим => , учим» соединяет две
/// строки. А знаки `\n` бывают и в самом тексте (код программы). Поэтому сначала ищется как написано,
/// потом с новой строкой вместо этих знаков и только потом без неё по краям.
fn sought(text: &str, find: &str, line: bool) -> Vec<Range<usize>> {
    let broken = find.replace("\\n", "\n");
    let blank = [' ', '\t'];
    let ways = if line {
        vec![find.trim(), broken.trim()]
    } else {
        let (as_is, broken_too) = (find.trim_matches(blank), broken.trim_matches(blank));
        vec![as_is, broken_too, broken.trim()]
    };
    let mut found = ways.iter().map(|way| places(text, way));
    found.find(|all| !all.is_empty()).unwrap_or_default()
}

/// Строка целиком, без перевода строки.
fn line_of(text: &str, at: &Range<usize>) -> Range<usize> {
    let start = text[..at.start].rfind('\n').map_or(0, |n| n + 1);
    let end = text[at.end..].find('\n').map_or(text.len(), |n| at.end + n);
    start..end
}

/// Что вырезать, чтобы на месте убранного не осталось пустой строки или двойного пробела.
fn tidy(text: &str, at: Range<usize>, line: bool) -> Range<usize> {
    let (before, after) = (&text[..at.start], &text[at.end..]);
    if line {
        return if after.starts_with('\n') {
            at.start..at.end + 1
        } else if before.ends_with('\n') {
            at.start - 1..at.end
        } else {
            at
        };
    }
    let opens = before.is_empty() || before.ends_with([' ', '\n']);
    let closes = after.is_empty() || after.starts_with(['\n', ' ', '.', ',', ';', ':', '!', '?']);
    if opens && after.starts_with(' ') {
        at.start..at.end + 1
    } else if closes && before.ends_with(' ') {
        at.start - 1..at.end
    } else {
        at
    }
}

/// Слово с большой буквы остаётся с большой: хозяин её вслух не называет.
fn cased(was: &str, find: &str, with: &str) -> String {
    let big = |s: &str| s.chars().next().is_some_and(char::is_uppercase);
    let mut rest = with.chars();
    match rest.next() {
        Some(first) if big(was) && !big(find) => first.to_uppercase().chain(rest).collect(),
        _ => with.to_owned(),
    }
}

/// Место, которое меняется, и что в него ляжет.
#[derive(Debug, PartialEq, Eq)]
struct Swap {
    cut: Range<usize>,
    with: String,
}

impl Swap {
    /// Текст после правки.
    fn applied(&self, text: &str) -> String {
        [&text[..self.cut.start], &self.with, &text[self.cut.end..]].concat()
    }

    /// Чем `now` отличается от `was`: одно место, от первого другого знака до последнего.
    fn between(was: &str, now: &str) -> Self {
        let head: usize = (was.chars().zip(now.chars()))
            .take_while(|(a, b)| a == b)
            .map(|(a, _)| a.len_utf8())
            .sum();
        let tail: usize = (was[head..].chars().rev().zip(now[head..].chars().rev()))
            .take_while(|(a, b)| a == b)
            .map(|(a, _)| a.len_utf8())
            .sum();
        Self {
            cut: head..was.len() - tail,
            with: now[head..now.len() - tail].to_owned(),
        }
    }
}

/// Чем кончилась одна правка.
enum Sent {
    /// До текста не дошло.
    Not(ActionOutcome),
    /// Текст стал ровно таким, как нужно.
    Exact,
    /// Набор ушёл, а текст прежний или больше не читается.
    Unseen,
    /// Текст стал другим, но не таким.
    Other(Box<str>),
}

/// Поменять в поле одно место и сверить весь текст.
fn swap<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
    window: WindowRef,
    field: &FieldText,
    swap: &Swap,
    owner: bool,
) -> Sent {
    let not = |why: &str| Sent::Not(refuse(why));
    if let Err(e) = hands.select_piece(window, field, swap.cut.clone(), READ) {
        return Sent::Not(unreadable(&e));
    }
    // Ввод мог перейти в поле только сейчас: проверки места ввода относятся к нему.
    if let Some(why) = typing_refusal(ex, window, &swap.with, owner) {
        return not(why);
    }
    let sent = if swap.with.is_empty() {
        hands.send_sequence(window, "delete")
    } else {
        type_into(ex, window, &swap.with)
    };
    if let Err(e) = sent {
        // Набор мог оборваться посередине.
        return match hands.field_text(window, READ) {
            Ok(now) if now.text != field.text => Sent::Other(now.text),
            _ => Sent::Not(fail(&e)),
        };
    }
    let want = swap.applied(&field.text);
    let until = ex.clock.now().saturating_add(ex.cfg.verify_wait);
    let mut seen = None;
    loop {
        if let Ok(now) = hands.field_text(window, READ)
            && now.id == field.id
        {
            if *now.text == *want {
                return Sent::Exact;
            }
            seen = Some(now.text).filter(|now| *now != field.text);
        }
        if ex.clock.now() >= until {
            return seen.map_or(Sent::Unseen, Sent::Other);
        }
        ex.clock.sleep(ex.cfg.poll_every);
    }
}

fn unreadable(e: &DesktopError) -> ActionOutcome {
    match e {
        DesktopError::UiUnsupported => refuse(NO_FIELD),
        DesktopError::Refused(why) => refuse(why),
        e => fail(e),
    }
}

/// Строки с найденными местами по счёту: «2) строка».
fn listed(text: &str, found: &[Range<usize>]) -> String {
    let row = |(n, at): (usize, &Range<usize>)| {
        let line = line_of(text, at);
        // Место в длинном абзаце видно по словам вокруг него.
        let skip = text[line.start..at.start]
            .chars()
            .count()
            .saturating_sub(LINE / 2);
        let part: String = text[line].chars().skip(skip).take(LINE).collect();
        format!("{}) {}", n + 1, part.replace('\n', " / ").trim())
    };
    let rows: Vec<String> = found.iter().enumerate().take(SHOWN).map(row).collect();
    rows.join("\n")
}

/// Новые строки после последней непустой. `None`: они там уже стоят, мозг просит о них второй раз.
///
/// Переводы строк в самом конце остаются под дописанным: один из них программа может только
/// показывать, и встать за ним курсору негде.
fn added(text: &str, with: &str) -> Option<Swap> {
    let body = text.trim_end_matches('\n');
    let before = body.strip_suffix(with);
    if before.is_some_and(|b| b.is_empty() || b.ends_with('\n')) {
        return None;
    }
    let start = if body.is_empty() { "" } else { "\n" };
    Some(Swap {
        cut: body.len()..body.len(),
        with: format!("{start}{with}"),
    })
}

/// Какое место менять. `Err`: такого нет или их несколько.
fn chosen(text: &str, edit: &TextEdit) -> Result<Swap, Vec<Range<usize>>> {
    let find = one_break(edit.find.as_str());
    let with = one_break(edit.with.as_str());
    if edit.adds() {
        // Менять нечего: пустой кусок в конце на пустой же.
        return Ok(added(text, &with).unwrap_or(Swap {
            cut: text.len()..text.len(),
            with: String::new(),
        }));
    }
    let mut found = sought(text, &find, edit.line);
    if edit.line {
        found = found.iter().map(|at| line_of(text, at)).collect();
        found.dedup();
    }
    let at = match (edit.nth, found.as_slice()) {
        (None, [one]) => one.clone(),
        (Some(n), all) if n > 0 && usize::from(n) <= all.len() => all[usize::from(n) - 1].clone(),
        _ => return Err(found),
    };
    if with.is_empty() {
        let cut = tidy(text, at, edit.line);
        return Ok(Swap {
            with: unglued(text, &cut, with),
            cut,
        });
    }
    let with = cased(&text[at.clone()], find.trim(), &with);
    Ok(Swap {
        with: unglued(text, &at, with),
        cut: at,
    })
}

/// Вместе с куском ушёл перевод строки с его края, и слова соседних строк слиплись бы: «мёд\n => кофе»
/// давало «кофечай». Перевод остаётся на месте, а там, где строки соединяют, встаёт пробел.
fn unglued(text: &str, cut: &Range<usize>, with: String) -> String {
    let gone = &text[cut.clone()];
    let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    let before = word(text[..cut.start].chars().next_back());
    let after = word(text[cut.end..].chars().next());
    let only_break = gone.trim().is_empty();
    if with.is_empty() {
        return match gone.contains('\n') && before && after {
            true if only_break => " ".to_owned(),
            true => "\n".to_owned(),
            false => with,
        };
    }
    let mut out = with;
    if gone.starts_with('\n') && before && word(out.chars().next()) {
        out.insert(0, '\n');
    }
    if gone.ends_with('\n') && after && !out.ends_with(char::is_whitespace) {
        let joins = only_break || !word(out.chars().next_back());
        out.push(if joins { ' ' } else { '\n' });
    }
    out
}

/// Почему в этом окне кусок текста не меняется.
fn closed<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    window: WindowRef,
) -> Option<&'static str> {
    if ex.browser_in(window) || ex.on_chromium(window) {
        return Some(IN_BROWSER);
    }
    let app = ex.desktop.observe(window).ok()?.app;
    (ex.draw.as_ref())
        .is_some_and(|d| d.edits(&app))
        .then_some(BUILT)
}

/// Весь текст окна `window`, как есть: его сохраняют новым файлом. `None`: текста, который хозяин
/// пишет, в этом окне нет. У папки поле есть, но это поиск.
pub(crate) fn whole<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    window: WindowRef,
) -> Result<Option<Box<str>>, ActionOutcome> {
    let hands = ex.hands.as_deref().ok_or_else(no_hands)?;
    if ex.browser_in(window) || ex.on_chromium(window) || !ex.capture_allowed(window) {
        return Ok(None);
    }
    let app = ex.desktop.observe(window).map_err(|e| fail(&e))?.app;
    if app.as_str() == "explorer" {
        return Ok(None);
    }
    if ex.draw.as_ref().is_some_and(|d| d.edits(&app)) {
        return Err(refuse(BUILT));
    }
    let field = hands.field_text(window, READ).map_err(|e| unreadable(&e))?;
    Ok(Some(field.text).filter(|text| !text.trim().is_empty()))
}

/// Сохранять нечего: ни впереди, ни там, где хозяин просил.
pub(crate) fn nothing_open() -> ActionOutcome {
    refuse(NO_OPEN_TEXT)
}

/// Выполнить `EditText`.
pub(crate) fn run<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    edit: &TextEdit,
    cancel: &CancelToken,
) -> ActionOutcome {
    if cancel.is_cancelled() {
        return cancelled_before();
    }
    let Some(hands) = ex.hands.as_deref() else {
        return no_hands();
    };
    let window = match resolve_window(ex, None) {
        Ok(w) => w,
        Err(o) => return o,
    };
    if let Some(why) = closed(ex, window) {
        return refuse(if edit.adds() && why == IN_BROWSER {
            NO_END
        } else {
            why
        });
    }
    // Метка своих данных ставится только на сайте, здесь она осталась бы словом в скобках.
    if let Some(o) = crate::ui_ops::mine_instead(ex, req, None, edit.with.as_str(), cancel) {
        return o;
    }
    let owner = matches!(req.origin, Origin::Owner { .. });
    if let Some(why) = blocked(ex, window, owner, cancel) {
        return refuse(why);
    }
    let field = match hands.field_text(window, READ) {
        Ok(field) => field,
        Err(DesktopError::UiUnsupported | DesktopError::Refused(TOO_LONG)) if edit.adds() => {
            return refuse(NO_END);
        }
        Err(e) => return unreadable(&e),
    };
    let change = match chosen(&field.text, edit) {
        Ok(change) => change,
        Err(found) => return unclear(ex, window, &field.text, &found),
    };
    if field.text[change.cut.clone()] == *change.with {
        return match done(&ex.desktop, window, Proof::StateRead) {
            ActionOutcome::Done { evidence } => ActionOutcome::AlreadyDone { evidence },
            other => other,
        };
    }
    if cancel.is_cancelled() {
        return cancelled_before();
    }
    if let Err(e) = ex.log.begin(req) {
        return not_logged(&e);
    }
    let want = change.applied(&field.text);
    let (outcome, now) = match swap(ex, hands, window, &field, &change, owner) {
        Sent::Not(why) => (why, None),
        Sent::Exact => (done(&ex.desktop, window, Proof::StateRead), Some(want)),
        Sent::Unseen => (ActionOutcome::Unknown, Some(want)),
        Sent::Other(now) => (refuse(OTHERWISE), Some(now.into())),
    };
    if let Some(now) = now {
        ex.undo.push(UndoEntry::Text(TextBack {
            window,
            id: field.id,
            back: Swap::between(&now, &field.text),
            now,
            saved: false,
        }));
    }
    ex.log.finish(req.id, &outcome);
    outcome
}

/// Почему сейчас печатать нельзя; открытое меню сначала закрывается.
fn blocked<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    window: WindowRef,
    owner: bool,
    cancel: &CancelToken,
) -> Option<&'static str> {
    typing_refusal(ex, window, "", owner).or_else(|| {
        match input_home::before_typing(ex, window, cancel) {
            Home::Same | Home::Back => None,
            Home::Lost(why) => Some(why),
        }
    })
}

/// Места нет или их несколько: мозгу показывается сам текст, если его окно ему открыто.
fn unclear<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    window: WindowRef,
    text: &str,
    found: &[Range<usize>],
) -> ActionOutcome {
    if ex.front_words() == Some(window) {
        let told = if found.is_empty() {
            let head: String = text.chars().take(HEAD).collect();
            format!("the text in the window:\n{head}")
        } else {
            listed(text, found)
        };
        ex.put_detail(Detail::Aside(ForeignText::new(told)));
    }
    if found.is_empty() {
        ActionOutcome::Failed(FailReason::NotFound)
    } else {
        ActionOutcome::Ambiguous {
            candidates: found.len(),
        }
    }
}

/// Чем сохраняет любая программа с текстом.
const SAVE: &str = "ctrl+s";

/// Как вернуть правку: поле, текст после неё и обратная замена.
pub(crate) struct TextBack {
    window: WindowRef,
    id: Box<[i32]>,
    now: String,
    back: Swap,
    /// Правка ушла и в файл: вернуть надо и его.
    saved: bool,
}

impl TextBack {
    /// Обратная замена в тексте, каким он стал. Хозяин мог дописать дальше или раньше: место узнаётся
    /// по нетронутому с одной стороны. `None`: уже не узнать.
    fn in_text(&self, text: &str) -> Option<Swap> {
        /// Меньше этого совпало бы и в чужом тексте: в том же поле бывает другая вкладка.
        const KNOWN: usize = 20;
        let Range { start, end } = self.back.cut;
        let known = |part: &str| part.chars().count() >= KNOWN;
        let (head, tail) = (&self.now[..end], &self.now[start..]);
        let at = if text == self.now || known(head) && text.starts_with(head) {
            start
        } else if known(tail) && text.ends_with(tail) {
            text.len() - tail.len()
        } else {
            return None;
        };
        Some(Swap {
            cut: at..at + (end - start),
            with: self.back.with.clone(),
        })
    }

    /// После правки сохранили окно `window`. Ложь: правили другое.
    pub(crate) fn note_saved(&mut self, window: WindowRef) -> bool {
        self.saved |= self.window == window;
        self.window == window
    }

    /// Вернуть прежний кусок. Второе: запись, если до текста не дошло и можно попросить ещё раз.
    pub(crate) fn put_back<D: Desktop, C: Clock, L: IntentLog>(
        self,
        ex: &Executor<D, C, L>,
        cancel: &CancelToken,
    ) -> (ActionOutcome, Option<Self>) {
        let Some(hands) = ex.hands.as_deref() else {
            return (no_hands(), Some(self));
        };
        if !comes_front(ex, self.window) {
            return (refuse(NOT_IN_FRONT), Some(self));
        }
        if let Some(why) = blocked(ex, self.window, true, cancel) {
            return (refuse(why), Some(self));
        }
        let field = match hands.field_text(self.window, READ) {
            Ok(field) => field,
            Err(e) => return (unreadable(&e), Some(self)),
        };
        // Правку уже отменили в самой программе.
        if *field.text == self.back.applied(&self.now) {
            return (done(&ex.desktop, self.window, Proof::StateRead), None);
        }
        let Some(back) = (field.id == self.id)
            .then(|| self.in_text(&field.text))
            .flatten()
        else {
            return (refuse(SINCE), Some(self));
        };
        match swap(ex, hands, self.window, &field, &back, true) {
            Sent::Not(why) => (why, Some(self)),
            Sent::Exact => {
                let whole = done(&ex.desktop, self.window, Proof::StateRead);
                // Дописанное хозяином с тех пор сам в файл не кладём.
                let in_file = !self.saved
                    || *field.text == self.now
                        && hands.can_send_keys(SAVE)
                        && hands.send_keys(self.window, SAVE).is_ok();
                (if in_file { whole } else { part_back(whole) }, None)
            }
            Sent::Unseen => (ActionOutcome::Unknown, None),
            Sent::Other(_) => (refuse(OTHERWISE), None),
        }
    }
}

/// Вывести окно вперёд, если впереди другое.
fn comes_front<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    window: WindowRef,
) -> bool {
    let ahead = || ex.desktop.foreground().ok().flatten() == Some(window);
    if ahead() {
        return true;
    }
    let _ = ex.desktop.set_state(window, WindowCmd::Focus);
    let until = ex.clock.now().saturating_add(FRONT);
    while !ahead() {
        if ex.clock.now() >= until {
            return false;
        }
        ex.clock.sleep(ex.cfg.poll_every);
    }
    true
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use alfred_domain::Target;

    fn after(text: &str, find: &str, with: &str, line: bool) -> Option<String> {
        let edit = TextEdit {
            find: Target::new(find),
            with: Target::new(with),
            line,
            nth: None,
        };
        chosen(text, &edit).ok().map(|swap| swap.applied(text))
    }

    #[test]
    fn the_right_piece_goes_and_nothing_else() {
        let list = "Молоко\nПозвонить врачу\nХлеб";
        for (text, find, with, line, want) in [
            (list, "врачу", "", true, Some("Молоко\nХлеб")),
            (list, "хлеб", "", true, Some("Молоко\nПозвонить врачу")),
            (
                list,
                "врачу",
                "Купить сыр",
                true,
                Some("Молоко\nКупить сыр\nХлеб"),
            ),
            (
                "Пятого в пятьдесят",
                "пятого",
                "шестого",
                false,
                Some("Шестого в пятьдесят"),
            ),
            ("5 и 15", "5", "6", false, Some("6 и 15")),
            ("это очень хорошо", "очень", "", false, Some("это хорошо")),
            (
                "Встреча\nпо средам\nУчим трюк",
                "средам\nУчим",
                "средам, учим",
                false,
                Some("Встреча\nпо средам, учим трюк"),
            ),
            ("хорошо очень.", "очень", "", false, Some("хорошо.")),
            ("кот и Кот", "кот", "пёс", false, None),
            ("кот", "пёс", "кот", false, None),
            // Перевод строки в начале куска убирают вместе с ним, а не пишут запятую перед словом.
            (
                "Встреча\nпо средам\nУчим трюк",
                "\nУчим",
                ", учим",
                false,
                Some("Встреча\nпо средам, учим трюк"),
            ),
            ("хлеб\nмёд\nчай", "мёд\n", "", false, Some("хлеб\nчай")),
            // Строка последняя, перевода после неё нет, а мозг его написал.
            ("хлеб\nмёд", "мёд\n", "чай", false, Some("хлеб\nчай")),
            // Перевод строки с края куска не склеивает соседние строки в одно слово.
            (
                "хлеб\nмёд\nчай",
                "мёд\n",
                "кофе",
                false,
                Some("хлеб\nкофе\nчай"),
            ),
            (
                "хлеб\nмёд\nчай",
                "\nмёд",
                "кофе",
                false,
                Some("хлеб\nкофе\nчай"),
            ),
            ("хлеб\nмёд\nчай", "\nмёд\n", "", false, Some("хлеб\nчай")),
            ("хлеб\nмёд", "\n", ",", false, Some("хлеб, мёд")),
            // Знаками перевод строки остаётся, где разбор не уверен («milch\nbrot») и в коде программы.
            ("Milch\nbrot", r"milch\nbrot", "Käse", false, Some("Käse")),
            (r"печать(а\nб)", r"а\nб", "в", false, Some("печать(в)")),
            (list, r"молоко\nпозвонить", "Сыр", true, Some("Сыр\nХлеб")),
        ] {
            assert_eq!(
                after(text, find, with, line).as_deref(),
                want,
                "{find} в {text}"
            );
        }
    }

    #[test]
    fn a_piece_returns_only_to_its_own_text() {
        let was = "Строка, которую убрали, и ещё длинный хвост после неё";
        let now = "Строка, и ещё длинный хвост после неё";
        let back = TextBack {
            window: WindowRef::NONE,
            id: Box::default(),
            back: Swap::between(now, was),
            now: now.to_owned(),
            saved: false,
        };
        assert_eq!(back.back.applied(now), was);
        let more = format!("Сверху дописали. {now}");
        let there = back.in_text(&more).unwrap();
        assert_eq!(there.applied(&more), format!("Сверху дописали. {was}"));
        assert_eq!(back.in_text("Совсем другой текст в другой вкладке"), None);
    }
}
