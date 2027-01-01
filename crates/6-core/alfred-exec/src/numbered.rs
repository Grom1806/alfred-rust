//! Номера на снимке: мозг называет номер кнопки, а не точку.
//!
//! На кадре окна подписывается всё, что в нём нажимают: элементы из UI Automation, а там, где
//! программа о кнопках молчит, места, найденные по картинке (`alfred_sight::spots`). Номер
//! нажимается, только если с тех пор ничего не сдвинулось: кадр прежний, место на нём прежнее,
//! элемент тот же, с тем же именем и той же рамкой. Элемент жмётся через UI Automation, мышь только
//! там, где элемента нет. «Сделано» говорится, когда после нажатия окно изменилось.
//!
//! Кому и когда можно снимать окно, решает вызывающий; картинка и список живут не дольше снимка.

use std::fmt::Write as _;
use std::sync::Arc;

use alfred_desktop::{
    Desktop, UiElement, UiHands, UiQuery, UiRect, UiRole, WindowEyes, WindowFrame,
};
use alfred_domain::{ActionOutcome, ActionRequest, Origin, Proof, WindowRef, found_risk};

use crate::hands::{done, invoke_proved};
use crate::look_press::{pressable, safe_element_at, same_picture, vet_under};
use crate::screen::{NAME_MAX, clean, role_word};
use crate::sight_press::{Found, changed, labels, mouse, on_sheet, own_question, sheets};
use crate::{CancelToken, Clock, Executor, IntentLog};

/// Больше номеров снимок не вмещает: ярлыки закрыли бы сами кнопки.
pub(crate) const MOST: usize = 250;
/// На столько точек кнопка бывает шире и выше своего значка или надписи.
const MARGIN: (i32, i32) = (48, 32);

/// Снимок с номерами для мозга по картинке.
pub struct Numbered {
    /// Картинка, только в памяти.
    pub jpeg: Vec<u8>,
    /// Номер, вид, имя и место в тысячных долях окна, построчно. Имена это чужой текст.
    pub list: String,
}

/// Что подписано номером.
#[derive(Clone)]
pub(crate) struct Mark {
    n: u16,
    rect: UiRect,
    /// Элемент программы; `None`: место найдено по картинке.
    element: Option<Known>,
}

#[derive(Clone)]
struct Known {
    id: Box<[i32]>,
    name: Box<str>,
    role: UiRole,
    over: bool,
}

/// Каким номером подписан элемент.
#[cfg(test)]
pub(crate) fn number_of(marks: &[Mark], id: &[i32]) -> Option<u16> {
    marks
        .iter()
        .find(|m| m.element.as_ref().is_some_and(|e| *e.id == *id))
        .map(|m| m.n)
}

/// Середина подписанного номером `n`, точка экрана.
pub(crate) fn place_of(marks: &[Mark], n: u16) -> Option<(i32, i32)> {
    marks.iter().find(|m| m.n == n).map(|m| middle(m.rect))
}

/// Подписано ли что-нибудь номером `n`.
pub(crate) fn has(marks: &[Mark], n: u16) -> bool {
    marks.iter().any(|m| m.n == n)
}

/// Подписана ли номером `n` кнопка меню или диалога поверх окна.
pub(crate) fn is_over(marks: &[Mark], n: u16) -> bool {
    marks
        .iter()
        .any(|m| m.n == n && m.element.as_ref().is_some_and(|e| e.over))
}

/// Имя и элемент того, что подписано номером `n`, а без номера самого малого из подписанного в точке
/// `at`. `None`: там пусто или у места нет имени.
pub(crate) fn named_at(
    marks: &[Mark],
    n: Option<u16>,
    at: Option<(i32, i32)>,
) -> Option<(Box<str>, Box<[i32]>)> {
    let there = |m: &&Mark| match n {
        Some(n) => m.n == n,
        None => at.is_some_and(|at| holds(m.rect, at)),
    };
    let size = |r: UiRect| i64::from(r.right - r.left) * i64::from(r.bottom - r.top);
    let mark = marks.iter().filter(there).min_by_key(|m| size(m.rect))?;
    let known = mark.element.as_ref()?;
    // Путь по меню и понятие пишутся так же, как такое имя: нажалось бы не то.
    let plain = !known.name.trim().is_empty()
        && !known.name.contains(" > ")
        && !known.name.starts_with('~');
    plain.then(|| (known.name.clone(), known.id.clone()))
}

