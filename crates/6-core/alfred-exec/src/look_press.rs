//! Ступень «картинка»: кнопку не нашли ни кодом, ни по имени, ни по надписи, тогда мозг смотрит
//! на снимок окна и называет место, а нажатие идёт через UI Automation в этой точке, без мыши.
//! Она для слов хозяина и готовых способов: в деле, которое ведёт мозг, снимок смотрит он сам.
//!
//! Мозг только указывает точку. Нажимает элемент, который берётся из списка UIA по рамке (самый
//! малый включённый под точкой с образцом нажатия), а не «тот, что UIA показывает»; нет такого — ничего не тронуто, мышь здесь не нужна (слово хозяина
//! 22.12: мышь последней, после картинки). Жмётся только обратимое, только в окне впереди, при
//! чужих вопросах программы и на листе не нажимается. Снимок уходит мозгу, как у самопроверки:
//! окно задачи, только во время задания, на диск ничего.

use std::sync::Arc;

use alfred_desktop::{Desktop, Patterns, UiElement, UiHands, UiQuery, UiRect, UiRole, WindowFrame};
use alfred_domain::{
    ActionOutcome, ActionRequest, Origin, Reversibility, WindowRef, command_risk, found_risk,
};

use crate::hands::{asks_in, invoke_proved, seen_not_wider};
use crate::numbered::{self, Numbered};
use crate::sight_press::{Found, mouse, on_sheet, silent};
use crate::{CancelToken, Clock, Executor, IntentLog};

/// Что считается «умеет нажиматься».
const PRESSABLE: Patterns = Patterns::INVOKE
    .with(Patterns::TOGGLE)
    .with(Patterns::SELECT)
    .with(Patterns::EXPAND);

/// Что считается «умеет нажиматься».
pub(crate) const fn pressable() -> Patterns {
    PRESSABLE
}

/// Сколько раз за просьбу мозг смотрит картинку.
const MAX_LOOKS: u8 = 2;

/// Точка на снимке окна в тысячных долях ширины и высоты (не зависит от размера снимка).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LookPoint {
    /// Слева направо, 0..=1000.
    pub x: u16,
    /// Сверху вниз, 0..=1000.
    pub y: u16,
}

/// Что мозг назвал на снимке.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pointed {
    /// Точку.
    At(LookPoint),
    /// Номер с ярлыка.
    Number(u16),
}

/// Мозг по картинке: по снимку окна называет, куда нажать, чтобы выполнить `target`.
pub trait Looker: Send + Sync {
    /// Спросить мозг: по готовому снимку с номерами, а без него снять окно и спросить точку.
    /// `None`: снять нельзя, мозг не ответил или не нашёл.
    fn point(
        &self,
        window: WindowRef,
        target: &str,
        numbered: Option<&Numbered>,
        cancel: &CancelToken,
    ) -> Option<Pointed>;

    /// План кончился: снимки задания дальше не хранятся (слово хозяина), сессия закрывается.
    fn end(&self);
}

impl<D: Desktop, C: Clock, L: IntentLog> Executor<D, C, L> {
    /// Конец плана: забыть счёт обращений и закрыть сессию мозга по картинке вместе со снимками.
    pub fn end_looks(&self) {
        *self
            .looks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        if let Some(looker) = &self.looker {
            looker.end();
        }
    }

    /// Подключить мозг по картинке: последнюю ступень нажатия перед отказом «не найдено».
    #[must_use]
    pub fn with_looker(mut self, looker: Arc<dyn Looker>) -> Self {
        self.looker = Some(looker);
        self
    }

    /// Показывать ли мозгу снимки окна по его просьбе (`look image`).
    #[must_use]
    pub const fn with_pictures(mut self, on: bool) -> Self {
        self.pictures = on;
        self
    }

    /// Нумеровать нажимаемое на снимках для мозга: он называет номер, а не точку.
    #[must_use]
    pub const fn with_numbers(mut self, on: bool) -> Self {
        self.numbers = on;
        self
    }
}

