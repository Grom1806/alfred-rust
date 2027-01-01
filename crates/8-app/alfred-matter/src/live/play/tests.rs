use std::convert::Infallible;

use super::*;
use crate::cloud::{Halt, PAPER, flag};
use crate::form::Rect;
use crate::live::deed::{Act, Work};
use crate::live::{Note, Place, yields};

const SCREEN: [f32; 2] = [1600.0, 900.0];
const DOTS: usize = 12_000;
const TICK: f32 = 1.0 / 60.0;

/// Стол без экрана: буквы здесь полосы, а подмастерье отдаёт заказ через несколько кадров.
struct Table {
    stage: Stage,
    now: f64,
    order: Option<(u32, Ready)>,
    /// Точки летят ещё не для этого показа.
    is_foreign: bool,
}

/// Полоса чернил на каждую строку.
fn lines(count: usize, wide: f32) -> Mask {
    const LINE: usize = 21;
    let size = [wide as usize, (count + 1) * LINE];
    let mut pixels = vec![[0; 4]; size[0] * size[1]];
    for row in 0..count {
        let from = (row * LINE + 12) * size[0];
        pixels[from + 30..from + size[0] / 2].fill([16, 49, 42, 255]);
    }
    Mask {
        size,
        scale: 1.0,
        pixels,
    }
}

impl Desk for Table {
    type Error = Infallible;

    fn stage(&mut self) -> &mut Stage {
        &mut self.stage
    }

    fn now(&self) -> f64 {
        self.now
    }

    fn note(&mut self, text: &str, _: Look) -> Result<[f32; 2], Infallible> {
        Ok([text.chars().count() as f32 * 8.0 + 20.0, 28.0])
    }

    fn page(&mut self, page: &Page, [wide, _]: [f32; 2]) -> Result<Paper, Infallible> {
        let mask = lines(page.rows.len() + 1, wide);
        Ok(Paper {
            size: mask.size.map(|side| side as f32),
            mask: Arc::new(mask),
        })
    }

    fn big(&mut self, _: &str, _: [f32; 2]) -> Result<Arc<Mask>, Infallible> {
        Ok(Arc::new(lines(2, 200.0)))
    }

    fn is_free(&self) -> bool {
        self.order.is_none()
    }

    fn pour(&mut self, pour: Pouring) {
        self.order = pour(&Halt::default()).map(|ready| (4, ready));
    }

    fn begin(&mut self, ready: Ready) {
        let is_foreign = std::mem::take(&mut self.is_foreign);
        assert!(
            is_foreign || !self.stage.is_pouring(),
            "свои перемены идут одна за другой"
        );
        self.stage.begin(ready);
    }
}

struct Run {
    play: Play,
    table: Table,
    things: Things,
}

impl Run {
    fn new() -> Self {
        Self::at(Place::Centre)
    }

    fn at(place: Place) -> Self {
        let free = Rect {
            x: 0.0,
            y: 0.0,
            w: SCREEN[0],
            h: SCREEN[1],
        };
        let hall = Hall {
            free,
            scale: 1.0,
            place,
        };
        Self {
            play: Play::new(hall, None, ""),
            table: Table {
                stage: Stage::new(DOTS, SCREEN, 1.0),
                now: 0.0,
                order: None,
                is_foreign: false,
            },
            things: Things::default(),
        }
    }

    fn hear(&mut self, lines: &str) {
        for line in lines.lines().map(str::trim) {
            self.play.hear(Cue::Line(line.into()), &mut self.things);
        }
    }

    /// Один кадр.
    fn frame(&mut self) -> Vec<Note> {
        let Self { play, table, .. } = self;
        match table.order.take() {
            Some((0, ready)) => play.made(ready),
            Some((left, ready)) => table.order = Some((left - 1, ready)),
            None => {}
        }
        let Ok(()) = play.turn(table);
        table.stage.advance(TICK);
        table.now += f64::from(TICK);
        play.notes(&table.stage, table.now, TICK, false)
    }

    /// Сколько точек стоит на каждой части.
    fn on_parts(&self) -> [usize; 72] {
        let mut on = [0; 72];
        let dots = self.table.stage.dots().iter();
        for dot in dots.filter(|dot| dot.flags & flag::MUTE == 0) {
            on[usize::from(dot.part)] += 1;
        }
        on
    }
}