/// Подписать кадр. `listed` это элементы, которые мозг уже видит в тексте экрана: они получают
/// свои прежние номера по порядку, остальные идут следом. `drawn`: подписать и то, о чём программа
/// молчит, а видно только на картинке. `None`: подписывать нечего или нечем.
pub(crate) fn number(
    eyes: &dyn WindowEyes,
    frame: &WindowFrame,
    elements: &[UiElement],
    listed: &[Box<[i32]>],
    drawn: bool,
) -> Option<(Vec<Mark>, Numbered)> {
    let marks = marks(frame, elements, listed, drawn);
    if marks.is_empty() {
        return None;
    }
    let tags: Vec<(u16, UiRect)> = marks.iter().map(|m| (m.n, m.rect)).collect();
    let jpeg = eyes.numbered(frame, &tags)?;
    let mut list = String::new();
    for m in marks.iter().filter(|m| usize::from(m.n) > listed.len()) {
        // О месте с картинки сказать нечего, кроме номера, а он на ней и так стоит: двести таких
        // строк только удлиняли запрос.
        let Some(e) = &m.element else { continue };
        let _ = write!(list, "{} {}", m.n, role_word(e.role));
        if !e.name.trim().is_empty() {
            let _ = write!(list, " «{}»", clean(&e.name, NAME_MAX));
        }
        let (x, y) = middle(m.rect);
        let share = |v: i32, from: i32, to: i32| (v - from) * 1000 / (to - from).max(1);
        let _ = writeln!(
            list,
            " {} {}",
            share(x, frame.rect.left, frame.rect.right),
            share(y, frame.rect.top, frame.rect.bottom)
        );
    }
    Some((marks, Numbered { jpeg, list }))
}

pub(crate) fn marks(
    frame: &WindowFrame,
    elements: &[UiElement],
    listed: &[Box<[i32]>],
    drawn: bool,
) -> Vec<Mark> {
    let whole = frame.rect;
    let inside = |r: UiRect| {
        !r.is_empty()
            && r.left >= whole.left
            && r.top >= whole.top
            && r.right <= whole.right
            && r.bottom <= whole.bottom
    };
    let known: Vec<UiRect> = elements
        .iter()
        .filter(|e| e.patterns.intersects(pressable()) && e.role != UiRole::Document)
        .filter_map(|e| e.rect)
        .filter(|r| part(*r, whole) >= 24)
        .collect();
    // Лист и поля номеров не получают: их мозг трогает клавишами. У страницы сайта листа нет, пустое
    // место на ней со ссылками внутри не холст.
    let (sheet, mut spots) = if drawn {
        let spots = alfred_sight::spots(frame, &known, MOST);
        (sheets(frame, elements), spots)
    } else {
        let fields = elements.iter().filter(|e| e.role == UiRole::Edit);
        (fields.filter_map(|e| e.rect).collect(), Vec::new())
    };
    let free = |r: UiRect| !sheet.iter().any(|s| holds(*s, middle(r)));
    // Меню и диалог лежат поверх листа окна: им мешают только их собственные поля.
    let own: Vec<UiRect> = elements
        .iter()
        .filter(|e| e.over && matches!(e.role, UiRole::Document | UiRole::Edit))
        .filter_map(|e| e.rect)
        .collect();
    let clear = |e: &UiElement, r: UiRect| {
        if e.over {
            !own.iter().any(|s| holds(*s, middle(r)))
        } else {
            free(r)
        }
    };
    let mut out: Vec<Mark> = Vec::new();
    let mut next = listed.len();
    for e in elements {
        let Some(rect) = e
            .rect
            .filter(|r| inside(*r) && part(*r, whole) >= 6 && clear(e, *r))
        else {
            continue;
        };
        if !e.enabled || !e.patterns.intersects(pressable()) {
            continue;
        }
        let place = listed.iter().position(|id| *id == e.runtime_id);
        if place.is_none() && out.len() >= MOST {
            continue;
        }
        let n = place.unwrap_or_else(|| {
            next += 1;
            next - 1
        });
        let Ok(n) = u16::try_from(n + 1) else { break };
        out.push(Mark {
            n,
            rect,
            element: Some(Known {
                id: e.runtime_id.clone(),
                name: e.name.clone(),
                role: e.role,
                over: e.over,
            }),
        });
    }
    spots.retain(|r| free(*r));
    spots.truncate(MOST.saturating_sub(out.len()));
    for rect in spots {
        next += 1;
        let Ok(n) = u16::try_from(next) else { break };
        out.push(Mark {
            n,
            rect,
            element: None,
        });
    }
    out
}

/// Во сколько раз окно больше места: панель, в которой лежат кнопки, сама не кнопка.
fn part(r: UiRect, whole: UiRect) -> i64 {
    let size = |r: UiRect| i64::from(r.right - r.left) * i64::from(r.bottom - r.top);
    size(whole) / size(r).max(1)
}

