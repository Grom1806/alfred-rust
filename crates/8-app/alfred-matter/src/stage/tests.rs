use super::*;
use crate::cloud::{Halt, Mask, PAPER, flag, page, sculpt};
use crate::scene::{figure_from_json, ready_figures};

const SCREEN: [f32; 2] = [1600.0, 900.0];

fn run(stage: &mut Stage, seconds: f32) {
    for _ in 0..(seconds * 60.0) as usize {
        stage.advance(1.0 / 60.0);
    }
}

fn open_page(stage: &mut Stage) {
    let window = Rect {
        x: 600.0,
        y: 200.0,
        w: 380.0,
        h: 240.0,
    };
    let dots = page(2000, [380.0, 240.0], 20.0, &Mask::default());
    let task = stage.plan(dots, Form::Page { window }, Manner::default());
    stage.begin(task.run());
}

#[test]
fn a_standing_page_asks_for_no_frames() {
    let mut stage = Stage::new(2000, SCREEN, 1.0);
    assert!(!stage.alive() && stage.is_empty());

    open_page(&mut stage);
    assert!(stage.alive() && !stage.page_is_whole());
    run(&mut stage, 4.0);
    assert!(stage.page_is_whole() && !stage.is_empty());
    assert!(!stage.alive(), "окно стоит, а кадры всё идут");

    // Указатель вдали не мешает, рядом будит, потом всё снова стихает.
    stage.point([20.0, 880.0]);
    stage.point([60.0, 850.0]);
    assert!(!stage.alive());
    stage.point([640.0, 300.0]);
    stage.point([700.0, 320.0]);
    assert!(stage.alive());
    run(&mut stage, 3.0);
    assert!(!stage.alive());
}

#[test]
fn leaving_empties_the_screen() {
    let mut stage = Stage::new(2000, SCREEN, 1.0);
    open_page(&mut stage);
    run(&mut stage, 4.0);
    let task = stage.plan(waiting(2000), Stage::away(SCREEN), Manner::default());
    stage.begin(task.run());
    assert!(stage.sheets()[0].is_some_and(|sheet| sheet.leaving));
    run(&mut stage, 3.0);
    assert!(stage.is_empty() && !stage.alive());
    assert!(stage.sheets().iter().all(Option::is_none));
}

#[test]
fn a_page_that_never_closed_leaves_as_dots() {
    let mut stage = Stage::new(2000, SCREEN, 1.0);
    open_page(&mut stage);
    run(&mut stage, 1.0);
    let task = stage.plan(waiting(2000), Stage::away(SCREEN), Manner::default());
    stage.begin(task.run());
    run(&mut stage, 0.1);
    // Сплошным такой лист только мелькнул бы, а его точки обязаны остаться видны.
    assert!(stage.sheets().iter().all(Option::is_none));
    assert!(stage.frame().melt[0] > 0.5);
}

#[test]
fn new_words_grow_the_same_page() {
    let mut stage = Stage::new(2000, SCREEN, 1.0);
    open_page(&mut stage);
    run(&mut stage, 4.0);

    // Лист 380×240 дорастает вверх до 380×300; буквы есть только в новой нижней полосе.
    let (size, window) = (
        [380, 300],
        Rect {
            x: 600.0,
            y: 140.0,
            w: 380.0,
            h: 300.0,
        },
    );
    let ink = |i: usize| {
        if i / size[0] > 250 {
            [9, 28, 24, 255]
        } else {
            [0; 4]
        }
    };
    let mask = Mask {
        size,
        scale: 1.0,
        pixels: (0..size[0] * size[1]).map(ink).collect(),
    };
    let to = |count| page(count, [380.0, 300.0], 20.0, &mask);
    stage.begin(stage.stood().written(window, to, |_, y| y > 240.0));
    stage.advance(1.0 / 60.0);
    let [gone, sheet] = *stage.sheets();
    let sheet = sheet.unwrap();
    assert!(gone.is_none() && sheet.written && stage.frame().melt[0] < 0.5);
    assert!(sheet.window.h < 250.0 && (sheet.full_height() - 300.0).abs() < 0.1);

    // Летят только буквы, по порядку чтения; остальные точки уже на местах.
    let (flying, still): (Vec<&Dot>, Vec<&Dot>) =
        stage.dots().iter().partition(|dot: &&Dot| dot.order >= 0.0);
    assert!(!flying.is_empty() && still.len() > 1000);
    assert!(
        flying
            .iter()
            .all(|dot| dot.flags & flag::LETTER != 0 && dot.order <= 1.0)
    );

    run(&mut stage, 3.0);
    assert_eq!(stage.sheets()[1].map(|sheet| sheet.window), Some(window));
    assert!(stage.page_is_whole() && !stage.alive());
}

