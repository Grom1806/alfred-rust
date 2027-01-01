//! Мазок, новая фигура и щелчок: мышь по листу программы.
//!
//! Лист находится на свежем снимке тем же способом, каким он описан мозгу. Не нашёлся, закрыт или
//! личный — честный отказ: по остальному окну мышь не водится. Готово, только если на листе
//! появился след.

use std::time::Duration;

use alfred_desktop::{
    Desktop, UiElement, UiHands, UiQuery, UiRect, UiRole, WindowEyes, WindowFrame,
};
use alfred_domain::{
    ActionOutcome, ActionRequest, AppId, FailReason, Proof, SheetPoint, WindowRef,
};
use alfred_lessons::Picture;
use alfred_sight::{Canvas, clear_at, look_at, luma_at};

use crate::canvas::{controls, see};
use crate::hands::{cancelled_before, done, no_hands, resolve_window, vet_game};
use crate::journal::not_logged;
use crate::open_app::fail;
use crate::{CancelToken, Clock, Executor, IntentLog};

/// Сколько ждём след: программы дорисовывают не сразу.
const TRACE_WAIT: Duration = Duration::from_millis(800);

fn refuse(why: &str) -> ActionOutcome {
    ActionOutcome::Failed(FailReason::LaunchFailed {
        detail: why.to_owned(),
    })
}

const fn holds(r: &UiRect, (x, y): (i32, i32)) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

fn area_of(r: &UiRect) -> i64 {
    i64::from(r.right - r.left) * i64::from(r.bottom - r.top)
}

/// Точка листа на экране.
fn on_screen(sheet: &UiRect, p: SheetPoint) -> (i32, i32) {
    let at = |from: i32, to: i32, share: u16| from + (to - from - 1) * i32::from(share) / 1000;
    (
        at(sheet.left, sheet.right, p.x),
        at(sheet.top, sheet.bottom, p.y),
    )
}

/// Начинается ли путь на кнопке, поле или готовом объекте: движение оттуда сдвинуло бы его.
/// Сам лист и его подложка не в счёт, они больше половины листа.
fn starts_on_something(elements: &[UiElement], sheet: &UiRect, start: (i32, i32)) -> bool {
    elements
        .iter()
        .filter(|e| e.role != UiRole::Document)
        .filter_map(|e| e.rect)
        .any(|r| holds(&r, start) && area_of(&r) * 2 < area_of(sheet))
}

fn picture(eyes: &dyn WindowEyes, window: WindowRef, area: UiRect) -> Option<Picture> {
    let (width, luma) = luma_at(&eyes.frame(window)?, area)?;
    Some(Picture { width, luma })
}

/// Путь на экране, область листа и её вид до движения.
type Ready = (Vec<(i32, i32)>, UiRect, Picture);

/// Снимок окна, место между кнопками и лист на нём. Без единой кнопки не понять, где кончается
/// программа и начинается лист.
fn sheet_of(
    eyes: &dyn WindowEyes,
    window: WindowRef,
    taken: &[UiRect],
) -> Option<(WindowFrame, UiRect, Canvas)> {
    if taken.is_empty() {
        return None;
    }
    let (frame, area) = see(eyes, window, taken)?;
    let canvas = look_at(&frame, area)?;
    Some((frame, area, canvas))
}

fn covered(taken: &[UiRect], at: (i32, i32)) -> bool {
    taken.iter().any(|r| !r.is_empty() && holds(r, at))
}

fn prepare(
    eyes: &dyn WindowEyes,
    hands: &dyn UiHands,
    window: WindowRef,
    path: &[SheetPoint],
) -> Result<Ready, ActionOutcome> {
    let elements = hands
        .find(window, &UiQuery::new("", None))
        .map_err(|e| fail(&e))?;
    let taken = controls(&elements);
    let (frame, area, canvas) =
        sheet_of(eyes, window, &taken).ok_or_else(|| refuse("листа не видно"))?;
    let sheet = canvas.sheet;
    let points: Vec<(i32, i32)> = path.iter().map(|p| on_screen(&sheet, *p)).collect();
    if points.iter().any(|p| covered(&taken, *p))
        || starts_on_something(&elements, &sheet, points[0])
    {
        return Err(refuse("там кнопка или готовый объект, мышью не двигаю"));
    }
    let (width, luma) = luma_at(&frame, area).ok_or_else(|| refuse("листа не видно"))?;
    Ok((points, area, Picture { width, luma }))
}