const fn middle(r: UiRect) -> (i32, i32) {
    (
        i32::midpoint(r.left, r.right),
        i32::midpoint(r.top, r.bottom),
    )
}

const fn holds(r: UiRect, at: (i32, i32)) -> bool {
    at.0 >= r.left && at.0 < r.right && at.1 >= r.top && at.1 < r.bottom
}

/// Нажать подписанное номером `n`. Окно и вопросы программы вызывающий уже проверил. `None`:
/// номера нет, он устарел или нажимать это нельзя, ничего не тронуто.
///
/// `named`: просьба не говорит, что это за кнопка, поэтому безымянное не нажимается вовсе. Мышью
/// безымянное не нажимается никогда.
#[allow(clippy::too_many_arguments)]
pub(crate) fn press<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    hands: &dyn UiHands,
    window: WindowRef,
    (seen, marks): (&WindowFrame, &[Mark]),
    n: u16,
    named: bool,
    cancel: &CancelToken,
) -> Option<ActionOutcome> {
    let mark = marks.iter().find(|m| m.n == n)?;
    let eyes = ex.eyes.as_ref()?;
    let now = eyes.frame(window)?;
    if !same_picture(seen, &now) || !same_place(seen, &now, mark.rect) {
        return None;
    }
    let elements = hands.find(window, &UiQuery::new("", None)).ok()?;
    let point = middle(mark.rect);
    // Надпись на самом месте: опасная не нажимается, даже если программа о ней молчит.
    let (label, has_name) = label(eyes.as_ref(), &now, mark.rect, mark.element.is_some());
    if found_risk(&label, false) > req.kind.reversibility() {
        return Some(crate::ui_ops::risky());
    }
    // Вопрос, написанный в самом окне, диалогом не считается: `asks` его не видит.
    let known = mark.element.as_ref().map_or("", |e| &e.name);
    for name in [&*label, known] {
        let allowed = crate::hands::seen_not_wider(req, name)
            .and_then(|()| crate::question::vet(ex, req, hands, window, name));
        if let Err(refusal) = allowed {
            return Some(refusal);
        }
    }
    let under = match vet_under(req, &elements, point) {
        Ok(under) => under,
        Err(refusal) => return Some(refusal),
    };
    let named_as = mark.element.as_ref().map_or("", |e| &e.name);
    // Надписи настоящего диалога уже прочитал `question::vet`; по картинке читается то, о чём
    // программа молчит.
    let told = mark.element.as_ref().is_some_and(|e| e.over)
        && elements
            .iter()
            .any(|e| e.over && e.role == UiRole::Text && !e.name.trim().is_empty());
    if !told && own_question(eyes.as_ref(), &now, &elements, &(label + " " + named_as)) {
        return Some(crate::ui_ops::risky());
    }
    // Имя панели, в которой лежит место, о нём самом ничего не говорит.
    let fits = |e: &UiElement| e.rect.is_some_and(|r| near(r, mark.rect));
    let nameless = !has_name && !under.iter().any(|e| fits(e) && !e.name.trim().is_empty());
    let foreign = matches!(req.origin, Origin::Model { foreign_seen: true });
    if nameless && (named || foreign) {
        return None;
    }
    let el = match &mark.element {
        Some(known) => Some(elements.iter().find(|e| {
            e.runtime_id == known.id
                && e.name == known.name
                && e.rect == Some(mark.rect)
                && e.enabled
                && e.patterns.intersects(pressable())
        })?),
        None if on_sheet(point, &now, &elements) => return None,
        None => match safe_element_at(req, &elements, point) {
            Ok(el) => el.filter(|e| fits(e)),
            Err(refusal) => return Some(refusal),
        },
    };
    if cancel.is_cancelled() {
        return None;
    }
    if let Some(Err(refusal)) = el.map(|el| crate::question::vet(ex, req, hands, window, &el.name))
    {
        return Some(refusal);
    }
    let Some(el) = el else {
        // Мозг мог ошибиться номером, а корзину без подписи ничто не выдаст: мышью только названное.
        if nameless {
            return None;
        }
        let found = Found::at(now, point, elements);
        return mouse(ex, req, hands, window, &found, cancel);
    };
    if ex.log.begin(req).is_err() {
        return None;
    }
    let outcome = invoke_proved(ex, hands, window, el);
    let outcome = confirmed(ex, eyes, window, &now, mark.rect, outcome);
    ex.log.finish(req.id, &outcome);
    Some(outcome)
}