#[test]
fn words_come_and_go_while_the_figure_stands() {
    const TOTAL: usize = 6000;
    let figure = Arc::clone(&ready_figures().unwrap()["человечек"]);
    let made = sculpt(&figure, TOTAL, 4000, 11, &Halt::default()).unwrap();
    let mut stage = Stage::new(TOTAL, SCREEN, 1.0);
    let form = Form::figure(figure, made.size, [500.0, 860.0], 1.6);
    let task = stage.plan(made.dots, form, Manner::default());
    stage.begin(task.run());
    run(&mut stage, 5.0);
    let his = |stage: &Stage| -> Vec<Dot> {
        let dots = stage.dots().iter();
        let own = dots.filter(|dot| dot.flags & flag::MUTE == 0 && dot.part != PAPER);
        own.map(|dot| Dot { order: 0.0, ..*dot }).collect()
    };
    let (stood, places) = (his(&stage), stage.settings()[1].places);
    let papers = |stage: &Stage| stage.dots().iter().filter(|dot| dot.part == PAPER).count();
    assert!((3850..=4000).contains(&stood.len()), "{}", stood.len());
    assert_eq!(papers(&stage), 0);

    let window = Rect {
        x: 900.0,
        y: 300.0,
        w: 380.0,
        h: 240.0,
    };
    let sheet = |count| page(count, [380.0, 240.0], 20.0, &Mask::default());
    stage.begin(stage.stood().handed(window, Manner::default(), sheet));
    stage.advance(1.0 / 60.0);
    // Он не собирается заново и не вздрагивает: летят только точки листа.
    assert!(
        stage
            .dots()
            .iter()
            .all(|dot| (dot.part == PAPER) == (dot.order >= 0.0))
    );
    for (was, is) in places.iter().zip(&stage.settings()[1].places).take(28) {
        let ([ax, ay, _], [bx, by, _]) = (was.point([0.0; 3]), is.point([0.0; 3]));
        assert!((ax - bx).hypot(ay - by) < 1.0, "{ax} {ay} и {bx} {by}");
    }
    run(&mut stage, 4.0);
    assert!(stage.page_is_whole() && stage.form().sheet() == Some(window));
    let free = TOTAL - stood.len();
    assert_eq!((his(&stage) == stood, papers(&stage)), (true, free));

    stage.begin(stage.stood().folded(Manner::default()));
    run(&mut stage, 4.0);
    assert!(stage.form().sheet().is_none() && stage.sheets()[1].is_none());
    assert_eq!((his(&stage) == stood, papers(&stage)), (true, 0));
}

#[test]
fn the_frame_has_no_gaps_for_the_shader() {
    assert_eq!(size_of::<Frame>(), 55 * 16);
    assert_eq!(size_of::<Dot>(), 28);
}

