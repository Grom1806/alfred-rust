//! Опыты: каждый незнакомый инструмент берётся один раз, проводит одно движение по своему чистому
//! листу, и по снимкам до и после записывается, что он делает. Затем отмена, лист снова чист.
//!
//! Опасное кончает опыты: инструмент, который открыл окно, сдвинул лист или не отменился,
//! записывается вредным и больше не берётся ни в опыте, ни в рисунке. Остальные испытаются в
//! следующий раз, на новом листе.

use std::time::{Duration, Instant};

use super::effect::{Effect, is_clean, judge};
use super::studio::{Studio, Took, halted, pull};
use super::toolbox::{Learned, Toolbox};
use crate::brush::{gauge, measure_dot};
use crate::canvas::Bitmap;
use crate::plan::{CanvasRect, ScreenPt};
use crate::run::Stop;
use crate::scene::Rgb;

/// Цвет опытов: есть на каждом листе с красками и виден на белом.
const INK: Rgb = Rgb(0, 0, 0);
/// Половина рамки опыта, пикселей.
const HALF: (i32, i32) = (60, 42);
/// Пауза между снимками, пока программа дорисовывает, мс.
const SETTLE_MS: u64 = 50;
/// Снимков, пока лист не успокоится, не больше.
const SETTLE_LOOKS: usize = 6;
/// Отмен после одного опыта, не больше: фигура бывает двумя действиями.
const UNDOS: usize = 4;
/// Пауза между порциями движения, мс.
const PAUSE_MS: u64 = 8;
/// Ширины, которые нужны рисунку.
const WIDTHS: [u8; 7] = [40, 24, 14, 8, 5, 3, 2];

/// Почему опыты прерваны без вреда для листа.
const OUT_OF_TIME: &str = "вышло время опытов";

/// Итог опытов.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lesson {
    /// Сколько инструментов испытано сейчас.
    pub tried: usize,
    /// Почему опыты кончились раньше, если так.
    pub cut: Option<&'static str>,
    /// Время, мс.
    pub ms: u64,
}

impl Lesson {
    /// Кончились ли опыты вредом: рисовать на этом листе уже нельзя.
    #[must_use]
    pub fn broke(&self) -> bool {
        self.cut.is_some_and(|why| why != OUT_OF_TIME)
    }
}

/// Снимок, когда лист перестал меняться.
fn settled(studio: &mut dyn Studio, sheet: CanvasRect) -> Option<Bitmap> {
    studio.io().pause_ms(SETTLE_MS);
    let mut last = studio.io().grab(sheet)?;
    for _ in 0..SETTLE_LOOKS {
        studio.io().pause_ms(SETTLE_MS);
        let now = studio.io().grab(sheet)?;
        if now == last {
            break;
        }
        last = now;
    }
    Some(last)
}

/// Вернуть лист к `clean`. `false` — не вышло.
fn wipe(studio: &mut dyn Studio, sheet: CanvasRect, clean: &Bitmap) -> Result<bool, Stop> {
    for _ in 0..UNDOS {
        if let Some(stop) = halted(studio) {
            return Err(stop);
        }
        if !studio.undo() {
            // Отменять нечего: рамка или курсор инструмента могли погаснуть сами.
            return Ok(settled(studio, sheet).ok_or(Stop::Io)? == *clean);
        }
        let now = settled(studio, sheet).ok_or(Stop::Io)?;
        if now == *clean {
            return Ok(true);
        }
        let left = now.px.iter().zip(&clean.px).filter(|(a, b)| a != b).count();
        studio.note(&format!("после отмены ещё не чисто, точек: {left}"));
    }
    Ok(false)
}

/// Инструмент навредил, если только в это время не вмешался хозяин или чужое окно: их дело
/// инструменту не приписывается.
fn blame(studio: &mut dyn Studio, why: &'static str) -> Result<Tried, Stop> {
    match halted(studio) {
        // Вперёд вышло окно самой программы: его открыл инструмент.
        Some(Stop::Focus) if studio.own_front() => Ok(Tried::Broken(why)),
        Some(stop) => Err(stop),
        None => Ok(Tried::Broken(why)),
    }
}