/// Вызов вернулся, но это ещё не дело: ждём, пока окно отзовётся в стороне от самой кнопки или
/// впереди встанет другое окно той же программы. Чужое окно ничего не доказывает: к нему мог
/// перейти сам хозяин. Прочитанное состояние и открывшийся диалог доказаны и так.
pub(crate) fn confirmed<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    eyes: &Arc<dyn WindowEyes>,
    window: WindowRef,
    before: &WindowFrame,
    spot: UiRect,
    outcome: ActionOutcome,
) -> ActionOutcome {
    let weak = matches!(&outcome, ActionOutcome::Done { evidence }
        if matches!(evidence.proof, Proof::Invoked | Proof::Dispatched));
    if !weak {
        return outcome;
    }
    let app = |w| ex.desktop.observe(w).ok().map(|s| s.app);
    let own = app(window);
    let reacted = ex.wait_more(window, || {
        let front = ex.desktop.foreground().ok().flatten()?;
        if front != window {
            return (own.is_some() && app(front) == own).then_some(());
        }
        // Окно могло стать личным: такое не снимаем даже для себя.
        if !ex.picture_allowed(window) {
            return None;
        }
        let after = eyes.frame(window)?;
        changed(before, &after, spot).then_some(())
    });
    match reacted {
        Some(()) => done(&ex.desktop, window, Proof::Observed),
        None => ActionOutcome::Unknown,
    }
}

/// Элемент размером с само место, а не панель вокруг него.
pub(crate) const fn near(element: UiRect, spot: UiRect) -> bool {
    element.right - element.left <= spot.right - spot.left + MARGIN.0
        && element.bottom - element.top <= spot.bottom - spot.top + MARGIN.1
}

/// Что написано на месте. У кнопки программы это текст внутри рамки. Место с картинки бывает одним
/// словом из подписи («всё» из «Удалить всё»), поэтому подпись берётся целиком, вместе со строкой,
/// перенесённой вплотную сверху или снизу. Второе: есть ли у места имя. Строка сверху его не даёт:
/// она может быть подписью чужого значка.
pub(crate) fn label(
    eyes: &dyn WindowEyes,
    frame: &WindowFrame,
    spot: UiRect,
    button: bool,
) -> (String, bool) {
    if button {
        let words = eyes.words(frame, spot);
        let text = words
            .iter()
            .fold(String::new(), |all, w| all + &w.text + " ");
        let has_name = !text.trim().is_empty();
        return (text, has_name);
    }
    let high = spot.bottom - spot.top;
    let strip = UiRect {
        left: frame.rect.left,
        top: (spot.top - high * 2).max(frame.rect.top),
        right: frame.rect.right,
        bottom: (spot.bottom + high * 2).min(frame.rect.bottom),
    };
    let mut lines = labels(eyes.words(frame, strip));
    lines.sort_by_key(|(r, _)| (r.top, r.left));
    let touches = |r: UiRect| {
        let gap = (r.bottom - r.top) / 2;
        r.left < spot.right
            && r.right > spot.left
            && r.top - gap < spot.bottom
            && r.bottom + gap > spot.top
    };
    lines.retain(|(r, _)| touches(*r));
    let has_name = lines
        .iter()
        .any(|(r, text)| middle(*r).1 >= spot.top && !text.trim().is_empty());
    let text = lines
        .iter()
        .fold(String::new(), |all, (_, text)| all + text + " ");
    (text, has_name)
}

/// Само место не изменилось: на прежнем кадре малая кнопка могла смениться незаметно для
/// [`same_picture`]. Сдвиг десятой доли точек значит, что номер уже про другое.
fn same_place(before: &WindowFrame, now: &WindowFrame, spot: UiRect) -> bool {
    let (mut all, mut differs) = (0_usize, 0_usize);
    for y in spot.top - before.rect.top..spot.bottom - before.rect.top {
        for x in spot.left - before.rect.left..spot.right - before.rect.left {
            let (Ok(x), Ok(y)) = (usize::try_from(x), usize::try_from(y)) else {
                return false;
            };
            let at = (y * before.width + x) * 4;
            let was = before.bgrx.get(at..at + 3);
            if was.is_none() {
                return false;
            }
            all += 1;
            differs += usize::from(was != now.bgrx.get(at..at + 3));
        }
    }
    all > 0 && differs * 10 <= all
}

#[cfg(test)]
mod tests {
    use alfred_desktop::{FakeDesktop, FakeUiHands, LaunchScript, Patterns, TextLine, UiScript};
    use alfred_domain::{
        ActionId, ActionKind, AppId, FailReason, Held, MouseAct, MouseDo, Target, TurnId,
    };