/// Нажать то, что мозг назвал по картинке. `None`: этот путь не годится, ничего не тронуто.
pub(crate) fn press<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    hands: &dyn UiHands,
    window: WindowRef,
    target: &str,
    cancel: &CancelToken,
) -> Option<ActionOutcome> {
    // Дело ведёт мозг: этот же снимок с номерами он получит следующим кругом и решит сам. Второй
    // мозг дела не знает, а ждать его секунды.
    if ex.aim.led() && ex.can_look() {
        return None;
    }
    let looker = ex.looker.as_ref()?;
    let eyes = ex.eyes.as_ref()?;
    if command_risk(target) != Reversibility::Reversible || cancel.is_cancelled() {
        return None;
    }
    if !ex.capture_allowed(window) || !ex.aimed().is_ok_and(|w| w == window) {
        return None;
    }
    // Вопрос программы («Удалить файл?») мозг по картинке не отвечает.
    if asks_in(&ex.desktop, hands, window) {
        return None;
    }
    let frame = eyes.frame(window)?;
    // На просьбу не больше двух обращений к мозгу по картинке (слово ведущего 22.12).
    {
        let mut used = ex
            .looks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let n = match *used {
            Some((turn, n)) if turn == req.turn => n,
            _ => 0,
        };
        if n >= MAX_LOOKS {
            return None;
        }
        *used = Some((req.turn, n + 1));
    }
    let numbered = ex.numbers.then(|| {
        let elements = hands.find(window, &UiQuery::new("", None)).ok()?;
        numbered::number(eyes.as_ref(), &frame, &elements, &[], true)
    });
    let (marks, picture) = numbered.flatten().unzip();
    let at = looker.point(window, target, picture.as_ref(), cancel)?;
    if cancel.is_cancelled() {
        return None;
    }
    // Пока мозг отвечал (до нескольких секунд), хозяин мог сменить окно, программа задать вопрос,
    // вкладка стать личной: всё проверяем заново и снимаем новый кадр.
    if cancel.is_cancelled()
        || !ex.capture_allowed(window)
        || !ex.aimed().is_ok_and(|w| w == window)
        || asks_in(&ex.desktop, hands, window)
    {
        return None;
    }
    let at = match at {
        Pointed::At(at) => at,
        // Что нажать, сказано просьбой, и она проверена выше: безымянный значок здесь годится.
        Pointed::Number(n) => {
            let seen = (&frame, marks.as_deref()?);
            return numbered::press(ex, req, hands, window, seen, n, false, cancel);
        }
    };
    let now = eyes.frame(window)?;
    if !same_picture(&frame, &now) {
        return None;
    }
    let point = screen_point(now.rect, at)?;
    let elements = hands.find(window, &UiQuery::new("", None)).ok()?;
    if on_sheet(point, &now, &elements) {
        return None;
    }
    if !silent(&elements) {
        return press_at(ex, req, hands, window, point, &elements);
    }
    // Программа своих кнопок не называет: нажать можно только то, что прочитано на самом месте.
    let found = Found::at(now, point, elements);
    let named = match found.read(ex, req, hands, window) {
        Ok(named) => named,
        Err(refusal) => return Some(refusal),
    };
    press_at(ex, req, hands, window, point, &found.elements).or_else(|| {
        named
            .then(|| mouse(ex, req, hands, window, &found, cancel))
            .flatten()
    })
}

