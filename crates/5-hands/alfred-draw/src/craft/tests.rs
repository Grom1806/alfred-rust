#![allow(clippy::expect_used)]

use std::time::Duration;

use super::desk::plain;
use super::fake::{Fake, SHEET};
use super::{Craft, Effect, Picture, Toolbox, study};

const SCENE: &str = "\
light left
layer небо
band 0 0 1000 320 #3a6ea8 #f6c48a 8
oval 760 190 45 45 #fff0b8
layer земля
blob #6a7f9a -20,330 120,230 260,290 420,190 600,300 780,220 1020,330
rect 0 320 1000 240 #4c7a4a
poly #b9a27a 430,560 480,322 510,322 640,560
thing дом 120 240 220 200 wall=#d9b48a roof=#8a3b2e glass=#fbe28a
rect 100 400 800 600 wall
poly roof 20,420 500,0 980,420
rect 420 640 160 360 roof
rect 180 520 170 170 glass
rect 650 520 170 170 glass
end
thing ель 700 200 130 260 main=#1f4a2c trunk=#5a3a22
rect 430 800 140 200 trunk
poly main 500,0 950,820 50,820
end
again ель 850 270 100 200 flip main=#2c5f38
curve #ffffff 4 60,60 90,48 120,60 150,48 180,60
";

const TOOLS: &[&str] = &[
    "прямая",
    "ведро",
    "короб",
    "круг",
    "грифель",
    "треуг",
    "лупа",
];

fn learned(fake: &mut Fake) -> Toolbox {
    let mut known = Toolbox::new("1");
    let lesson = study(fake, SHEET, &mut known, Duration::from_mins(1)).expect("опыты");
    assert_eq!(lesson.cut, Some("инструмент сдвинул лист"));
    known
}

/// Куда сложить картинки, чтобы посмотреть глазами.
fn show(name: &str, fake: &Fake) {
    if let Some(dir) = std::env::var_os("ALFRED_DRAW_LOOK") {
        let path = std::path::Path::new(&dir).join(name);
        std::fs::write(path, fake.sheet.png().expect("png")).expect("запись");
    }
}

/// Инструменты узнаются по следу, а не по подписям; вредный второй раз не берётся.
#[test]
fn tools_are_learned_by_what_they_do() {
    let mut fake = Fake::new(TOOLS);
    let mut known = learned(&mut fake);
    let effect = |n: &str| known.tools.iter().find(|t| *t.name == *n).map(|t| t.effect);
    assert_eq!(effect("грифель"), Some(Effect::Free));
    assert_eq!(effect("прямая"), Some(Effect::Line));
    assert_eq!(effect("короб"), Some(Effect::Rect));
    assert_eq!(effect("круг"), Some(Effect::Oval));
    assert_eq!(effect("треуг"), Some(Effect::Ready));
    assert_eq!(effect("ведро"), Some(Effect::Fill));
    assert_eq!(effect("лупа"), Some(Effect::Harmful));
    assert!(fake.sheet.px.iter().all(|c| *c == crate::dabs::WHITE));

    // Новый лист: вредного больше не трогаем, остаётся измерить кисти.
    let mut again = Fake::new(TOOLS);
    let lesson = study(&mut again, SHEET, &mut known, Duration::from_mins(1)).expect("опыты");
    assert_eq!((lesson.tried, lesson.cut), (0, None));
    assert!(!again.taken.iter().any(|t| **t == *"лупа"));
    assert!(
        known.complete && known.widths.len() >= 5,
        "{:?}",
        known.widths
    );
}

/// Вернулся хозяин: опыты стоят, а исправный инструмент вредным не записан.
#[test]
fn the_owner_coming_back_is_not_blamed_on_the_tool() {
    for tool in TOOLS {
        let mut fake = Fake::new(TOOLS);
        fake.owner_at = Some(tool);
        let mut known = Toolbox::new("1");
        let done = study(&mut fake, SHEET, &mut known, Duration::from_mins(1));
        assert_eq!(done, Err(crate::Stop::Owner), "{tool}");
        assert!(!known.tools.iter().any(|t| t.effect == Effect::Harmful));
        assert_eq!(fake.taken.last().map(|t| &**t), Some(*tool));
    }
}

/// С опытом рисунок тот же, что и одной кистью, а движений в разы меньше.
#[test]
fn learned_tools_draw_the_same_picture_with_far_fewer_moves() {
    let scene = Picture::parse(SCENE).expect("сцена");
    assert_eq!(scene.skipped, 0);
    let mut fake = Fake::new(TOOLS);
    let mut known = learned(&mut fake);
    let mut fake = Fake::new(TOOLS);
    study(&mut fake, SHEET, &mut known, Duration::from_mins(1)).expect("кисти");
    let skilled = Craft::new(&mut fake, &mut known, None, SHEET)
        .expect("лист")
        .draw(&scene)
        .expect("рисунок");
    show("skilled.png", &fake);

    let mut bare = known.clone();
    bare.tools.retain(|t| t.effect == Effect::Free);
    let mut plain = Fake::new(TOOLS);
    let brush_only = Craft::new(&mut plain, &mut bare, None, SHEET)
        .expect("лист")
        .draw(&scene)
        .expect("рисунок");
    show("plain.png", &plain);

    let same = crate::canvas::score(&plain.sheet, &fake.sheet);
    assert!(same > 97.0, "{same}");
    assert_eq!(skilled.leaks, 0);
    assert!(skilled.fills >= 8);
    assert!(
        (skilled.strokes + skilled.fills + skilled.shapes) * 3 < brush_only.strokes,
        "{skilled:?} {brush_only:?}"
    );
}