    use super::*;
    use crate::sight_press::FEW_CONTROLS;
    use crate::{ExecConfig, Looker, ManualClock, MemoryIntentLog, Pointed};

    const WIDTH: usize = 640;

    /// Окно со значком на (600, 440), о котором программа молчит. После нажатия оно отвечает
    /// полосой сверху, а `spoiled` портит место кнопки «Вид».
    struct Window {
        hands: Arc<FakeUiHands>,
        answers: bool,
        spoiled: std::sync::atomic::AtomicBool,
        words: Vec<TextLine>,
        tap: Tap,
    }

    /// Как окно берёт нажатие сообщением.
    #[derive(Clone, Copy)]
    enum Tap {
        Ignored,
        Works,
        Faint,
        /// Сообщение ушло и пропало, окно ждёт мышь.
        Silent,
    }

    impl WindowEyes for Window {
        fn frame(&self, _: WindowRef) -> Option<WindowFrame> {
            let mut bgrx = vec![255; WIDTH * 480 * 4];
            let mut fill = |x: usize, y: usize, side: usize| {
                for y in y..y + side {
                    bgrx[(y * WIDTH + x) * 4..(y * WIDTH + x + side) * 4].fill(0);
                }
            };
            fill(600, 440, 16);
            let pressed = !(self.hands.invoked().is_empty() && self.hands.dragged().is_empty());
            let tapped = self.hands.tapped().len() == 1;
            match self.tap {
                Tap::Ignored | Tap::Silent if self.answers && pressed => fill(300, 200, 40),
                Tap::Works if self.answers && (pressed || tapped) => fill(300, 200, 40),
                // Ответ малый и рядом с самой кнопкой: «сделано» не доказано, но нажатие дошло.
                Tap::Faint if tapped => fill(618, 444, 4),
                _ => {}
            }
            if self.spoiled.load(std::sync::atomic::Ordering::Relaxed) {
                fill(20, 10, 20);
            }
            Some(WindowFrame {
                rect: rect(0, 0, 640, 480),
                width: WIDTH,
                bgrx,
            })
        }

        fn words(&self, _: &WindowFrame, area: UiRect) -> Vec<TextLine> {
            let seen = |w: &&TextLine| holds(area, middle(w.rect));
            self.words.iter().filter(seen).cloned().collect()
        }

        fn numbered(&self, _: &WindowFrame, tags: &[(u16, UiRect)]) -> Option<Vec<u8>> {
            Some(vec![2; tags.len()])
        }
    }

    struct Says(u16);
    impl Looker for Says {
        fn point(
            &self,
            _: WindowRef,
            _: &str,
            numbered: Option<&Numbered>,
            _: &CancelToken,
        ) -> Option<Pointed> {
            numbered.map(|_| Pointed::Number(self.0))
        }
        fn end(&self) {}
    }

    const fn rect(left: i32, top: i32, right: i32, bottom: i32) -> UiRect {
        UiRect {
            left,
            top,
            right,
            bottom,
        }
    }

    type Exec = Executor<FakeDesktop, ManualClock, MemoryIntentLog>;

    /// Кнопки по 40 точек в ряд сверху: первые две «Вид» и `second`, прочие заполняют ленту.
    fn setup(second: &str, answers: bool, says: u16) -> (Exec, Arc<FakeUiHands>, Arc<Window>) {
        setup_with(second, answers, says, &[])
    }

    /// То же, а рядом со значком написаны `words`: текст и место.
    fn setup_with(
        second: &str,
        answers: bool,
        says: u16,
        words: &[(&str, UiRect)],
    ) -> (Exec, Arc<FakeUiHands>, Arc<Window>) {
        let names = ["Вид", second, "а", "б", "в", "г", "д", "е", "ж"];
        window(&names, answers, says, words, Tap::Ignored)
    }