/// Чем кончился один опыт.
enum Tried {
    /// Узнали; лист чист.
    Learned(Effect, bool),
    /// Больше на этом листе опытов нет, и почему.
    Broken(&'static str),
}

/// Испытать один инструмент в рамке с серединой листа. `before` берётся перед ним: по нему видно,
/// взялся ли сам инструмент. `commit` берётся после движения.
fn try_tool(
    studio: &mut dyn Studio,
    sheet: CanvasRect,
    clean: &Bitmap,
    name: &str,
    before: Option<&str>,
    commit: Option<&str>,
) -> Result<Tried, Stop> {
    // Прошлый инструмент мог сменить цвет.
    if !studio.color(INK) {
        return Err(halted(studio).unwrap_or(Stop::Tool));
    }
    if let Some(other) = before
        && studio.take(other) != Took::Yes
    {
        return Err(halted(studio).unwrap_or(Stop::Tool));
    }
    match studio.take(name) {
        Took::Yes => {}
        Took::No => return Ok(Tried::Learned(Effect::Nothing, false)),
        Took::Trouble => return blame(studio, "инструмент открыл окно"),
    }
    if !studio.healthy() {
        return blame(studio, "после инструмента программа молчит или спрашивает");
    }
    if !studio.sheet_in_place() {
        if let Some(stop) = halted(studio) {
            return Err(stop);
        }
        // Переключатель вида (панель, линейка): второе нажатие возвращает как было.
        let back = studio.take(name) == Took::Yes && {
            studio.io().pause_ms(300);
            studio.healthy() && studio.sheet_in_place()
        };
        return if back {
            Ok(Tried::Learned(Effect::Harmful, false))
        } else {
            blame(studio, "инструмент сдвинул лист")
        };
    }
    let (cx, cy) = (sheet.width() / 2, sheet.height() / 2);
    let path = [
        (cx - HALF.0, cy - HALF.1),
        (cx - HALF.0, cy + HALF.1),
        (cx + HALF.0, cy + HALF.1),
    ];
    let screen: Vec<ScreenPt> = dense(&path)
        .into_iter()
        .map(|(x, y)| ScreenPt {
            x: sheet.left + x,
            y: sheet.top + y,
        })
        .collect();
    pull(studio, &screen, PAUSE_MS)?;
    // Фигура остаётся выделенной, пока не взят другой инструмент: рамка выделения не её след.
    if let Some(other) = commit.filter(|c| *c != name)
        && studio.take(other) != Took::Yes
    {
        return Err(halted(studio).unwrap_or(Stop::Tool));
    }
    let Some(after) = settled(studio, sheet) else {
        return Err(Stop::Io);
    };
    if !studio.healthy() {
        return blame(studio, "после движения программа молчит или спрашивает");
    }
    studio.show(name, &after);
    let effect = judge(clean, &after, &path);
    let tidy = is_clean(clean, &after, INK);
    if after != *clean && !wipe(studio, sheet, clean)? {
        return blame(studio, "след не отменился");
    }
    if !studio.sheet_in_place() {
        return blame(studio, "инструмент сдвинул лист");
    }
    Ok(Tried::Learned(effect, tidy))
}

/// Испытать инструмент и убедиться, что след его, а не того, что был в руке до него.
fn try_known(
    studio: &mut dyn Studio,
    sheet: CanvasRect,
    clean: &Bitmap,
    name: &str,
    pen: Option<&str>,
    known: &Toolbox,
) -> Result<Tried, Stop> {
    let first = try_tool(studio, sheet, clean, name, pen, pen)?;
    if pen.is_none() || !matches!(first, Tried::Learned(Effect::Free, _)) {
        return Ok(first);
    }
    // Кнопка, которая инструментом не была, оставила в руке прежнюю кисть.
    let Some(other) = [Effect::Line, Effect::Rect, Effect::Oval, Effect::Fill]
        .into_iter()
        .find_map(|e| known.that(e))
    else {
        // Сравнить не с чем: лишняя кисть рисунку не нужна.
        return Ok(Tried::Learned(Effect::Other, false));
    };
    let second = try_tool(studio, sheet, clean, name, Some(&other.name), pen)?;
    Ok(match second {
        Tried::Learned(e, _) if e == other.effect => Tried::Learned(Effect::Nothing, false),
        other => other,
    })
}

/// Точки ломаной не реже, чем через шесть пикселей: программа видит движение, а не скачок.
fn dense(path: &[(i32, i32)]) -> Vec<(i32, i32)> {
    let mut out: Vec<(i32, i32)> = path.first().copied().into_iter().collect();
    for pair in path.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let n = ((b.0 - a.0).abs().max((b.1 - a.1).abs()) / 6).max(1);
        out.extend((1..=n).map(|i| (a.0 + (b.0 - a.0) * i / n, a.1 + (b.1 - a.1) * i / n)));
    }
    out
}