/// Просьба хозяина: ни один инструмент не пробуется, кисть и заливка берутся по подписи, а рисунок
/// выходит тот же. Подпись обманула: заливку скоро бросают, и остаётся кисть.
#[test]
fn a_request_is_drawn_without_any_trial() {
    let scene = Picture::parse(
        "rect 60 60 300 120 #336699\noval 640 160 90 60 #b9a27a\n\
         poly #8a3b2e 60,440 200,300 340,440\nrect 500 340 180 100 #4c7a4a\n",
    )
    .expect("сцена");
    let draw = |tools: &[&'static str]| {
        let mut fake = Fake::new(tools);
        let mut known = Toolbox::new("1");
        plain(&mut fake, SHEET, &mut known, Some("грифель")).expect("кисти");
        assert!(fake.taken.iter().all(|t| **t == *"грифель"));
        assert!(fake.sheet.px.iter().all(|c| *c == crate::dabs::WHITE));
        let done = Craft::new(&mut fake, &mut known, None, SHEET)
            .expect("лист")
            .draw(&scene)
            .expect("рисунок");
        (fake.sheet, done)
    };
    let (sheet, brush) = draw(&["грифель", "лупа"]);
    let (filled, done) = draw(&["грифель", "залить цветом", "лупа"]);
    assert!(crate::canvas::score(&sheet, &filled) > 97.0);
    assert!(
        (done.strokes + done.fills) * 2 < brush.strokes,
        "{done:?} {brush:?}"
    );
    let (tricked, done) = draw(&["грифель", "fill", "лупа"]);
    assert!(crate::canvas::score(&sheet, &tricked) > 97.0);
    assert_eq!((done.leaks, done.fills), (3, 6));
}

/// Заливка выпала из руки и поставила точку кистью: это видно, и кусок всё равно залит.
#[test]
fn a_fill_that_slipped_is_noticed_and_done_again() {
    let scene = Picture::parse("rect 100 100 400 300 #336699\n").expect("сцена");
    let mut known = learned(&mut Fake::new(TOOLS));
    let mut fake = Fake::new(TOOLS);
    study(&mut fake, SHEET, &mut known, Duration::from_mins(1)).expect("кисти");
    fake.slips = 1;
    let done = Craft::new(&mut fake, &mut known, None, SHEET)
        .expect("лист")
        .draw(&scene)
        .expect("рисунок");
    let blue = crate::Rgb(0x33, 0x66, 0x99);
    assert_eq!((done.fills, done.leaks), (2, 0));
    assert!((120..480).all(|x| (120..380).all(|y| fake.sheet.at(x, y) == blue)));
}

/// Правка ложится поверх, старое второй раз не рисуется, а вещи из него можно звать по имени.
#[test]
fn a_fix_paints_only_what_is_new() {
    let mut fix = Picture::parse_over(SCENE, "again ель 40 380 90 170\nrect 0 0 50 50 #123456")
        .expect("правка");
    assert_eq!(fix.objects.len(), 3);
    fix.use_only(&[crate::Rgb(0, 0, 0), crate::Rgb(250, 250, 250)]);
    assert_eq!(fix.objects[2].color, crate::Rgb(0, 0, 0));
    assert!(Picture::parse_over(SCENE, "ok").is_none());
}

/// Посмотреть глазами, как ляжет сцена из файла: `ALFRED_DRAW_SCENE=сцена.txt ALFRED_DRAW_LOOK=папка`.
#[test]
#[ignore = "только по просьбе: рисует сцену из файла"]
#[allow(clippy::print_stdout)]
fn draws_a_scene_from_a_file() {
    let path = std::env::var_os("ALFRED_DRAW_SCENE").expect("файл сцены");
    let mut scene =
        Picture::parse(&std::fs::read_to_string(path).expect("сцена")).expect("рисунок");
    scene.limit_colors(crate::dabs::COLORS);
    let mut known = learned(&mut Fake::new(TOOLS));
    let mut fake = Fake::new(TOOLS);
    study(&mut fake, SHEET, &mut known, Duration::from_mins(1)).expect("кисти");
    let done = Craft::new(&mut fake, &mut known, None, SHEET)
        .expect("лист")
        .draw(&scene)
        .expect("рисунок");
    println!(
        "объектов {}, непонятых строк {}, цветов {}: {done:?}",
        scene.objects.len(),
        scene.skipped,
        scene.colors().len()
    );
    show("scene.png", &fake);
}