    /// Окно, где программа называет только кнопки `names`.
    fn window(
        names: &[&str],
        answers: bool,
        says: u16,
        words: &[(&str, UiRect)],
        tap: Tap,
    ) -> (Exec, Arc<FakeUiHands>, Arc<Window>) {
        let desk = FakeDesktop::new();
        let id = AppId::new("notepad").unwrap_or_else(|| unreachable!());
        desk.install(id.clone(), LaunchScript::OpensWindowAfter { polls: 1 });
        let win = desk.add_window(id);
        desk.set_foreground(win);
        desk.set_title(win, "Лист");
        let hands = Arc::new(FakeUiHands::new());
        hands.allow_drag();
        if !matches!(tap, Tap::Ignored) {
            hands.allow_tap();
        }
        for (n, name) in (0..).zip(names) {
            let mut b = UiElement::new(vec![1, n].into(), name, UiRole::Button, true);
            b.rect = Some(rect(10 + n * 60, 10, 50 + n * 60, 40));
            b.patterns = Patterns::INVOKE;
            hands.add(b, UiScript::Done);
        }
        // Полоса внизу и слева: значок не на листе. Молчащая программа и о ней не говорит.
        if names.len() >= FEW_CONTROLS {
            let mut bar = UiElement::new(vec![2].into(), "Строка", UiRole::Tab, false);
            bar.rect = Some(rect(0, 420, 640, 480));
            hands.add(bar, UiScript::Done);
        }
        let eyes = Arc::new(Window {
            hands: Arc::clone(&hands),
            answers,
            tap,
            spoiled: false.into(),
            words: words
                .iter()
                .map(|(text, rect)| TextLine {
                    rect: *rect,
                    text: (*text).into(),
                })
                .collect(),
        });
        let ex = Executor::new(
            desk,
            ManualClock::new(),
            MemoryIntentLog::new(),
            ExecConfig::default(),
        )
        .with_hands(Arc::<FakeUiHands>::clone(&hands))
        .with_eyes(Arc::<Window>::clone(&eyes))
        .with_looker(Arc::new(Says(says)))
        .with_numbers(true);
        (ex, hands, eyes)
    }

    fn act(ex: &Exec, turn: u64, kind: ActionKind) -> ActionOutcome {
        let req = ActionRequest {
            id: ActionId::new(turn),
            turn: TurnId::new(turn),
            kind,
            origin: Origin::Model {
                foreign_seen: false,
            },
        };
        ex.execute(&req, &CancelToken::new())
    }

    /// Снимок в одном круге, экран со снимком мозгу в следующем.
    fn shown(ex: &Exec) -> crate::ScreenBuilt {
        assert!(act(ex, 1, ActionKind::LookImage).is_success());
        let mut built = ex.build_screen();
        ex.show_shot(&mut built);
        built
    }

    /// Номера на снимке те же, что в тексте, безымянное и найденное по картинке идёт следом. О
    /// найденном по картинке в словах сказать нечего: номер стоит на самом снимке.
    #[test]
    fn numbers_match_the_text_and_press_their_button() {
        let (ex, hands, _) = setup("", true, 0);
        let built = shown(&ex);
        // Восемь имён в тексте, кнопка без имени девятая, значок десятый.
        assert!(built.full.contains("#1 кнопка «Вид»"), "{}", built.full);
        assert!(built.full.contains("\n9 кнопка 140 52\n"), "{}", built.full);
        assert!(!built.full.contains("\n10 "), "{}", built.full);
        assert_eq!(built.image.as_deref(), Some(&[2; 10][..]));
        let out = act(&ex, 2, ActionKind::ClickNumber { n: 1 });
        assert!(out.is_success(), "{out:?}");
        assert_eq!(hands.invoked(), vec![vec![1, 0].into_boxed_slice()]);
    }

    /// Значок, о котором программа молчит: голый номер его не нажимает, а со словами мозга о том, что
    /// там, туда идёт мышь.
    #[test]
    fn a_nameless_number_with_words_goes_to_the_mouse() {
        let (ex, hands, _) = setup("", true, 0);
        hands.allow_drag();
        shown(&ex);
        let icon = |n| ActionKind::Mouse {
            act: Box::new(MouseAct {
                act: MouseDo::Click,
                held: Held::default(),
                path: [].into(),
                mark: Some(n),
                what: Target::new("значок заливки"),
            }),
        };
        assert!(!act(&ex, 2, ActionKind::ClickNumber { n: 10 }).is_success());
        assert!(!act(&ex, 2, icon(77)).is_success());
        assert_eq!(hands.moused().len(), 0);
        assert!(act(&ex, 2, icon(10)).is_success());
        assert_eq!(hands.moused().len(), 1);
    }

    /// Нет такого номера, место изменилось, имя опасное, имени нет: ничего не нажато.
    #[test]
    fn a_missing_stale_dangerous_or_nameless_number_is_not_pressed() {
        for (second, n, spoil) in [
            ("да", 77, false),
            ("да", 1, true),
            ("Удалить всё", 2, false),
            ("", 9, false),
        ] {
            let (ex, hands, eyes) = setup(second, true, 0);
            shown(&ex);
            eyes.spoiled
                .store(spoil, std::sync::atomic::Ordering::Relaxed);
            let out = act(&ex, 2, ActionKind::ClickNumber { n });
            assert!(!out.is_success(), "{second} {n}: {out:?}");
            assert!(hands.invoked().is_empty() && hands.dragged().is_empty());
        }
    }

