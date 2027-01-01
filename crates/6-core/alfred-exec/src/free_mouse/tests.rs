use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use alfred_desktop::{
    FakeDesktop, FakeUiHands, LaunchScript, Patterns, UiElement, UiRole, UiScript,
};
use alfred_domain::{ActionId, ActionKind, AppId, Origin, Target, TurnId};

use super::*;
use crate::{ExecConfig, ManualClock, MemoryIntentLog};

/// Программа без единого имени: холст 640×480, на нём значок (крест) в точке 200,100. Мышь меняет
/// окно, если `answers`; `shift`: место уехало, пока думал мозг.
struct Canvas {
    hands: Arc<FakeUiHands>,
    answers: bool,
    shift: AtomicUsize,
}

impl WindowEyes for Canvas {
    fn picture(&self, _: &WindowFrame) -> Option<Vec<u8>> {
        Some(vec![1, 2, 3])
    }

    fn frame(&self, _: WindowRef) -> Option<WindowFrame> {
        let icon = 200 + self.shift.load(Ordering::Relaxed);
        let done = self.answers && !self.hands.moused().is_empty();
        let ink = |i: usize| {
            let (x, y) = (i % 640, i / 640);
            let cross = x.abs_diff(icon) < 3 && y.abs_diff(100) < 9
                || y.abs_diff(100) < 3 && x.abs_diff(icon) < 9;
            cross || done && (300..340).contains(&x) && (300..340).contains(&y)
        };
        Some(WindowFrame {
            rect: UiRect {
                left: 0,
                top: 0,
                right: 640,
                bottom: 480,
            },
            width: 640,
            bgrx: (0..640 * 480)
                .flat_map(|i| if ink(i) { [30; 4] } else { [240; 4] })
                .collect(),
        })
    }
}

type Table = Executor<FakeDesktop, ManualClock, MemoryIntentLog>;

fn table(app: &str, answers: bool) -> (Table, Arc<FakeUiHands>, Arc<Canvas>) {
    let desk = FakeDesktop::new();
    let id = AppId::new(app).unwrap_or_else(|| unreachable!());
    desk.install(id.clone(), LaunchScript::OpensWindowAfter { polls: 1 });
    let win = desk.add_window(id);
    desk.set_foreground(win);
    desk.set_title(win, "Рисунок");
    let hands = Arc::new(FakeUiHands::new());
    hands.allow_drag();
    let canvas = Arc::new(Canvas {
        hands: Arc::clone(&hands),
        answers,
        shift: AtomicUsize::new(0),
    });
    let ex = Executor::new(
        desk,
        ManualClock::new(),
        MemoryIntentLog::new(),
        ExecConfig::default(),
    )
    .with_hands(Arc::<FakeUiHands>::clone(&hands))
    .with_eyes(Arc::<Canvas>::clone(&canvas));
    (ex, hands, canvas)
}

fn mouse(act: MouseDo, path: &[(u16, u16)], what: &str) -> ActionKind {
    ActionKind::Mouse {
        act: Box::new(MouseAct {
            act,
            held: Held::default(),
            path: path.iter().map(|&(x, y)| SheetPoint { x, y }).collect(),
            mark: None,
            what: Target::new(what),
        }),
    }
}

fn go(ex: &Table, kind: ActionKind) -> ActionOutcome {
    let req = ActionRequest {
        id: ActionId::new(2),
        turn: TurnId::new(2),
        kind,
        origin: Origin::Model {
            foreign_seen: false,
        },
    };
    ex.execute(&req, &CancelToken::new())
}

/// Мозг увидел снимок: дальше он называет точки по нему.
fn seen(ex: &Table) {
    assert!(go(ex, ActionKind::LookImage).is_success());
    ex.end_looks();
    assert!(ex.take_shot_jpeg().is_some());
}

