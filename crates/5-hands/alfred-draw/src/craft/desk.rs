//! Настоящая мастерская: окно программы с листом. Инструменты берутся элементами интерфейса,
//! мышь ходит только по своему листу.

use std::time::Duration;

use alfred_desktop::{Desktop, Patterns, UiElement, UiHands, UiQuery};
use alfred_domain::WindowRef;

use super::choose::{candidates, fills};
use super::effect::Effect;
use super::learn::{Lesson, measure, study};
use super::objects::Picture;
use super::perform::{Craft, Done};
use super::studio::{Studio, Took, halted};
use super::toolbox::{Learned, Toolbox};
use crate::canvas::Bitmap;
use crate::dabs::Dabs;
use crate::paint::{DrawError, DrawOptions, PaintTools, prepare};
use crate::plan::CanvasRect;
use crate::run::{DrawIo, Stop};
use crate::scene::Rgb;

/// Рисунок готов, но убрать за собой помешали.
const STRIP_LEFT: &str = "полоска красок под рисунком осталась: работу прервали";
/// Столько раз через 30 мс смотрим, отметила ли программа инструмент взятым.
const HELD_LOOKS: usize = 3;
/// Кругов правки по снимку, не больше.
pub const ROUNDS: usize = 2;

/// Посмотреть на снимок своего листа и сказать, что дорисовать поверх. `None`: править нечего.
/// Второе значение — номер круга с нуля.
pub type Review<'a> = &'a dyn Fn(&Bitmap, usize) -> Option<Picture>;

/// Показать лист: что на нём и снимок.
pub type Show<'a> = &'a dyn Fn(&str, &Bitmap);

/// Что нарисовать и как учиться.
pub struct Assignment<'a> {
    /// Рисунок. `None`: только опыты.
    pub picture: Option<&'a Picture>,
    /// Краски листа, на котором открыто окно.
    pub dabs: Dabs,
    /// Сколько времени отдать опытам с ещё незнакомыми инструментами. Ноль: опытов нет, рисуем
    /// тем, что узнано раньше, а кисть и заливку берём по подписи.
    pub learn: Duration,
    /// Можно ли нажать кнопку с такой подписью.
    pub allowed: &'a dyn Fn(&str) -> bool,
    /// Взгляд на готовый рисунок, до [`ROUNDS`] кругов.
    pub review: Option<Review<'a>>,
    /// Кому показать лист после каждого опыта: только проба, где хозяин назвал папку.
    pub show: Option<Show<'a>>,
    /// Куда печатать отметки этапов.
    pub trace: Option<fn(&str)>,
}

/// Что вышло.
#[derive(Debug, Clone)]
pub struct Outcome {
    /// Опыты, если были.
    pub lesson: Option<Lesson>,
    /// Рисунок, если просили.
    pub done: Option<Done>,
    /// Лист на экране.
    pub canvas: CanvasRect,
    /// Лист до правок, если они были.
    pub draft: Option<Bitmap>,
    /// Сколько кругов правки сделано.
    pub fixes: usize,
    /// Снимок листа в конце.
    pub shot: Option<Bitmap>,
    /// Каким лист должен быть по расчёту.
    pub expected: Option<Bitmap>,
    /// Чего не хватило.
    pub notes: Vec<&'static str>,
}

struct Desk<'a, 'd, D> {
    tools: PaintTools<'d, D>,
    io: &'a mut dyn DrawIo,
    cancelled: &'a dyn Fn() -> bool,
    items: Vec<UiElement>,
    show: Option<Show<'a>>,
    /// Отмечает ли программа взятый инструмент: хоть раз это было видно.
    tells: bool,
}

impl<D: Desktop + UiHands> Studio for Desk<'_, '_, D> {
    fn io(&mut self) -> &mut dyn DrawIo {
        self.io
    }

    fn tools(&mut self) -> Vec<Box<str>> {
        self.items.iter().map(|e| (*e.name).into()).collect()
    }