#[test]
fn a_whole_show_plays_in_order_and_comes_to_rest() {
    let mut run = Run::new();
    run.hear(
        "say Сначала чай горячий.
         page Почему он стынет
         item Тепло уходит паром
         draw чай на столе
         use table
         use cup on table
         label cup горячая
         use lamp 120 0 0
         drop lamp
         say Потом тепло уходит, и это видно на графике.
         item И через стенки
         chart bars Градусы
         row сразу | 90
         row через час | 25
         big 65 градусов
         say Вот и всё.",
    );
    run.play.hear(Cue::End, &mut run.things);
    let mut said: Vec<String> = Vec::new();
    let mut labels: Vec<String> = Vec::new();
    let mut seconds = 0.0;
    while !run.play.is_over(run.table.now) {
        for note in run.frame() {
            let heard = match note.look {
                Look::Speech => &mut said,
                _ => &mut labels,
            };
            if heard.iter().all(|text| **text != *note.text) {
                heard.push(note.text.to_string());
            }
        }
        seconds += TICK;
        assert!(seconds < 30.0, "показ застрял: {:?}", run.play.steps);
    }
    assert_eq!(said.len(), 3, "{said:?}");
    assert_eq!(labels[0], "горячая");
    assert!(labels.contains(&"через час".to_owned()), "{labels:?}");

    // От прежней картины не осталось ни точки, а новая стоит вся. Лист держится и без точек: он
    // уже чистая бумага.
    let on = run.on_parts();
    let picture = &run.play.picture;
    for (part, count) in on[..usize::from(PAPER)].iter().enumerate() {
        let stands = picture.stands(part) || part == usize::from(BIG);
        assert_eq!(*count > 0, stands, "часть {part}: {count} точек");
    }
    let sheet = run.table.stage.form().sheet().unwrap();
    assert!(sheet.x > SCREEN[0] / 2.0, "лист не уступил место картине");
    assert_eq!(run.play.page.rows.len(), 2);

    // Всё стоит: ни кадров, ни побудок больше не нужно.
    for _ in 0..240 {
        run.frame();
    }
    assert!(!run.table.stage.alive() && !run.play.moves());
    assert!(run.play.waits(run.table.now).is_infinite());
}

#[test]
fn a_phrase_that_sounds_does_not_wait_for_the_drawing() {
    let mut run = Run::new();
    let say = |run: &mut Run, text: &str| {
        let text = text.into();
        let seconds = Some(1.0);
        run.play
            .hear(Cue::Phrase { text, seconds }, &mut run.things);
    };
    say(&mut run, "Вот дом.");
    run.hear("use house\nuse tree 100 0 0\nuse car -100 0 40");
    for _ in 0..30 {
        run.frame();
    }
    say(&mut run, "А вот ночь.");
    let seen = run.frame();
    let speech = seen.iter().find(|note| note.look == Look::Speech);
    assert_eq!(speech.map(|note| &*note.text), Some("А вот ночь."));
    run.hear("draw ночь\nuse moon 0 200 0");
    run.play.hear(Cue::End, &mut run.things);
    for _ in 0..600 {
        run.frame();
    }
    assert!(run.play.is_over(run.table.now));
    let on = run.on_parts();
    assert!(on[0] > 0 && on[1..70].iter().all(|count| *count == 0));
}

/// Точки ещё летят в другое, а картину уже просят: они сворачивают в неё с полдороги.
#[test]
fn a_scene_does_not_wait_for_a_foreign_flight() {
    let mut run = Run::at(Place::Corner);
    let [w, h] = SCREEN;
    let room = Rect {
        x: 0.0,
        y: 0.0,
        w,
        h,
    };
    let stage = &mut run.table.stage;
    let flight = stage.plan(wave(DOTS), Form::Wave { room }, BRISK).run();
    stage.begin(flight);
    run.table.is_foreign = true;
    run.hear("use house");
    run.play.hear(Cue::End, &mut run.things);
    while run.table.is_foreign && run.table.now < 2.0 {
        run.frame();
    }
    assert!(run.table.now < 0.3, "{}", run.table.now);
}

/// Закрытое окно сжимается в точку, и после него на экране пусто: точкам лететь уже неоткуда.
#[test]
fn a_closed_window_leaves_an_empty_screen() {
    let mut run = Run::at(Place::Corner);
    let mut frames = |lines: &str| {
        run.hear(lines);
        run.play.hear(Cue::End, &mut run.things);
        for _ in 0..180 {
            run.frame();
        }
        run.play.is_bare(run.table.now)
    };
    assert!(!frames("use pane 0 14 0 310 0"));
    assert!(frames("go pane 0 104 -60 0 0 0 x0"));
}