/// Картина из двух вещей на своём месте и сцена, на которой пришла первая.
fn started(total: usize) -> (Stage, Arc<Figure>) {
    let figure = Arc::new(
        figure_from_json(
            r#"{"parts":[
                {"id":"стол","solids":[{"box":[120,8,60],"at":[0,40,0]}]},
                {"id":"шар","at":[0,70,0],"solids":[{"ball":26}]}]}"#,
        )
        .unwrap(),
    );
    let mut stage = Stage::new(total, SCREEN, 1.0);
    let ready = stage
        .stood()
        .first(
            &growth(&figure, vec![0], vec![]),
            place(),
            GLIDES,
            &Halt::default(),
        )
        .unwrap();
    stage.begin(ready);
    run(&mut stage, 3.0);
    (stage, figure)
}

const GLIDES: Manner = Manner {
    spread: 0.4,
    ..Manner::HUG
};
const HOME: View = View {
    foot: [800.0, 700.0],
    grow: 2.0,
    yaw: -16.0,
};

fn place() -> Form {
    let taken = Rect {
        x: 500.0,
        y: 200.0,
        w: 600.0,
        h: 500.0,
    };
    Form::show(taken, HOME)
}

fn growth(figure: &Arc<Figure>, come: Vec<usize>, gone: Vec<usize>) -> Growth {
    Growth {
        from: 0,
        figure: Arc::clone(figure),
        come,
        gone,
        big: None,
        step: 3.0,
        view: HOME,
    }
}

fn shown(stage: &Stage, part: u8) -> usize {
    let dots = stage.dots().iter();
    dots.filter(|dot| dot.part == part && dot.flags & flag::MUTE == 0)
        .count()
}

#[test]
fn a_picture_grows_part_by_part_and_nothing_else_moves() {
    let (mut stage, figure) = started(20_000);
    let table = shown(&stage, 0);
    assert!(table > 300 && shown(&stage, 1) == 0, "{table}");
    let before = Arc::clone(stage.dots());

    let go_on = Halt::default();
    let ball = growth(&figure, vec![1], vec![]);
    stage.begin(stage.stood().grown(&ball, &go_on).unwrap());
    assert!(shown(&stage, 1) > 300 && shown(&stage, 0) == table);
    // Точки стола стоят на своих местах и ждать очереди не будут.
    let kept = before.iter().zip(&**stage.dots());
    let mut kept = kept.filter(|(was, _)| was.part == 0 && was.flags & flag::MUTE == 0);
    assert!(kept.all(
        |(was, now)| was.pos.map(f32::to_bits) == now.pos.map(f32::to_bits) && now.order < -100.0
    ));
    run(&mut stage, 3.0);
    assert!(!stage.is_pouring() && !stage.alive());

    // Прояснение: точек больше, но каждая на своей части; ни одна не потерялась.
    let clear = stage.stood().refined(&figure, HOME, 15_000, &go_on);
    stage.begin(clear.unwrap());
    let [table_now, ball] = [shown(&stage, 0), shown(&stage, 1)];
    assert!(table_now > table && (14_000..=15_000).contains(&(table_now + ball)));
    assert_eq!(stage.dots().len(), 20_000);
    run(&mut stage, 3.0);

    // Шар ушёл, стол остался.
    let no_ball = growth(&figure, vec![], vec![1]);
    stage.begin(stage.stood().grown(&no_ball, &go_on).unwrap());
    assert_eq!([shown(&stage, 0), shown(&stage, 1)], [table_now, 0]);
}

#[test]
fn a_picture_glides_to_its_new_place_and_then_rests() {
    let (mut stage, _) = started(6_000);
    assert!(!stage.alive());
    let there = View {
        foot: [600.0, 650.0],
        ..HOME
    };
    stage.look_at(there, [0.0; 2]);
    stage.dim(|part| if part == 0 { 1.0 } else { 0.0 });
    run(&mut stage, 0.1);
    let now = stage.form().guest().unwrap().view.foot;
    assert!(now[0] < 800.0 && now[0] > 600.0 && stage.alive(), "{now:?}");
    run(&mut stage, 4.0);
    let now = stage.form().guest().unwrap().view.foot;
    assert!((now[0] - 600.0).abs() < 1.0 && !stage.alive(), "{now:?}");
    assert!(stage.dims()[1][0] > 0.95);
}