pub(crate) fn run<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    app: Option<&AppId>,
    path: &[SheetPoint],
    cancel: &CancelToken,
) -> ActionOutcome {
    if cancel.is_cancelled() {
        return cancelled_before();
    }
    let (Some(hands), Some(eyes)) = (ex.hands.as_deref(), ex.eyes.as_deref()) else {
        return no_hands();
    };
    let window = match resolve_window(ex, app) {
        Ok(w) => w,
        Err(o) => return o,
    };
    if path.len() < 2 || ex.desktop.foreground().ok().flatten() != Some(window) {
        return refuse("окно не впереди");
    }
    if !ex.capture_allowed(window) {
        return refuse("окно личное или его заголовок не читается");
    }
    let (points, area, before) = match prepare(eyes, hands, window, path) {
        Ok(r) => r,
        Err(o) => return o,
    };
    if cancel.is_cancelled() {
        return cancelled_before();
    }
    if let Err(e) = ex.log.begin(req) {
        return not_logged(&e);
    }
    let outcome = match hands.drag(window, &points, &|| cancel.is_cancelled()) {
        Ok(()) => traced(ex, eyes, window, (area, &points), &before),
        Err(_) if cancel.is_cancelled() => stopped(),
        Err(e) => fail(&e),
    };
    ex.log.finish(req.id, &outcome);
    outcome
}

const fn stopped() -> ActionOutcome {
    ActionOutcome::Cancelled {
        before_start: false,
        observed: None,
    }
}

/// Щелчок по листу в точке экрана: поставить рамку для текста, залить, выбрать пустую фигуру.
/// `None`: мышь не тронута, под точкой документ с курсором, кнопка, надпись или рисунок. Фигура со
/// словами или знаком внутри бывает кнопкой, которую программа нарисовала сама.
pub(crate) fn tap<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    window: WindowRef,
    at: (i32, i32),
    cancel: &CancelToken,
) -> Option<ActionOutcome> {
    let (hands, eyes) = (ex.hands.as_deref()?, ex.eyes.as_deref()?);
    let elements = hands.find(window, &UiQuery::new("", None)).ok()?;
    let in_text = elements.iter().any(|e| {
        matches!(e.role, UiRole::Document | UiRole::Edit) && e.rect.is_some_and(|r| holds(&r, at))
    });
    let taken = controls(&elements);
    if in_text || covered(&taken, at) {
        return None;
    }
    let (frame, area, canvas) = sheet_of(eyes, window, &taken)?;
    // Своё место без роли (панель, значок, ячейка) программа называет «прочим»: на снимке оно бывает
    // ровным, а щелчок там уже не по листу.
    if starts_on_something(&elements, &canvas.sheet, at) || !clear_at(&frame, &canvas, at) {
        return None;
    }
    let (width, luma) = luma_at(&frame, area)?;
    let before = Picture { width, luma };
    if let Err(refusal) = vet_game(ex, window) {
        return Some(refusal);
    }
    if cancel.is_cancelled() || ex.log.begin(req).is_err() {
        return None;
    }
    let outcome = match hands.drag(window, &[at], &|| cancel.is_cancelled()) {
        Ok(()) => answered(ex, eyes, window, area, &before),
        Err(_) if cancel.is_cancelled() => stopped(),
        Err(e) => fail(&e),
    };
    ex.log.finish(req.id, &outcome);
    Some(outcome)
}

/// Дождаться, что лист отозвался на щелчок. Не отозвался: щелчок был, а что вышло, неизвестно.
fn answered<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    eyes: &dyn WindowEyes,
    window: WindowRef,
    area: UiRect,
    before: &Picture,
) -> ActionOutcome {
    let until = ex.clock.now().saturating_add(TRACE_WAIT);
    while ex.clock.now() < until {
        ex.clock.sleep(ex.cfg.poll_every);
        match picture(eyes, window, area) {
            Some(now) if now.differs(before) => {
                return done(&ex.desktop, window, Proof::StateRead);
            }
            None => break,
            Some(_) => {}
        }
    }
    ActionOutcome::Unknown
}