/// Держится ли заливка внутри нарисованного кистью контура.
fn fill_holds(
    studio: &mut dyn Studio,
    sheet: CanvasRect,
    clean: &Bitmap,
    pen: &str,
    fill: &str,
) -> Result<bool, Stop> {
    let mid = ScreenPt {
        x: sheet.left + sheet.width() / 2,
        y: sheet.top + sheet.height() / 2,
    };
    let ring: Vec<ScreenPt> = super::effect::oval((-HALF.0, -HALF.1), HALF)
        .into_iter()
        .map(|(x, y)| ScreenPt {
            x: mid.x + x,
            y: mid.y + y,
        })
        .collect();
    let ok = studio.color(INK) && studio.take(pen) == Took::Yes;
    if !ok {
        return Err(halted(studio).unwrap_or(Stop::Tool));
    }
    pull(studio, &ring, PAUSE_MS)?;
    if studio.take(fill) != Took::Yes {
        return Err(halted(studio).unwrap_or(Stop::Tool));
    }
    pull(studio, &[mid], PAUSE_MS)?;
    let after = settled(studio, sheet).ok_or(Stop::Io)?;
    let (x, y) = (after.w / 2, after.h / 2);
    studio.show("заливка в контуре", &after);
    let holds = after.at(x, y) == INK && after.at(4, 4) == clean.at(4, 4);
    if !wipe(studio, sheet, clean)? {
        return Err(Stop::Tool);
    }
    Ok(holds)
}

/// Измерить толщины кисти `pen` точками.
fn widths(
    studio: &mut dyn Studio,
    sheet: CanvasRect,
    pen: &str,
) -> Result<crate::brush::Brushes, Stop> {
    if !studio.color(INK) || studio.take(pen) != Took::Yes {
        return Err(halted(studio).unwrap_or(Stop::Tool));
    }
    let at = ScreenPt {
        x: sheet.left + sheet.width() / 2,
        y: sheet.top + sheet.height() / 2,
    };
    gauge(&WIDTHS, &mut |v| {
        if studio.cancelled() {
            return Err(Stop::Cancelled);
        }
        if !studio.width(v) {
            return Err(Stop::Tool);
        }
        let dot = measure_dot(studio.io(), at, &|| false)?;
        if !studio.undo() {
            return Err(Stop::Tool);
        }
        studio.io().pause_ms(80);
        Ok(dot)
    })
}