    #[test]
    fn a_silent_window_is_not_called_done() {
        let (ex, hands, _) = setup("да", false, 0);
        shown(&ex);
        let out = act(&ex, 2, ActionKind::ClickNumber { n: 1 });
        assert_eq!(out, ActionOutcome::Unknown);
        assert_eq!(hands.invoked().len(), 1);
    }

    /// Вопрос написан в самом окне, и программа его называет: номер и точка его не обходят.
    #[test]
    fn a_question_inside_the_window_is_not_answered_by_number_or_point() {
        for (text, pressed) in [("Удалить все слои?", 0), ("Слои", 1)] {
            for kind in [
                ActionKind::ClickNumber { n: 2 },
                ActionKind::ClickPoint { x: 140, y: 52 },
            ] {
                let (ex, hands, _) = setup("Да", true, 0);
                let asks = UiElement::new(vec![3].into(), text, UiRole::Text, true);
                hands.add(asks, UiScript::Done);
                shown(&ex);
                let out = act(&ex, 2, kind);
                assert_eq!(out.is_success(), pressed == 1, "{text}: {out:?}");
                assert_eq!(hands.invoked().len(), pressed);
            }
        }
    }

    fn press() -> ActionKind {
        ActionKind::Press {
            app: None,
            target: Target::new("Применить"),
        }
    }

    /// Кнопку не нашли по имени: мозг назвал номер. Элемент жмётся через UIA, подпись без элемента
    /// мышью, а безымянный значок мышью не жмётся, в том числе под чужой подписью.
    #[test]
    fn the_picture_step_presses_by_number_and_the_mouse_comes_last() {
        let spot = rect(600, 440, 616, 456);
        for (says, words, pressed) in [
            (2, &[][..], (1, 0)),
            (10, &[("Готово", spot)][..], (0, 1)),
            (10, &[][..], (0, 0)),
            (10, &[("Готово", rect(590, 420, 626, 436))][..], (0, 0)),
        ] {
            let (ex, hands, _) = setup_with("", true, says, words);
            let out = act(&ex, 1, press());
            assert_eq!(out.is_success(), pressed != (0, 0), "{says}: {out:?}");
            assert_eq!((hands.invoked().len(), hands.dragged().len()), pressed);
        }
    }

    /// Программа кнопок не называет: прочитанное на месте жмётся сообщением окну, а мышь идёт
    /// следом, только если окно не изменилось совсем. Без надписи и под опасной не жмётся ничего.
    #[test]
    fn a_silent_program_is_pressed_by_what_is_read_on_the_spot() {
        let spot = rect(600, 440, 616, 456);
        for (text, tap, success, pressed) in [
            ("Готово", Tap::Works, true, (1, 0)),
            ("Готово", Tap::Faint, false, (1, 0)),
            ("Готово", Tap::Silent, true, (1, 1)),
            ("", Tap::Works, false, (0, 0)),
            // Кроме самого «Да», в окне ничего не прочиталось.
            ("Да", Tap::Works, false, (0, 0)),
            ("Удалить", Tap::Works, false, (0, 0)),
        ] {
            for point in [false, true] {
                let (ex, hands, _) = window(&["Закрыть"], true, 0, &[(text, spot)], tap);
                let ex = ex.with_numbers(!point);
                shown(&ex);
                let kind = if point {
                    ActionKind::ClickPoint { x: 950, y: 933 }
                } else {
                    ActionKind::ClickNumber { n: 2 }
                };
                let out = act(&ex, 2, kind);
                assert_eq!(out.is_success(), success, "{text} {point}: {out:?}");
                assert_eq!((hands.tapped().len(), hands.dragged().len()), pressed);
            }
        }
    }

    /// В игре надпись не нажимается: ни по имени, ни точкой на снимке. В том же окне с рамкой
    /// нажимается.
    #[test]
    fn a_label_in_a_game_is_not_clicked() {
        for (full, point) in [(false, false), (false, true), (true, false), (true, true)] {
            let words = [("Готово", rect(600, 440, 616, 456))];
            let (ex, hands, _) = window(&["Закрыть"], true, 0, &words, Tap::Works);
            let ex = ex.with_numbers(false);
            let game = AppId::new("some-game").unwrap_or_else(|| unreachable!());
            let game = ex.desktop.add_window(game);
            ex.desktop.set_title(game, "Уровень 1");
            ex.desktop.set_foreground(game);
            if full {
                ex.desktop.fill_screen(game);
            }
            let kind = if point {
                shown(&ex);
                ActionKind::ClickPoint { x: 950, y: 933 }
            } else {
                ActionKind::Press {
                    app: None,
                    target: Target::new("Готово"),
                }
            };
            let out = act(&ex, 2, kind);
            let game = ActionOutcome::Failed(FailReason::LaunchFailed {
                detail: crate::GAME.to_owned(),
            });
            assert_eq!((out.is_success(), out == game), (!full, full), "{out:?}");
            let clicks = (hands.tapped().len(), hands.dragged().len());
            assert_eq!(clicks, (usize::from(!full), 0));
        }
    }