/// Значок без имени (312, 208 из тысячи это 200, 100), холст, фигура, правая кнопка: прежний
/// `click x y` тут отказывал всегда.
#[test]
fn it_works_where_the_program_names_nothing() {
    for (act, path) in [
        (MouseDo::Click, &[(313, 209)][..]),
        (MouseDo::Double, &[(313, 209)]),
        (MouseDo::Right, &[(700, 700)]),
        (MouseDo::Drag, &[(100, 100), (500, 500), (900, 200)]),
        (MouseDo::Hover, &[(313, 209)]),
        (MouseDo::Wheel(-3), &[(500, 500)]),
    ] {
        let (ex, hands, _) = table("krita", true);
        seen(&ex);
        assert!(!go(&ex, ActionKind::ClickPoint { x: 313, y: 209 }).is_success());
        let out = go(&ex, mouse(act, path, "значок заливки"));
        assert!(out.is_success(), "{act:?}: {out:?}");
        let done = hands.moused();
        assert_eq!(done.len(), 1, "{act:?}");
        assert_eq!((done[0].0, done[0].2.len()), (act, path.len()));
    }
    let (ex, hands, _) = table("krita", true);
    seen(&ex);
    go(&ex, mouse(MouseDo::Click, &[(313, 209)], "значок"));
    assert_eq!(hands.moused()[0].2, [(200, 100)]);
}

/// Окно не отозвалось. Щелчок по уже выбранной клетке это не ошибка: дело идёт дальше, но доказанным
/// шаг не считается. Протяжка и правая без следа: итог неясен. Колесу говорится, что край.
#[test]
fn a_silent_window_is_told_as_it_is() {
    let (ex, hands, _) = table("krita", false);
    seen(&ex);
    let out = go(&ex, mouse(MouseDo::Click, &[(313, 209)], "клетка"));
    assert!(matches!(&out, ActionOutcome::Done { evidence }
        if evidence.proof == Proof::Dispatched));
    for act in [MouseDo::Drag, MouseDo::Right, MouseDo::Double] {
        let out = go(&ex, mouse(act, &[(313, 209), (500, 500)], "значок"));
        assert_eq!(out, ActionOutcome::Unknown, "{act:?}");
    }
    assert_eq!(hands.moused().len(), 4);
    let out = go(&ex, mouse(MouseDo::Wheel(3), &[(500, 500)], ""));
    assert_eq!(out, refuse(NOT_MOVED));
}

/// Без снимка, в чужом окне, в личной программе и там, где место уже другое, мышь стоит.
#[test]
fn it_never_works_blind_or_in_a_foreign_window() {
    let click = || mouse(MouseDo::Click, &[(313, 209)], "значок");
    let (ex, hands, _) = table("krita", true);
    assert_eq!(go(&ex, click()), refuse(NO_PICTURE));
    seen(&ex);
    let word = AppId::new("word").unwrap_or_else(|| unreachable!());
    let other = ex.desktop.add_window(word);
    ex.desktop.set_title(other, "Другое");
    ex.desktop.set_foreground(other);
    assert!(!go(&ex, click()).is_success());
    assert_eq!(hands.moused().len(), 0);
    let (ex, hands, canvas) = table("krita", true);
    seen(&ex);
    canvas.shift.store(60, Ordering::Relaxed);
    assert_eq!(go(&ex, click()), refuse(CHANGED));
    assert_eq!(hands.moused().len(), 0);
    let (ex, hands, _) = table("telegram", true);
    assert!(!go(&ex, ActionKind::LookImage).is_success());
    assert!(!go(&ex, click()).is_success());
    assert_eq!(hands.moused().len(), 0);
}

/// «Разрешить» на снимке это не «Разрешить всегда»: навсегда мозг называет целиком.
#[test]
fn a_button_that_allows_forever_is_named_whole() {
    for (said, pressed) in [("Разрешить", 0), ("Разрешить всегда", 1)] {
        let (ex, hands, _) = table("krita", true);
        let mut b = UiElement::new(vec![1, 1].into(), "Разрешить всегда", UiRole::Button, true);
        b.rect = Some(around((200, 100), 16));
        b.patterns = Patterns::INVOKE;
        hands.add(b, UiScript::Done);
        seen(&ex);
        go(&ex, mouse(MouseDo::Click, &[(313, 209)], said));
        let did = (hands.invoked().len(), hands.moused().len());
        assert_eq!(did, (pressed, 0), "{said}");
    }
}

