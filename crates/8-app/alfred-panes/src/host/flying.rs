//! Полёт окна над экраном: когда летать, из чего и кто сейчас в воздухе. Что за чем следует, решает
//! [`Run`].
//!
//! Полёт только украшение. Не вышел на любом шаге: окно появится или уйдёт без него.

use std::path::{Path, PathBuf};
use std::time::Instant;

use super::pane::Pane;
use super::trial::Trial;
use crate::flight::{Flight, Pace, Picture, Run, Step};
use crate::look::Palette;
use crate::sys::{self, Gpu, Result, Sheet, SysError, Trim, Turn, Veil, Window};

/// Экран не просит кадра так долго: погас или заперт. Полёт идёт дальше по часам.
const LATE: f64 = 0.1;

/// Кадр обычного экрана, в секундах.
const USUAL: f32 = 1.0 / 60.0;

/// Небо над экраном: когда летать и чьи точки ещё в пути к знаку.
pub(super) struct Sky {
    /// Чего хозяин просил не показывать; пишет Альфред, см. `speech/face/hidden.rs`.
    hidden: PathBuf,
    /// Проба: под этим именем ложатся кадры каждого полёта.
    shots: Option<PathBuf>,
    leaving: Vec<Leaving>,
}

/// Закрытое окно. Само оно уходит, как только слой закрыл его собой.
struct Leaving {
    flying: Flying,
    pane: Option<Pane>,
}

/// Окно, чей кадр раздают точкам.
pub(super) struct Source<'a> {
    pub(super) window: &'a Window,
    pub(super) sheet: &'a Sheet,
    pub(super) look: Palette,
    pub(super) quiet: bool,
    pub(super) private: bool,
}

impl Sky {
    pub(super) fn new(data: &Path) -> Self {
        Self {
            hidden: data.join("shown.txt"),
            shots: None,
            leaving: Vec::new(),
        }
    }

    /// Проба: дальше летать всегда и складывать кадры слоя под этим именем.
    pub(super) fn shoot(&mut self, name: PathBuf) {
        self.shots = Some(name);
    }

    /// Точки собирают окно, первый кадр которого только что нарисован. `None`: полёта не будет.
    pub(super) fn arrive(&self, gpu: &Gpu, from: &Source<'_>) -> Option<Flying> {
        self.fly(gpu, from, false)
    }

    /// Точки разбирают окно, кадр которого только что нарисован.
    pub(super) fn depart(&self, gpu: &Gpu, from: &Source<'_>) -> Option<Flying> {
        self.fly(gpu, from, true)
    }

    fn fly(&self, gpu: &Gpu, from: &Source<'_>, away: bool) -> Option<Flying> {
        // Без видеокарты слой рисовал бы процессор, и полёт шёл бы рывками.
        if self.shots.is_none() && (gpu.is_soft() || !self.is_clear()) {
            return None;
        }
        Flying::new(gpu, from, away, self.shots.as_deref())
            .inspect_err(complain)
            .ok()
    }

    /// Не мешает ли полёт игре и не просили ли обойтись без него. Знак спрятан: точкам неоткуда
    /// выйти.
    fn is_clear(&self) -> bool {
        let hidden = std::fs::read_to_string(&self.hidden).unwrap_or_default();
        !hidden.split_whitespace().any(|name| name == "sign")
            && !sys::is_calm()
            && !sys::is_full_in_front()
    }

    /// Проводить закрытое окно.
    pub(super) fn see_off(&mut self, pane: Option<Pane>, flying: Flying) {
        self.leaving.push(Leaving { flying, pane });
    }

    /// Нарисовать всех, кто улетает и чей кадр экран готов взять.
    pub(super) fn draw(&mut self, gpu: &Gpu, now: f64) {
        self.leaving.retain_mut(|gone| {
            if !gone.flying.may() {
                return true;
            }
            let step = gone.flying.paint(gpu, now);
            if step != Step::Air {
                gone.pane = None;
            }
            step != Step::Over
        });
    }

    pub(super) fn is_empty(&self) -> bool {
        self.leaving.is_empty()
    }

    /// Видеокарту открыли заново: слои остались на прежней.
    pub(super) fn clear(&mut self) {
        self.leaving.clear();
    }

    /// Экран готов взять кадр у слоя с этим номером.
    pub(super) fn ready(&mut self, id: Option<isize>) {
        for gone in &mut self.leaving {
            if Some(gone.flying.veil.id()) == id {
                gone.flying.ready();
            }
        }
    }

    /// Чьих сигналов ждать и до какой секунды.
    pub(super) fn waits(&self, now: f64) -> impl Iterator<Item = (isize, Option<Turn>, f64)> {
        self.leaving.iter().map(move |gone| {
            let flying = &gone.flying;
            (flying.veil.id(), flying.turn(), flying.latest(now))
        })
    }
}

/// Полёт одного окна.
pub(super) struct Flying {
    flight: Flight,
    veil: Veil,
    trim: Trim,
    run: Run,
    /// Экран готов взять кадр, и когда он брал прошлый.
    ready: bool,
    drawn: Instant,
}