/// Нажать через UI Automation элемент под точкой (без мыши). `None`: под точкой нет ничего,
/// что умеет нажиматься, или оно опасное: ничего не тронуто.
pub(crate) fn press_at<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    hands: &dyn UiHands,
    window: WindowRef,
    point: (i32, i32),
    elements: &[UiElement],
) -> Option<ActionOutcome> {
    // Опасное под точкой кончает всю лестницу: мышь по той же точке была бы той же ошибкой.
    let el = match safe_element_at(req, elements, point) {
        Ok(Some(el)) => el,
        Ok(None) => return None,
        Err(refusal) => return Some(refusal),
    };
    // Вопрос, написанный в самом окне, диалогом не считается: `asks` его не видит.
    if let Err(refusal) = crate::question::vet(ex, req, hands, window, &el.name) {
        return Some(refusal);
    }
    if ex.log.begin(req).is_err() {
        return None;
    }
    let outcome = invoke_proved(ex, hands, window, el);
    ex.log.finish(req.id, &outcome);
    Some(outcome)
}

/// Точка снимка в экранных координатах; за пределами окна — `None`.
pub(crate) fn screen_point(rect: UiRect, at: LookPoint) -> Option<(i32, i32)> {
    if at.x > 1000 || at.y > 1000 {
        return None;
    }
    let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
    if w <= 0 || h <= 0 {
        return None;
    }
    Some((
        rect.left + w * i32::from(at.x) / 1000,
        rect.top + h * i32::from(at.y) / 1000,
    ))
}

/// Тот же ли это кадр: рамка окна прежняя и не больше сотой доли выборки точек изменилась.
pub(crate) fn same_picture(a: &WindowFrame, b: &WindowFrame) -> bool {
    if a.rect != b.rect || a.width != b.width || a.bgrx.len() != b.bgrx.len() {
        return false;
    }
    let (mut seen, mut differs) = (0_usize, 0_usize);
    for (x, y) in a
        .bgrx
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.bgrx.as_chunks::<4>().0)
        .step_by(37)
    {
        seen += 1;
        differs += usize::from(x[..3] != y[..3]);
    }
    differs * 100 <= seen
}

/// Все элементы под точкой. Отказ: у какого-то из них имя опаснее просьбы. Имя самого документа не
/// в счёт: это заголовок («Как отправить отчёт.docx»), и лежит он под каждой точкой окна.
pub(crate) fn vet_under<'a>(
    req: &ActionRequest,
    elements: &'a [UiElement],
    point: (i32, i32),
) -> Result<Vec<&'a UiElement>, ActionOutcome> {
    let inside = |r: UiRect| {
        point.0 >= r.left && point.0 < r.right && point.1 >= r.top && point.1 < r.bottom
    };
    let under: Vec<&UiElement> = elements
        .iter()
        .filter(|e| e.rect.is_some_and(inside))
        .collect();
    let limit = req.kind.reversibility();
    if under
        .iter()
        .filter(|e| e.role != UiRole::Document)
        .any(|e| found_risk(&e.name, e.role == UiRole::Hyperlink) > limit)
    {
        return Err(crate::ui_ops::risky());
    }
    for e in &under {
        crate::ui_ops::print_vet(req, e)?;
    }
    Ok(under)
}

/// Нажимаемый элемент под точкой, если нажатие безопасно. Отказ: нажимаемые под точкой не
/// вложены друг в друга (какой из них виден, без `ElementFromPoint` не знаем); у любого
/// элемента под точкой, любой роли, имя опаснее просьбы; кнопка разрешает навсегда, а просили просто
/// разрешить; у безымянной кнопки нет имени и вокруг, а просьба пришла после чужого текста.
pub(crate) fn safe_element_at<'a>(
    req: &ActionRequest,
    elements: &'a [UiElement],
    point: (i32, i32),
) -> Result<Option<&'a UiElement>, ActionOutcome> {
    let under = vet_under(req, elements, point)?;
    let Some(el) = element_at(elements, point) else {
        return Ok(None);
    };
    // Все нажимаемые под точкой лежат цепочкой: каждый меньший внутри большего.
    let mut chain: Vec<UiRect> = under
        .iter()
        .filter(|e| e.enabled && e.patterns.intersects(PRESSABLE))
        .filter_map(|e| e.rect)
        .collect();
    chain.sort_by_key(|r| i64::from(r.right - r.left) * i64::from(r.bottom - r.top));
    let nested = chain.windows(2).all(|w| {
        w[1].left <= w[0].left
            && w[1].top <= w[0].top
            && w[1].right >= w[0].right
            && w[1].bottom >= w[0].bottom
    });
    if !nested {
        return Ok(None);
    }
    seen_not_wider(req, &el.name)?;
    let foreign = matches!(req.origin, Origin::Model { foreign_seen: true });
    if foreign && under.iter().all(|e| e.name.trim().is_empty()) {
        return Ok(None);
    }
    Ok(Some(el))
}