/// Имя под точкой опаснее слов мозга: отказ. Кнопку, которую программа назвала, она нажимает сама,
/// мышь хозяина стоит.
#[test]
fn names_under_the_point_still_count() {
    for (name, pressed, moused) in [("Заливка", 1, 0), ("Удалить всё", 0, 0)] {
        let (ex, hands, _) = table("krita", true);
        let mut b = UiElement::new(vec![1, 1].into(), name, UiRole::Button, true);
        b.rect = Some(around((200, 100), 16));
        b.patterns = Patterns::INVOKE;
        hands.add(b, UiScript::Done);
        seen(&ex);
        go(&ex, mouse(MouseDo::Click, &[(313, 209)], "значок"));
        assert_eq!(
            (hands.invoked().len(), hands.moused().len()),
            (pressed, moused),
            "{name}"
        );
    }
}

/// Правая кнопка и наведение у названного программой: снимок для этого не нужен.
#[test]
fn a_named_place_needs_no_picture() {
    let (ex, hands, _) = table("krita", true);
    let mut row = UiElement::new(vec![1, 7].into(), "Слой 2", UiRole::ListItem, true);
    row.rect = Some(around((200, 100), 12));
    hands.add(row, UiScript::Done);
    assert!(go(&ex, mouse(MouseDo::Right, &[], "Слой 2")).is_success());
    assert_eq!(hands.moused()[0].0, MouseDo::Right);
    assert_eq!(hands.moused()[0].2, [(200, 100)]);
    let out = go(&ex, mouse(MouseDo::Right, &[], "Фон"));
    assert_eq!(out, ActionOutcome::Failed(FailReason::NotFound));
    assert_eq!(hands.moused().len(), 1);
}

/// Подсветка и выделение цвет меняют, а форму нет; пустое место и значок не путаются.
#[test]
fn a_place_is_known_by_its_shape() {
    let icon: Vec<f32> = (0..400)
        .map(|i| if i % 20 < 5 { 30.0 } else { 240.0 })
        .collect();
    let lit: Vec<f32> = icon.iter().map(|v| v * 0.5 + 60.0).collect();
    let inverted: Vec<f32> = icon.iter().map(|v| 255.0 - v).collect();
    let moved: Vec<f32> = (0..400)
        .map(|i| if (i / 20) % 4 == 0 { 30.0 } else { 240.0 })
        .collect();
    let flat = vec![240.0; 400];
    assert!(alike(&icon, &lit) && alike(&icon, &inverted) && alike(&flat, &vec![90.0; 400]));
    assert!(!alike(&icon, &moved) && !alike(&icon, &flat) && !alike(&icon, &icon[..100]));
}

/// На вопрос программы мышь не отвечает и протяжкой, которая с кнопки не ушла: это тот же щелчок.
#[test]
fn a_drag_within_a_button_is_a_click() {
    for path in [&[(313, 209)][..], &[(300, 209), (330, 209)]] {
        let (ex, hands, _) = table("krita", true);
        let texts = [
            (1, "Удалить файл «отчёт»?", UiRole::Text, 50),
            (2, "Не сохранять", UiRole::Button, 100),
        ];
        for (id, name, role, y) in texts {
            let mut e = UiElement::new(vec![1, id].into(), name, role, true);
            e.rect = Some(around((200, y), 16));
            e.patterns = if role == UiRole::Button {
                Patterns::INVOKE
            } else {
                Patterns::NONE
            };
            hands.add(e, UiScript::Done);
        }
        seen(&ex);
        let act = if path.len() > 1 {
            MouseDo::Drag
        } else {
            MouseDo::Click
        };
        assert!(!go(&ex, mouse(act, path, "кнопка")).is_success(), "{act:?}");
        assert_eq!((hands.invoked().len(), hands.moused().len()), (0, 0));
    }
}