/// Испытать незнакомые инструменты и измерить кисти. Записывает в `known` по ходу: остановка не
/// теряет уже узнанного. Дольше `budget` новые опыты не начинаются.
///
/// # Errors
/// [`Stop`]: вмешался хозяин, ушло окно, отмена, программа молчит.
pub fn study(
    studio: &mut dyn Studio,
    sheet: CanvasRect,
    known: &mut Toolbox,
    budget: Duration,
) -> Result<Lesson, Stop> {
    let start = Instant::now();
    let mut lesson = Lesson {
        tried: 0,
        cut: None,
        ms: 0,
    };
    let clean = settled(studio, sheet).ok_or(Stop::Io)?;
    let mut queue: std::collections::VecDeque<Box<str>> = studio
        .tools()
        .into_iter()
        .filter(|n| !known.knows(n))
        .collect();
    // Испытанные, пока кисти ещё не было: фигура могла остаться выделенной, проверим снова.
    let mut unsure: Vec<Box<str>> = Vec::new();
    while let Some(name) = queue.pop_front() {
        if let Some(stop) = halted(studio) {
            return Err(stop);
        }
        if start.elapsed() > budget {
            lesson.cut = Some(OUT_OF_TIME);
            break;
        }
        let began = Instant::now();
        let pen = known.that(Effect::Free).map(|t| t.name.clone());
        let tried = try_known(studio, sheet, &clean, &name, pen.as_deref(), known)?;
        lesson.tried += 1;
        let (effect, tidy) = match tried {
            Tried::Learned(effect, tidy) => (effect, tidy),
            Tried::Broken(why) => {
                studio.note(&format!("«{name}»: {why}"));
                lesson.cut = Some(why);
                (Effect::Harmful, false)
            }
        };
        if pen.is_none() && !matches!(effect, Effect::Free | Effect::Harmful) {
            unsure.push(name);
        } else {
            known.tools.push(Learned {
                name,
                effect,
                clean: tidy,
                ms: u32::try_from(began.elapsed().as_millis()).unwrap_or(u32::MAX),
            });
            if pen.is_none() && effect == Effect::Free {
                for name in unsure.drain(..).rev() {
                    queue.push_front(name);
                }
            }
        }
        if lesson.cut.is_some() {
            break;
        }
    }
    if lesson.cut.is_none() {
        known.complete = true;
    }
    if !lesson.broke() {
        finish(studio, sheet, &clean, known)?;
    }
    lesson.ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
    Ok(lesson)
}

/// Измерить кисти, если они ещё не измерены, и взять ту, которой пойдут контуры.
///
/// # Errors
/// [`Stop`]: вмешательство, отмена или кисть не поддалась измерению.
pub(super) fn measure(
    studio: &mut dyn Studio,
    sheet: CanvasRect,
    known: &mut Toolbox,
) -> Result<(), Stop> {
    let Some(pen) = known.that(Effect::Free).map(|t| t.name.clone()) else {
        return Ok(());
    };
    if known.widths.is_empty() {
        let brushes = widths(studio, sheet, &pen)?;
        known.set_brushes(&brushes);
    }
    // Контур тоньше, чем в рисунке, не проверяем: ставим ту же толщину.
    if let Some(v) = known
        .brushes()
        .sizes
        .iter()
        .rfind(|s| s.0 >= super::shapes::OUTLINE)
        // У другого инструмента в руке ползунок толщины бывает свой или спрятан.
        && (studio.take(&pen) != Took::Yes || !studio.width(v.1))
    {
        return Err(halted(studio).unwrap_or(Stop::Tool));
    }
    Ok(())
}

/// Измерить кисти и проверить, держится ли заливка в контуре.
///
/// # Errors
/// [`Stop`]: вмешательство, отмена или кисть не поддалась измерению.
pub fn finish(
    studio: &mut dyn Studio,
    sheet: CanvasRect,
    clean: &Bitmap,
    known: &mut Toolbox,
) -> Result<(), Stop> {
    measure(studio, sheet, known)?;
    let Some(pen) = known.that(Effect::Free).map(|t| t.name.clone()) else {
        return Ok(());
    };
    if let Some(fill) = known.that(Effect::Fill).map(|t| t.name.clone())
        && !fill_holds(studio, sheet, clean, &pen, &fill)?
        && let Some(t) = known.tools.iter_mut().find(|t| t.name == fill)
    {
        t.effect = Effect::Other;
    }
    Ok(())
}