impl Flying {
    fn new(gpu: &Gpu, from: &Source<'_>, away: bool, shots: Option<&Path>) -> Result<Self> {
        let (size, pixels) = from.sheet.read(gpu)?;
        let picture = Picture {
            size,
            pixels: &pixels,
        };
        let ground = from.window.ground();
        let pace = if from.quiet { Pace::QUIET } else { Pace::USUAL };
        let mut flight = Flight::new(picture, &ground, pace, &from.look);
        let [curve, line] = from.window.trim();
        let trim = Trim {
            scale: ground.scale,
            curve,
            line,
            edge: from.look.line,
            halo: from.look.ink,
            rim: from.look.pale,
        };
        if let Some(name) = shots {
            shoot(name, gpu, from.sheet, trim, &mut flight, away)?;
        }
        let count = flight.at(0.0).len();
        let veil = Veil::over_screen(gpu, from.sheet, flight.layer(), count, from.private)?;
        from.window.snap(true);
        let run = if away { Run::away } else { Run::here };
        Ok(Self {
            run: run(flight.whole()),
            flight,
            veil,
            trim,
            ready: false,
            drawn: Instant::now(),
        })
    }

    /// Окно закрыли, пока оно собиралось.
    pub(super) fn turn_back(&mut self, now: f64) {
        self.run.turn_back(now);
    }

    /// Нарисовать и показать кадр. Не вышло: полёт окончен.
    pub(super) fn paint(&mut self, gpu: &Gpu, now: f64) -> Step {
        let step = self.step(gpu, now).inspect_err(complain);
        self.ready = false;
        self.drawn = Instant::now();
        step.unwrap_or(Step::Over)
    }

    fn step(&mut self, gpu: &Gpu, now: f64) -> Result<Step> {
        let Some(t) = self.run.moment(now) else {
            return Ok(Step::Over);
        };
        let cloth = self.flight.cloth();
        // Длина точки зависит от скорости, а не от того, как часто берёт кадры экран.
        let flow = USUAL / self.drawn.elapsed().as_secs_f32().max(0.002);
        let light = [self.run.shade(t), flow];
        self.veil
            .paint(gpu, &cloth, &self.trim, light, self.flight.at(t))?;
        self.veil.show()?;
        Ok(self.run.shown(t, now))
    }

    /// Под слоем только что появилось окно: слой остаётся выше.
    pub(super) fn raise(&self) {
        self.veil.raise();
    }

    /// Экран готов взять кадр.
    pub(super) fn ready(&mut self) {
        self.ready = true;
    }

    /// Можно ли рисовать прямо сейчас.
    pub(super) fn may(&mut self) -> bool {
        self.ready = self.ready || self.veil.is_turn() || self.rest() <= 0.0;
        self.ready
    }

    pub(super) fn turn(&self) -> Option<Turn> {
        self.veil.turn()
    }

    /// Когда рисовать, даже если экран молчит: окно должно появиться при любой погоде.
    pub(super) fn latest(&self, now: f64) -> f64 {
        if self.veil.turn().is_none() {
            return now;
        }
        now + self.rest().max(0.0)
    }

    fn rest(&self) -> f64 {
        LATE - self.drawn.elapsed().as_secs_f64()
    }
}

fn complain(why: &SysError) {
    eprintln!("Окна: полёт не вышел: {why}");
}

/// Проба: весь полёт картинками через равные доли и время счёта кадра. Углы и черта такие, как на
/// Windows 11: под Wine их нет.
fn shoot(
    name: &Path,
    gpu: &Gpu,
    sheet: &Sheet,
    trim: Trim,
    flight: &mut Flight,
    away: bool,
) -> Result<()> {
    let trim = Trim {
        curve: 8.0 * trim.scale,
        line: 1.0,
        ..trim
    };
    let (way, last) = if away { ("out", 5_u8) } else { ("in", 9) };
    let (cloth, whole) = (flight.cloth(), flight.whole());
    let run = Run::here(whole);
    let count = flight.at(0.0).len();
    let mut veil = Veil::on_paper(gpu, sheet, flight.layer(), count)?;
    let mut spent = 0.0;
    for n in 0..=last {
        let t = whole * f32::from(if away { last - n } else { n }) / f32::from(last);
        let light = [run.shade(t), 1.0];
        // Прошлый кадр нужен, чтобы было видно, куда точки летят.
        let was = if away { t + USUAL * 1.7 } else { t - USUAL };
        veil.paint(gpu, &cloth, &trim, light, flight.at(was.max(0.0)))?;
        let start = Instant::now();
        let grains = flight.at(t);
        spent += start.elapsed().as_secs_f64() * 1000.0;
        veil.paint(gpu, &cloth, &trim, light, grains)?;
        let (size, pixels) = veil.read(gpu)?;
        let path = format!("{}-{way}-{n}.bmp", name.display());
        Trial::save(Path::new(&path), size, &pixels);
    }
    let each = spent / f64::from(last + 1);
    let layer = flight.layer();
    eprintln!("Окна: полёт {way}, точек {count}, слой {layer:?}, счёт кадра {each:.2} мс");
    Ok(())
}