/// Дождаться следа на листе. Ломаная обязана лечь вдоль пути: 24.12 инструментом «Текст» дом из
/// пяти ломаных не оставил ничего, а мелькнувшие рамки сошли за рисунок. Прямой из двух точек тянут
/// и фигуру, и рамку, поэтому от неё хватает любого следа.
fn traced<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    eyes: &dyn WindowEyes,
    window: WindowRef,
    (area, points): (UiRect, &[(i32, i32)]),
    before: &Picture,
) -> ActionOutcome {
    let until = ex.clock.now().saturating_add(TRACE_WAIT);
    let inside = |at: i32, from: i32| usize::try_from(at - from).unwrap_or(0);
    let path: Vec<(usize, usize)> = points
        .iter()
        .map(|(x, y)| (inside(*x, area.left), inside(*y, area.top)))
        .collect();
    let drawn = |now: &Picture| path.len() < 3 || now.follows(before, &path);
    loop {
        ex.clock.sleep(ex.cfg.poll_every);
        match picture(eyes, window, area) {
            Some(now) if now.differs(before) && !now.only_selected(before) && drawn(&now) => {
                return done(&ex.desktop, window, Proof::StateRead);
            }
            None => return ActionOutcome::Unknown,
            Some(now) if ex.clock.now() >= until => {
                return refuse(if !now.differs(before) {
                    "провёл, но на листе ничего не появилось"
                } else if now.only_selected(before) {
                    "выделил область, а не нарисовал: выбран инструмент выделения"
                } else {
                    "провёл, но линия по пути не легла: выбран другой инструмент"
                });
            }
            Some(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use alfred_desktop::{FakeDesktop, FakeUiHands, LaunchScript, UiRole, UiScript, WindowFrame};
    use alfred_domain::{ActionId, ActionKind, Origin, TurnId};

    use super::*;
    use crate::{ExecConfig, ManualClock, MemoryIntentLog};

    const fn rect(left: i32, top: i32, right: i32, bottom: i32) -> UiRect {
        UiRect {
            left,
            top,
            right,
            bottom,
        }
    }

    /// Окно 640×480: сверху кнопки, посреди листа готовый объект. Мышь оставляет след, если
    /// `paints`: полоску в стороне или, когда `along`, линию там, где шла.
    struct Program {
        paints: bool,
        along: bool,
        hands: Arc<FakeUiHands>,
    }

    impl WindowEyes for Program {
        fn frame(&self, _: WindowRef) -> Option<WindowFrame> {
            let path = self.hands.dragged();
            let ink = self.paints && !path.is_empty();
            let line: Vec<usize> = path
                .windows(2)
                .filter(|_| self.along)
                .flat_map(|p| {
                    let ((x, y), (to_x, to_y)) = (p[0], p[1]);
                    let at = move |i| (y + (to_y - y) * i / 500) * 640 + x + (to_x - x) * i / 500;
                    (0..=500).filter_map(move |i| usize::try_from(at(i)).ok())
                })
                .collect();
            let mark = |i: usize| {
                ink && if self.along {
                    line.contains(&i)
                } else {
                    (200..400).contains(&(i % 640)) && (400..404).contains(&(i / 640))
                }
            };
            Some(WindowFrame {
                rect: rect(0, 0, 640, 480),
                width: 640,
                bgrx: (0..640 * 480)
                    .flat_map(|i| if mark(i) { [0; 4] } else { [255; 4] })
                    .collect(),
            })
        }
    }

    fn hands(sheet: UiRole) -> FakeUiHands {
        let hands = FakeUiHands::new();
        for (id, role, r) in [
            (1, UiRole::Button, rect(0, 0, 640, 60)),
            (2, sheet, rect(0, 60, 640, 480)),
            (3, UiRole::Other, rect(300, 200, 360, 260)),
        ] {
            let mut e = UiElement::new(vec![id].into_boxed_slice(), "x", role, true);
            e.rect = Some(r);
            hands.add(e, UiScript::Done);
        }
        hands.allow_drag();
        hands
    }

    type Table = Executor<FakeDesktop, ManualClock, MemoryIntentLog>;

    fn table(app: &str, paints: bool, sheet: UiRole) -> (Table, Arc<FakeUiHands>, WindowRef) {
        let id = AppId::new(app).unwrap_or_else(|| unreachable!());
        let desk = FakeDesktop::new();
        desk.install(id.clone(), LaunchScript::OpensWindowAfter { polls: 1 });
        let win = desk.add_window(id);
        desk.set_foreground(win);
        desk.set_title(win, "Лист");
        let hands = Arc::new(hands(sheet));
        let program = Program {
            paints,
            along: false,
            hands: Arc::clone(&hands),
        };
        let ex = Executor::new(
            desk,
            ManualClock::new(),
            MemoryIntentLog::new(),
            ExecConfig::default(),
        )
        .with_hands(Arc::<FakeUiHands>::clone(&hands))
        .with_eyes(Arc::new(program));
        (ex, hands, win)
    }

    fn request(kind: ActionKind) -> ActionRequest {
        ActionRequest {
            id: ActionId::new(1),
            turn: TurnId::new(1),
            kind,
            origin: Origin::Model {
                foreign_seen: false,
            },
        }
    }

    fn go(app: &str, paints: bool, from: (u16, u16)) -> (ActionOutcome, Vec<(i32, i32)>) {
        let (ex, hands, _) = table(app, paints, UiRole::Document);
        let kind = ActionKind::Drag {
            app: None,
            path: [
                SheetPoint {
                    x: from.0,
                    y: from.1,
                },
                SheetPoint { x: 1000, y: 1000 },
            ]
            .into(),
        };
        let out = ex.execute(&request(kind), &CancelToken::new());
        (out, hands.dragged())
    }

    /// Рамка для текста и заливка ждут щелчка по листу. В документе с курсором, по кнопке и по
    /// ячейке или фигуре, которую программа назвала сама, мышь не щёлкает, а щелчок без ответа не выдаётся за дело.
    #[test]
    fn a_click_lands_only_on_the_sheet_of_a_drawing_program() {
        let click = |sheet, paints, at| {
            let (ex, hands, window) = table("krita", paints, sheet);
            let req = request(ActionKind::ClickPoint { x: 500, y: 500 });
            let out = tap(&ex, &req, window, at, &CancelToken::new());
            (out, hands.dragged())
        };
        let (out, path) = click(UiRole::Other, true, (100, 300));
        assert!(
            out.as_ref().is_some_and(ActionOutcome::is_success),
            "{out:?}"
        );
        assert_eq!(path, [(100, 300)]);
        let (out, _) = click(UiRole::Other, false, (100, 300));
        assert_eq!(out, Some(ActionOutcome::Unknown));
        for (sheet, at) in [
            (UiRole::Document, (100, 300)),
            (UiRole::Other, (100, 30)),
            (UiRole::Other, (330, 230)),
        ] {
            let (out, path) = click(sheet, true, at);
            assert!(out.is_none() && path.is_empty(), "{sheet:?}: {out:?}");
        }
    }

    #[test]
    fn mouse_goes_only_over_the_sheet_and_done_means_a_trace() {
        let (out, path) = go("krita", true, (0, 0));
        assert!(out.is_success(), "{out:?}");
        assert!(
            path.iter().all(|p| holds(&rect(0, 60, 640, 480), *p)),
            "{path:?}"
        );
        // Мышь прошла, а на листе пусто: это не «готово».
        let (out, path) = go("krita", false, (0, 0));
        assert!(!out.is_success() && !path.is_empty(), "{out:?}");
        // Готовый объект мышью не двигается, в личной программе мышь не водится.
        for (app, from) in [("krita", (510, 380)), ("telegram", (0, 0))] {
            let (out, path) = go(app, true, from);
            assert!(!out.is_success() && path.is_empty(), "{app}: {out:?}");
        }
    }

    /// Ломаная это линия по пути мыши. Рамка текста в стороне от него рисунком не считается.
    #[test]
    fn a_broken_line_has_to_lie_along_the_way_of_the_mouse() {
        for along in [true, false] {
            let (ex, hands, _) = table("krita", true, UiRole::Document);
            let ex = ex.with_eyes(Arc::new(Program {
                paints: true,
                along,
                hands,
            }));
            let path = [(100, 800), (250, 600), (400, 800)].map(|(x, y)| SheetPoint { x, y });
            let kind = ActionKind::Drag {
                app: None,
                path: path.into(),
            };
            let out = ex.execute(&request(kind), &CancelToken::new());
            assert_eq!(out.is_success(), along, "{out:?}");
        }
    }
}