    fn take(&mut self, name: &str) -> Took {
        let Some(e) = self.items.iter().find(|e| *e.name == *name) else {
            return Took::No;
        };
        // Повторное нажатие уже взятого в иных программах его отпускает: тогда нажимаем ещё раз.
        for _ in 0..2 {
            if !self.tools.press(e) {
                return Took::No;
            }
            // Щелчок мыши идёт своей очередью: даём кнопке сработать раньше него. И отметить её
            // взятой программа успевает не сразу.
            for _ in 0..HELD_LOOKS {
                self.io.pause_ms(30);
                match self.tools.held(e) {
                    None => return Took::Yes,
                    Some(true) => {
                        self.tells = true;
                        return Took::Yes;
                    }
                    Some(false) => {}
                }
            }
        }
        // Программа, которая ни разу не отметила взятого, об инструментах просто не говорит.
        if self.tells { Took::No } else { Took::Yes }
    }

    fn healthy(&mut self) -> bool {
        self.tools.program_alive(self.io)
    }

    fn own_front(&mut self) -> bool {
        let pid = self.tools.window.pid;
        self.io.foreground().is_some_and(|w| w.pid == pid)
    }

    fn width(&mut self, value: i32) -> bool {
        self.tools.size_now = None;
        self.tools.set_slider(value)
    }

    fn undo(&mut self) -> bool {
        self.tools.undo()
    }

    fn color(&mut self, c: Rgb) -> bool {
        self.tools.dip(c, self.io) == Some(true)
    }

    fn sheet_in_place(&mut self) -> bool {
        let Some(pick) = &self.tools.dabs else {
            return false;
        };
        pick.dabs.visible(self.io)
    }

    fn cancelled(&self) -> bool {
        (self.cancelled)()
    }

    fn note(&mut self, what: &str) {
        self.tools.mark(what);
    }

    fn show(&mut self, what: &str, sheet: &Bitmap) {
        if let Some(show) = self.show {
            show(what, sheet);
        }
    }
}

fn stopped(stop: Stop, why: &'static str) -> DrawError {
    match stop {
        Stop::Tool => DrawError::NoTool(why),
        other => DrawError::Stopped(other),
    }
}

/// Весь рисунок. Сорвался посередине: на листе уже есть начатое, и это не то же, что пустой лист.
fn whole(craft: &mut Craft<'_>, picture: &Picture) -> Result<Done, DrawError> {
    let drawn = craft.draw(picture);
    drawn.map_err(|s| {
        match stopped(s, "инструмент, цвет или толщина не взялись")
        {
            DrawError::NoTool(why) if craft.began() => DrawError::Half(why),
            other => other,
        }
    })
}