/// Пусть следующее дело уже ждёт: файл всё равно успевает лечь в папку или в корзину.
#[test]
fn a_file_lands_before_the_next_deed_comes() {
    let scenes = [
        ("move", 0),
        ("move", 1),
        ("move", 2),
        ("bin", 0),
        ("bin", 1),
    ];
    for ((what, turn), is_behind) in scenes
        .into_iter()
        .flat_map(|own| [(own, false), (own, true)])
    {
        let mut run = Run::at(Place::Corner);
        let deed = Work {
            what: what.into(),
            names: vec!["отчёт.docx".into(), "Документы".into()],
            ..Work::default()
        };
        let acts = [Act::Begins, Act::Done].map(|act| deed.act(act, turn).unwrap());
        for cue in acts.into_iter().flatten() {
            run.play.hear(cue, &mut run.things);
        }
        run.play.hear(Cue::End, &mut run.things);
        if is_behind {
            run.play.hurry();
        }
        while run.play.is_working() {
            run.frame();
        }
        let (whole, still) = (run.play.whole(), run.play.still());
        assert!(still > whole + 0.5, "{what} {turn}: файл не двинулся");
        let next = yields(is_behind, whole, still);
        assert!(
            next >= still,
            "{what} {turn}: смена на {next}, а он ещё едет до {still}"
        );
    }
}

/// Пока Альфред думает над следующим делом, страница не рябит, а когда оно пришло, не сжимается.
#[test]
fn a_page_stands_still_between_deeds() {
    let mut run = Run::at(Place::Corner);
    run.hear("use pane as page 0 0 0 290 0\nuse glasses 20 90 60 170 0");
    run.play.hear(Cue::End, &mut run.things);
    while !run.play.whole().is_finite() {
        run.frame();
    }
    let gathered = run.play.whole();
    while run.table.now < gathered + 1.5 {
        run.frame();
    }
    assert!(run.play.whole() <= gathered, "точки зашевелились снова");
    let stood = run.play.view().grow;
    run.hear("drop glasses\nuse button 0 52 30 160 0");
    run.frame();
    let still = run.play.view().grow;
    assert!(run.play.is_working() && still >= stood, "{stood} {still}");
}

/// Слова о деле приходят быстрее, чем их произносят: вторая фраза ждёт, пока дозвучит первая.
#[test]
fn words_under_a_deed_keep_pace_with_the_voice() {
    let mut run = Run::at(Place::Corner);
    run.hear("use house");
    for text in ["Сегодня плюс три.", "Возьмите зонт."] {
        let (text, seconds) = (text.into(), None);
        run.play
            .hear(Cue::Phrase { text, seconds }, &mut run.things);
    }
    let mut seen: Vec<(Box<str>, f64)> = Vec::new();
    while run.table.now < 3.0 {
        let now = run.table.now;
        for note in run.frame() {
            if note.look == Look::Speech && seen.iter().all(|(text, _)| *text != note.text) {
                seen.push((note.text, now));
            }
        }
    }
    let [(_, first), (last, second)] = &seen[..] else {
        panic!("{seen:?}");
    };
    assert!(
        &**last == "Возьмите зонт." && second - first > 1.4,
        "{seen:?}"
    );
}

/// Быстрый итог убирает картинку, только когда её увидели, а слой до тех пор не проспит.
#[test]
fn a_result_comes_when_its_scene_is_seen_and_every_movement_is_known() {
    let mut run = Run::at(Place::Corner);
    run.hear("draw сеть\nuse globe\ndrop globe\nuse pane\ngo pane 0 20 0\ngo pane 0 0 0");
    run.play.hear(Cue::End, &mut run.things);
    while !run.play.whole().is_finite() || run.table.now < run.play.whole() + 0.9 {
        run.frame();
    }
    let seen = run.play.whole();
    assert!(run.on_parts()[0] > 0 && run.play.is_working());
    let sleeps = run.play.waits(run.table.now);
    assert!((0.01..0.11).contains(&sleeps), "{sleeps}");
    while run.play.is_working() {
        run.frame();
    }
    let gathered = run.play.whole();
    assert!(gathered > seen + 1.0, "{seen} {gathered}");
    // Одна часть делает свои движения друг за другом.
    let still = run.play.still() - gathered;
    assert!((1.9..2.2).contains(&still), "{still}");
}