/// Самый маленький включённый элемент под точкой, который умеет нажиматься.
pub(crate) fn element_at(elements: &[UiElement], point: (i32, i32)) -> Option<&UiElement> {
    elements
        .iter()
        .filter(|e| e.enabled && e.patterns.intersects(PRESSABLE))
        .filter_map(|e| e.rect.map(|r| (e, r)))
        .filter(|(_, r)| {
            point.0 >= r.left && point.0 < r.right && point.1 >= r.top && point.1 < r.bottom
        })
        .min_by_key(|(_, r)| i64::from(r.right - r.left) * i64::from(r.bottom - r.top))
        .map(|(e, _)| e)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn el(name: &str, rect: UiRect, patterns: Patterns, enabled: bool) -> UiElement {
        let mut e = UiElement::new(vec![1].into(), name, UiRole::Button, enabled);
        e.rect = Some(rect);
        e.patterns = patterns;
        e
    }

    fn r(l: i32, t: i32, rr: i32, b: i32) -> UiRect {
        UiRect {
            left: l,
            top: t,
            right: rr,
            bottom: b,
        }
    }

    #[test]
    fn point_maps_into_window_and_rejects_outside() {
        let w = r(100, 200, 300, 400);
        assert_eq!(
            screen_point(w, LookPoint { x: 500, y: 500 }),
            Some((200, 300))
        );
        assert_eq!(screen_point(w, LookPoint { x: 1001, y: 0 }), None);
    }

    /// Берётся самый маленький нажимаемый включённый элемент, панель вокруг и выключенная кнопка нет.
    #[test]
    fn smallest_enabled_pressable_under_point_wins() {
        let list = vec![
            el("панель", r(0, 0, 500, 500), Patterns::INVOKE, true),
            el("кнопка", r(10, 10, 60, 40), Patterns::INVOKE, true),
            el("выключена", r(12, 12, 30, 30), Patterns::INVOKE, false),
            el("надпись", r(15, 15, 25, 25), Patterns::NONE, true),
        ];
        assert_eq!(
            element_at(&list, (20, 20)).map(|e| &*e.name),
            Some("кнопка")
        );
        assert!(element_at(&list, (700, 700)).is_none());
    }

    use crate::{ExecConfig, ManualClock, MemoryIntentLog};
    use alfred_desktop::{
        FakeDesktop, FakeUiHands, LaunchScript, UiScript, WindowEyes, WindowFrame,
    };
    use alfred_domain::{ActionId, ActionKind, AppId, Origin, Target, TurnId};

    struct Frame;
    impl WindowEyes for Frame {
        fn frame(&self, _: WindowRef) -> Option<WindowFrame> {
            Some(WindowFrame {
                rect: r(0, 0, 640, 480),
                width: 640,
                bgrx: vec![255; 640 * 480 * 4],
            })
        }
    }

    struct Says(Option<LookPoint>);
    impl Looker for Says {
        fn point(
            &self,
            _: WindowRef,
            _: &str,
            _: Option<&Numbered>,
            _: &CancelToken,
        ) -> Option<Pointed> {
            self.0.map(Pointed::At)
        }
        fn end(&self) {}
    }

    /// Мозг назвал точку, под ней кнопка без подходящего имени: нажимается она, и только она.
    #[test]
    fn brain_point_presses_the_element_under_it_and_nothing_else() {
        let go = |says: Option<LookPoint>, risky_name: bool| {
            let desk = FakeDesktop::new();
            let id = AppId::new("notepad").unwrap_or_else(|| unreachable!());
            desk.install(id.clone(), LaunchScript::OpensWindowAfter { polls: 1 });
            let win = desk.add_window(id);
            desk.set_foreground(win);
            desk.set_title(win, "Лист");
            let hands = Arc::new(FakeUiHands::new());
            let name = if risky_name {
                "Удалить всё"
            } else {
                "значок"
            };
            let mut near = el(name, r(180, 80, 220, 120), Patterns::INVOKE, true);
            near.runtime_id = vec![1, 1].into();
            let mut far = el("другой", r(400, 300, 440, 340), Patterns::INVOKE, true);
            far.runtime_id = vec![1, 2].into();
            hands.add(near, UiScript::Done).add(far, UiScript::Done);
            let ex = Executor::new(
                desk,
                ManualClock::new(),
                MemoryIntentLog::new(),
                ExecConfig::default(),
            )
            .with_hands(Arc::<FakeUiHands>::clone(&hands))
            .with_eyes(Arc::new(Frame))
            .with_looker(Arc::new(Says(says)));
            let req = ActionRequest {
                id: ActionId::new(1),
                turn: TurnId::new(1),
                kind: ActionKind::Press {
                    app: None,
                    target: Target::new("Применить"),
                },
                origin: Origin::Model {
                    foreign_seen: false,
                },
            };
            let out = ex.execute(&req, &CancelToken::new());
            (out, hands.invoked())
        };
        // Точка (300, 200) из 1000 это (192, 96) на экране: внутри «значка».
        let (out, hit) = go(Some(LookPoint { x: 300, y: 200 }), false);
        assert!(out.is_success(), "{out:?}");
        assert_eq!(hit, vec![vec![1, 1].into_boxed_slice()]);
        // Мозг не нашёл, или попал в пустое место, или под точкой опасное: ничего не нажато.
        for (says, risky) in [
            (None, false),
            (Some(LookPoint { x: 900, y: 900 }), false),
            (Some(LookPoint { x: 300, y: 200 }), true),
        ] {
            let (out, hit) = go(says, risky);
            assert!(!out.is_success() && hit.is_empty(), "{out:?} {hit:?}");
        }
    }

    /// Считает, сколько раз спросили второй мозг, и ничего не находит.
    #[derive(Default)]
    struct Asked(std::sync::atomic::AtomicU32);
    impl Looker for Asked {
        fn point(
            &self,
            _: WindowRef,
            _: &str,
            _: Option<&Numbered>,
            _: &CancelToken,
        ) -> Option<Pointed> {
            self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            None
        }
        fn end(&self) {}
    }

    /// 24.12, Impress на ПК: кнопки в окне не было, а искали её 9 секунд: весь путь дважды, и каждый
    /// раз спрашивали второй мозг по картинке. Мозг, который ведёт дело, смотрит на окно сам.
    #[test]
    fn a_missing_control_is_not_searched_twice_when_the_brain_leads() {
        let desk = FakeDesktop::new();
        let win = desk.add_window(AppId::new("notepad").unwrap_or_else(|| unreachable!()));
        desk.set_foreground(win);
        desk.set_title(win, "Лист");
        let hands = Arc::new(FakeUiHands::new());
        let there = el("Вставка", r(10, 10, 60, 40), Patterns::INVOKE, true);
        hands.add(there, UiScript::Done);
        let asked = Arc::new(Asked::default());
        let config = ExecConfig::default();
        let ex = Executor::new(desk, ManualClock::new(), MemoryIntentLog::new(), config)
            .with_hands(hands)
            .with_eyes(Arc::new(Frame))
            .with_looker(Arc::<Asked>::clone(&asked));
        let press = |name| ActionKind::Press {
            app: None,
            target: Target::new(name),
        };
        let set = |name| ActionKind::SetValue {
            app: None,
            spec: Box::new(alfred_domain::ValueSpec {
                target: Target::new(name),
                text: Target::new("5"),
            }),
        };
        // Сколько ждали, мс, и сколько раз спросили второй мозг.
        let go = |kind: ActionKind, done: bool| {
            let req = ActionRequest {
                id: ActionId::new(1),
                turn: TurnId::new(1),
                kind,
                origin: Origin::Model {
                    foreign_seen: false,
                },
            };
            let began = ex.clock.now();
            assert_eq!(ex.execute(&req, &CancelToken::new()).is_success(), done);
            let times = asked.0.swap(0, std::sync::atomic::Ordering::Relaxed);
            let took = ex.clock.now().saturating_sub(began);
            (took.as_millis(), times)
        };
        // Готовый способ и слова хозяина: как раньше, смотреть после них некому.
        assert_eq!(go(press("Таблица"), false), (2050, 2));
        assert_eq!(go(set("Ширина"), false), (2050, 0));
        // Мозг видел это окно, своих шагов с тех пор не было: появиться нужному неоткуда.
        ex.begin_round(true);
        ex.aim.screen_taken();
        assert_eq!(go(press("Таблица"), false), (0, 0));
        ex.aim.screen_taken();
        assert_eq!(go(set("Ширина"), false), (0, 0));
        // Свой шаг мог открыть диалог: его ждут, но один раз.
        go(press("Вставка"), true);
        assert_eq!(go(press("Таблица"), false), (1000, 0));
        assert_eq!(go(set("Ширина"), false), (1000, 0));
        // Набор тоже шаг: по нему показываются подсказки и найденное.
        ex.aim.screen_taken();
        let typed = ActionRequest {
            id: ActionId::new(2),
            turn: TurnId::new(1),
            kind: ActionKind::TypeText {
                text: Target::new("каз"),
            },
            origin: Origin::Model {
                foreign_seen: false,
            },
        };
        ex.aim_after(&typed, &ActionOutcome::Unknown, None);
        assert_eq!(go(press("Казань"), false), (1000, 0));
        // Дело кончено: дальше опять без мозга.
        ex.end_round(false);
        assert!(!ex.aim.led());
    }

    struct Reads;
    impl WindowEyes for Reads {
        fn frame(&self, w: WindowRef) -> Option<WindowFrame> {
            Frame.frame(w)
        }
        fn words(&self, _: &WindowFrame, _: UiRect) -> Vec<alfred_desktop::TextLine> {
            let line = |rect, text: &str| alfred_desktop::TextLine {
                rect,
                text: text.into(),
            };
            vec![
                line(r(180, 20, 220, 40), "Применить"),
                line(r(20, 20, 90, 40), "Размер кисти"),
            ]
        }
    }

    /// Надпись видна на снимке: сперва нажимается элемент под ней через UIA, мышь только если элемента нет.
    #[test]
    fn label_goes_through_uia_first_and_mouse_is_the_last_resort() {
        let go = |element_under: bool, name: &str| {
            let desk = FakeDesktop::new();
            let id = AppId::new("notepad").unwrap_or_else(|| unreachable!());
            desk.install(id.clone(), LaunchScript::OpensWindowAfter { polls: 1 });
            let win = desk.add_window(id);
            desk.set_foreground(win);
            desk.set_title(win, "Лист");
            let hands = Arc::new(FakeUiHands::new());
            hands.allow_drag();
            let at = if element_under {
                r(180, 20, 220, 40)
            } else {
                r(400, 20, 440, 40)
            };
            // Лента сверху: под ней листа нет, и надпись на ней не «на листе».
            hands.add(
                el("Лента", r(0, 0, 640, 60), Patterns::NONE, true),
                UiScript::Done,
            );
            hands.add(el(name, at, Patterns::INVOKE, true), UiScript::Done);
            let ex = Executor::new(
                desk,
                ManualClock::new(),
                MemoryIntentLog::new(),
                ExecConfig::default(),
            )
            .with_hands(Arc::<FakeUiHands>::clone(&hands))
            .with_eyes(Arc::new(Reads))
            .with_looker(Arc::new(Says(None)));
            let req = ActionRequest {
                id: ActionId::new(1),
                turn: TurnId::new(1),
                kind: ActionKind::Press {
                    app: None,
                    target: Target::new("Применить"),
                },
                origin: Origin::Model {
                    foreign_seen: false,
                },
            };
            ex.execute(&req, &CancelToken::new());
            (hands.invoked().len(), hands.dragged().len())
        };
        assert_eq!(go(true, "значок"), (1, 0));
        assert_eq!(go(false, "значок"), (0, 1));
        // Опасное под надписью кончает всю лестницу: ни нажатия, ни мыши.
        assert_eq!(go(true, "Удалить всё"), (0, 0));
    }

    /// «Нажми разрешить» по картинке: кнопка «Разрешить всегда» под точкой это больше, чем просили.
    #[test]
    fn a_seen_button_that_allows_forever_must_be_named_whole() {
        let press = |said: &str, button: &str| {
            let req = ActionRequest {
                id: ActionId::new(1),
                turn: TurnId::new(1),
                kind: ActionKind::Press {
                    app: None,
                    target: Target::new(said),
                },
                origin: Origin::OWNER_VOICE,
            };
            let button = el(button, r(0, 0, 100, 100), Patterns::INVOKE, true);
            safe_element_at(&req, &[button], (60, 60)).is_ok()
        };
        assert!(press("разрешить", "Разрешить один раз"));
        assert!(press("разрешить всегда", "Разрешить всегда"));
        assert!(!press("разрешить", "Разрешить всегда"));
        assert!(!press("да", "Yes, and don't ask again"));
    }

    /// Две нажимаемые не вложенные друг в друга под точкой: какая из них видна, не знаем, отказ.
    #[test]
    fn overlapping_pressables_and_changed_frames_are_refused() {
        let req = ActionRequest {
            id: ActionId::new(1),
            turn: TurnId::new(1),
            kind: ActionKind::Press {
                app: None,
                target: Target::new("x"),
            },
            origin: Origin::Model {
                foreign_seen: false,
            },
        };
        let a = el("а", r(0, 0, 100, 100), Patterns::INVOKE, true);
        let b = el("б", r(50, 50, 150, 150), Patterns::INVOKE, true);
        assert!(matches!(
            safe_element_at(&req, &[a.clone(), b], (60, 60)),
            Ok(None)
        ));
        let inner = el("в", r(40, 40, 70, 70), Patterns::INVOKE, true);
        assert!(matches!(
            safe_element_at(&req, &[a, inner], (60, 60)),
            Ok(Some(_))
        ));
        // Заголовок документа под точкой не кнопка, а надпись на кнопке в счёт.
        let mut under = el(
            "Удалить лишнее.docx",
            r(0, 0, 900, 900),
            Patterns::NONE,
            true,
        );
        let button = el("Жирный", r(40, 40, 70, 70), Patterns::INVOKE, true);
        under.role = UiRole::Document;
        let page = [under.clone(), button.clone()];
        assert!(matches!(
            safe_element_at(&req, &page, (60, 60)),
            Ok(Some(_))
        ));
        under.role = UiRole::Text;
        assert!(safe_element_at(&req, &[under, button], (60, 60)).is_err());
        let f = |v: u8| WindowFrame {
            rect: r(0, 0, 4, 4),
            width: 4,
            bgrx: vec![v; 64],
        };
        assert!(same_picture(&f(5), &f(5)) && !same_picture(&f(5), &f(9)));
    }
}