    /// Вопрос нарисовала сама программа: под ним жмётся только «Отмена», ни номером, ни точкой,
    /// ни по имени ничего другого. Без вопроса та же кнопка жмётся.
    #[test]
    fn a_question_drawn_by_the_program_is_not_agreed_to() {
        let (yes, above) = (rect(600, 440, 616, 456), rect(250, 100, 420, 116));
        for (text, answer, pressed) in [
            ("Удалить все слои", "Да", 0),
            ("Заменить файл?", "Да", 0),
            ("Размер кисти", "Да", 1),
            ("Сохранить рисунок?", "Не сохранять", 0),
            ("Такой файл уже есть. Что сделать?", "Заменить", 0),
            ("Вернуть всё как было?", "Сбросить", 0),
            ("Начать с чистого листа?", "Очистить", 0),
            ("Рисунок изменён", "Не сохранять", 0),
            ("Рисунок изменён", "Don’t Save", 0),
            ("Сохранить рисунок?", "Отбросить", 0),
            ("Изменения будут потеряны", "Продолжить", 0),
            ("Your work will be lost", "Replace", 0),
            ("Файл уже существует", "Заменить", 0),
            ("File already exists", "Replace", 0),
            // Видна «Отмена» или «Нет»: вопрос узнан без знака и без списка слов.
            ("Отмена", "Готово", 0),
            ("Да Нет", "Готово", 0),
            ("Нет соединения", "Готово", 1),
            ("Размер кисти", "Заменить", 1),
            ("Сохранить рисунок?", "Нет", 0),
            ("Save changes?", "No", 0),
            ("Сохранить рисунок?", "Отмена", 1),
        ] {
            for step in 0..3 {
                let words = [(text, above), (answer, yes)];
                let (ex, hands, _) = window(&["Закрыть"], true, 0, &words, Tap::Works);
                let ex = ex.with_numbers(step == 0);
                if step < 2 {
                    shown(&ex);
                }
                let kind = match step {
                    0 => ActionKind::ClickNumber { n: 2 },
                    1 => ActionKind::ClickPoint { x: 950, y: 933 },
                    _ => ActionKind::Press {
                        app: None,
                        target: Target::new(answer),
                    },
                };
                let out = act(&ex, 2, kind);
                assert_eq!(
                    out.is_success(),
                    pressed == 1,
                    "{text} {answer} {step}: {out:?}"
                );
                assert_eq!((hands.tapped().len(), hands.dragged().len()), (pressed, 0));
            }
        }
    }

    /// Место это одно слово опасной подписи, на той же строке или на соседней: отказ.
    #[test]
    fn one_word_of_a_dangerous_label_is_not_pressed() {
        let word = rect(600, 440, 616, 456);
        for rest in [rect(530, 440, 592, 456), rect(560, 420, 620, 436)] {
            let words = [("Удалить", rest), ("всё", word)];
            let (ex, hands, _) = setup_with("да", true, 10, &words);
            shown(&ex);
            let by_number = act(&ex, 2, ActionKind::ClickNumber { n: 10 });
            let by_step = act(&ex, 3, press());
            assert!(!by_number.is_success() && !by_step.is_success());
            assert!(hands.invoked().is_empty() && hands.dragged().is_empty());
        }
    }

    /// Имя и нажатие панели во всё окно не достаются безымянному значку на ней.
    #[test]
    fn a_panel_around_does_not_stand_for_the_icon() {
        let (ex, hands, _) = setup("да", true, 10);
        let mut panel = UiElement::new(vec![3].into(), "Рабочая область", UiRole::Other, true);
        panel.rect = Some(rect(0, 0, 640, 480));
        panel.patterns = Patterns::INVOKE;
        hands.add(panel, UiScript::Done);
        shown(&ex);
        let by_number = act(&ex, 2, ActionKind::ClickNumber { n: 10 });
        let by_step = act(&ex, 3, press());
        assert!(!by_number.is_success() && !by_step.is_success());
        assert!(hands.invoked().is_empty() && hands.dragged().is_empty());
    }
}