/// Испытать незнакомые инструменты и нарисовать. Окно уже открыто на листе с красками
/// [`Assignment::dabs`]. Узнанное пишется в `known` и при ошибке: сохранить его должен вызвавший.
///
/// Опыты кончились вредом ([`Lesson::cut`] при `done: None`): лист испорчен, рисовать надо на новом.
///
/// # Errors
/// [`DrawError`]: лист, кисть или краски не найдены, остановлено.
pub fn craft_in<D: Desktop + UiHands>(
    desktop: &D,
    io: &mut dyn DrawIo,
    window: WindowRef,
    task: &Assignment<'_>,
    known: &mut Toolbox,
    cancelled: &dyn Fn() -> bool,
) -> Result<Outcome, DrawError> {
    let options = DrawOptions {
        dabs: Some(task.dabs.clone()),
        trace: task.trace,
    };
    let (tools, canvas, notes) = prepare(desktop, io, window, &options, cancelled)?;
    let all = desktop
        .find(window, &UiQuery::new("", None))
        .unwrap_or_default();
    let ask = |e: &UiElement| {
        desktop
            .find(window, &UiQuery::new(&e.name, Some(e.role)))
            .ok()
            .and_then(|found| found.into_iter().find(|f| f.runtime_id == e.runtime_id))
            .map_or(Patterns::ALL, |f| f.patterns)
    };
    let items = candidates(&all, &tools, canvas, task.allowed, &ask);
    if let Some(trace) = task.trace {
        let names: Vec<&str> = items.iter().map(|e| &*e.name).collect();
        trace(&format!(
            "инструменты ({}): {}",
            names.len(),
            names.join(", ")
        ));
    }
    let mut out = Outcome {
        lesson: None,
        done: None,
        canvas,
        draft: None,
        fixes: 0,
        shot: None,
        expected: None,
        notes,
    };
    let mut desk = Desk {
        tools,
        io,
        cancelled,
        items,
        show: task.show,
        tells: false,
    };
    if task.learn.is_zero() {
        let pencil = desk.tools.dabs.as_ref().map(|p| p.pencil.name.clone());
        plain(&mut desk, canvas, known, pencil.as_deref())
            .map_err(|s| stopped(s, "кисть не поддалась измерению"))?;
    } else {
        // Запись говорит «испытано всё», но у программы появились новые кнопки: они испытаются.
        let lesson = study(&mut desk, canvas, known, task.learn)
            .map_err(|s| stopped(s, "опыт с инструментом не удался"))?;
        desk.tools.mark("после опытов");
        let broken = lesson.broke();
        out.lesson = Some(lesson);
        if broken {
            return Ok(out);
        }
    }
    let Some(picture) = task.picture else {
        return Ok(out);
    };
    desk.tools.brushes = known.brushes();
    let mut craft = Craft::new(&mut desk, known, None, canvas)
        .ok_or(DrawError::NoTool("кисть не узнана или лист не снимается"))?;
    out.done = Some(whole(&mut craft, picture)?);
    out.expected = Some(craft.twin().clone());
    out.shot = craft.shot();
    for round in 0..ROUNDS {
        let Some((review, shot)) = task.review.zip(out.shot.as_ref()) else {
            break;
        };
        let Some(mut fix) = review(shot, round) else {
            break;
        };
        fix.use_only(task.dabs.colors());
        // Рисунок уже готов: остановка посреди правки его не отменяет.
        let Ok(done) = craft.draw(&fix) else {
            out.notes.push("правка рисунка прервана на середине");
            break;
        };
        out.done = Some(done);
        out.fixes += 1;
        let fixed = craft.shot();
        let before = std::mem::replace(&mut out.shot, fixed);
        out.draft = out.draft.or(before);
    }
    desk.tools.mark("после рисунка");
    // Хозяин вернулся: программу больше не трогаем, рисунок на листе.
    if halted(&mut desk).is_some() {
        out.notes.push(STRIP_LEFT);
        return Ok(out);
    }
    // Полоска закрашивается кистью, а в руке могла остаться заливка.
    if let Some(pick) = &desk.tools.dabs {
        let _ = desk.tools.press(&pick.pencil);
    }
    desk.tools.size_now = None;
    out.notes.extend(
        desk.tools
            .hide_dabs(desk.io, cancelled)
            .unwrap_or(Some(STRIP_LEFT)),
    );
    Ok(out)
}

/// Без опытов: в руках то, что узнано раньше, а чего в записи нет, то есть кисть `pencil` и заливка,
/// берётся по подписи, как взял бы человек. Верно ли взято, видно по самому рисунку: мазки и щелчки
/// сверяются с листом.
pub(super) fn plain(
    studio: &mut dyn Studio,
    canvas: CanvasRect,
    known: &mut Toolbox,
    pencil: Option<&str>,
) -> Result<(), Stop> {
    let named = |name: &str, effect: Effect| Learned {
        name: name.into(),
        effect,
        clean: effect == Effect::Free,
        ms: 0,
    };
    if known.that(Effect::Free).is_none()
        && let Some(name) = pencil
    {
        known.tools.push(named(name, Effect::Free));
    }
    if known.that(Effect::Fill).is_none()
        && let Some(name) = studio.tools().iter().find(|n| fills(n) && !known.knows(n))
    {
        known.tools.push(named(name, Effect::Fill));
    }
    measure(studio, canvas, known)
}
