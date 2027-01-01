//! Рисунок объектами, выученными инструментами.
//!
//! Замкнутая форма: контур кистью (или готовой фигурой), внутрь заливка, а чего заливка не
//! достала, докрывается кистью. Всё считается на своём листе-двойнике: по нему видно, на какие
//! куски фон делит форму, куда щёлкнуть и не утечёт ли краска наружу. Без опытов заливка и фигуры
//! неизвестны, и то же рисуется одной кистью: дольше и беднее.

use super::effect::Effect;
use super::objects::Picture;
use super::shapes::{MIN_READY, Pixel, Px, Rows, Scale, Shape, next_batch};
use super::spread::{Mask, Spot, gap};
use super::studio::{Studio, Took, halted, pull};
use super::toolbox::Toolbox;
use crate::brush::Brushes;
use crate::canvas::Bitmap;
use crate::plan::{CanvasRect, ScreenPt};
use crate::run::{Stop, Visible, end_visible};
use crate::scene::Rgb;

/// Кусок меньше этого, пикселей, заливать щелчком не стоит: кисть быстрее.
const MIN_FILL: usize = 160;
/// Щелчков на один кусок, если заливка не легла.
const FILL_TRIES: usize = 2;
/// Щелчков заливки на один объект, не больше.
const MAX_CLICKS: usize = 10;
/// Каждый какой мазок сверяется с экраном.
const CHECK_EVERY: usize = 12;
/// Столько сверок подряд без нужного цвета: дальше была бы порча листа.
const MAX_UNSEEN: usize = 3;
/// Непокрытых пикселей меньше этого в форме не видно.
const CRUMBS: usize = 6;
/// Пауза между порциями движения, мс.
const PAUSE_MS: u64 = 4;

/// Что вышло.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Done {
    /// Объектов нарисовано.
    pub objects: usize,
    /// Мазков кистью.
    pub strokes: usize,
    /// Щелчков заливки.
    pub fills: usize,
    /// Готовых фигур программы.
    pub shapes: usize,
    /// Смен краски.
    pub colors: usize,
    /// Сколько раз заливка повела себя не по расчёту.
    pub leaks: usize,
}

/// Рисующий.
pub struct Craft<'a> {
    studio: &'a mut dyn Studio,
    known: &'a mut Toolbox,
    brushes: Brushes,
    rect: CanvasRect,
    /// Лист, каким он должен быть сейчас.
    twin: Bitmap,
    /// Толщина контуров.
    edge: u8,
    tool: Option<Box<str>>,
    color: Option<Rgb>,
    width: Option<u8>,
    done: Done,
    unseen: usize,
    /// Сколько щелчков заливки подряд легли не так.
    missed: usize,
}

impl<'a> Craft<'a> {
    /// Рисующий на листе `rect`. `brushes` — измеренные кисти, если в `known` их нет. `None`: кисти
    /// или снимка листа нет.
    pub fn new(
        studio: &'a mut dyn Studio,
        known: &'a mut Toolbox,
        brushes: Option<Brushes>,
        rect: CanvasRect,
    ) -> Option<Self> {
        let brushes = brushes.unwrap_or_else(|| known.brushes());
        if brushes.sizes.is_empty() || known.that(Effect::Free).is_none() || !rect.usable() {
            return None;
        }
        let twin = studio.io().grab(rect)?;
        Some(Self {
            studio,
            known,
            brushes,
            rect,
            twin,
            edge: 0,
            tool: None,
            color: None,
            width: None,
            done: Done::default(),
            unseen: 0,
            missed: 0,
        })
    }

    /// Нарисовать. Объекты ложатся по порядку; одинаковый цвет берётся сразу для всех, кто никого
    /// не перекроет раньше времени.
    ///
    /// # Errors
    /// [`Stop`]: вмешался хозяин, ушло окно, отмена, программа молчит, инструмент не взялся.
    pub fn draw(&mut self, picture: &Picture) -> Result<Done, Stop> {
        let scale = Scale {
            w: self.rect.width(),
            h: self.rect.height(),
            brushes: &self.brushes,
        };
        let mut queue: Vec<Shape> = picture
            .objects
            .iter()
            .filter_map(|o| scale.shape(o))
            .collect();
        self.edge = scale.outline();
        while !queue.is_empty() {
            let batch = next_batch(&mut queue);
            self.batch(&batch)?;
        }
        Ok(self.done)
    }

    /// Легло ли на лист хоть что-нибудь из рисунка.
    #[must_use]
    pub const fn began(&self) -> bool {
        self.done.strokes + self.done.fills > 0
    }

    /// Лист, каким он должен быть: для показа расчёта.
    #[must_use]
    pub const fn twin(&self) -> &Bitmap {
        &self.twin
    }

    /// Взять инструмент, краску и толщину, если их ещё нет в руке.
    fn hold(&mut self, tool: &str, color: Rgb, width: Option<u8>) -> Result<(), Stop> {
        if let Some(stop) = halted(self.studio) {
            return Err(stop);
        }
        if self.color != Some(color) {
            if !self.studio.color(color) {
                return Err(halted(self.studio).unwrap_or(Stop::Tool));
            }
            self.color = Some(color);
            self.tool = None;
            self.done.colors += 1;
        }
        if self.tool.as_deref() != Some(tool) {
            if self.studio.take(tool) != Took::Yes {
                return Err(halted(self.studio).unwrap_or(Stop::Tool));
            }
            self.tool = Some(tool.into());
        }
        if let Some(px) = width.filter(|w| self.width != Some(*w)) {
            let ok = self
                .brushes
                .value_of(px)
                .is_some_and(|v| self.studio.width(v));
            if !ok {
                return Err(halted(self.studio).unwrap_or(Stop::Tool));
            }
            self.width = Some(px);
        }
        Ok(())
    }

    /// Снимок листа, когда программа дорисовала. Двойник дальше такой же.
    pub fn shot(&mut self) -> Option<Bitmap> {
        self.studio.io().pause_ms(120);
        self.twin = self.studio.io().grab(self.rect)?;
        Some(self.twin.clone())
    }

    fn named(&self, effect: Effect) -> Option<Box<str>> {
        self.known.that(effect).map(|t| t.name.clone())
    }

    fn on_screen(&self, p: Px) -> ScreenPt {
        self.rect.clamp(ScreenPt {
            x: self.rect.left + p.0,
            y: self.rect.top + p.1,
        })
    }

    /// Мазок кистью и то же на двойнике.
    fn stroke(&mut self, line: &[Px], color: Rgb, size: u8) -> Result<(), Stop> {
        let Some(pen) = self.named(Effect::Free) else {
            return Err(Stop::Tool);
        };
        self.hold(&pen, color, Some(size))?;
        let mut pts: Vec<ScreenPt> = line.iter().map(|p| self.on_screen(*p)).collect();
        let Some(&last) = pts.last() else {
            return Ok(());
        };
        if pts.len() == 1 {
            pts.push(last);
        }
        pull(self.studio, &pts, PAUSE_MS)?;
        // Точка прижата к листу так же, как на экране.
        let twin: Vec<(f32, f32)> = pts
            .iter()
            .map(|p| ((p.x - self.rect.left) as f32, (p.y - self.rect.top) as f32))
            .collect();
        self.twin
            .stroke(&twin, color, size, size <= self.brushes.square_max);
        self.done.strokes += 1;
        if self.done.strokes.is_multiple_of(CHECK_EVERY) {
            match end_visible(self.studio.io(), last, color) {
                Visible::Proven => self.unseen = 0,
                Visible::Unreadable => {}
                Visible::No => {
                    self.unseen += 1;
                    if self.unseen >= MAX_UNSEEN {
                        return Err(Stop::Tool);
                    }
                }
            }
        }
        Ok(())
    }

    /// Все объекты одного цвета: контуры, потом заливка, потом докрыть кистью.
    fn batch(&mut self, batch: &[Shape]) -> Result<(), Stop> {
        let fill = self.named(Effect::Fill);
        for s in batch {
            match &s.form {
                Pixel::Open(line, size) => self.stroke(line, s.color, *size)?,
                Pixel::Closed {
                    edge: line, frame, ..
                } => self.contour(line, *frame, s.color)?,
                Pixel::Ready(name, a, b) => self.ready(name, *a, *b, s.color)?,
            }
            self.done.objects += 1;
        }
        if let Some(fill) = fill {
            for s in batch {
                // Раз за разом ложится не так: это не заливка, дальше одной кистью.
                if let Pixel::Closed { rows, .. } = &s.form
                    && self.missed < MAX_UNSEEN
                {
                    self.pour(&fill, rows, s.color)?;
                }
            }
        }
        for s in batch {
            if let Pixel::Closed { rows, .. } = &s.form {
                self.cover(rows, s.color)?;
            }
        }
        Ok(())
    }

    /// Контур замкнутой формы: инструментом программы, если он рисует ровно эту форму и чисто.
    fn contour(
        &mut self,
        line: &[Px],
        frame: Option<(Px, Px, Effect)>,
        color: Rgb,
    ) -> Result<(), Stop> {
        let own = frame.and_then(|(a, b, effect)| {
            let t = self.known.that(effect).filter(|t| t.clean)?;
            Some((a, b, t.name.clone()))
        });
        let Some((a, b, tool)) = own else {
            return self.stroke(line, color, self.edge);
        };
        self.hold(&tool, color, None)?;
        self.sweep(a, b)?;
        // Отпустить фигуру: взять кисть. Как она легла на самом деле, видно по снимку.
        if let Some(pen) = self.named(Effect::Free) {
            self.hold(&pen, color, None)?;
        }
        self.done.shapes += 1;
        self.look()
    }

    /// Протянуть рамку.
    fn sweep(&mut self, a: Px, b: Px) -> Result<(), Stop> {
        let n = 6;
        let pts: Vec<ScreenPt> = (0..=n)
            .map(|i| self.on_screen((a.0 + (b.0 - a.0) * i / n, a.1 + (b.1 - a.1) * i / n)))
            .collect();
        pull(self.studio, &pts, PAUSE_MS)
    }

    /// Готовая фигура программы: рамка, отпустить, залить середину.
    fn ready(&mut self, name: &str, a: Px, b: Px, color: Rgb) -> Result<(), Stop> {
        let real = self
            .known
            .tools
            .iter()
            .any(|t| *t.name == *name && t.effect == Effect::Ready);
        // Мозг назвал то, чего нет: такую фигуру пропускаем, выдумывать за него нечего.
        if !real || b.0 - a.0 < MIN_READY || b.1 - a.1 < MIN_READY {
            return Ok(());
        }
        self.hold(name, color, None)?;
        self.sweep(a, b)?;
        if let Some(pen) = self.named(Effect::Free) {
            self.hold(&pen, color, None)?;
        }
        self.done.shapes += 1;
        self.look()?;
        let rows: Rows = (a.1.max(0)..=b.1).map(|y| (y, a.0.max(0), b.0)).collect();
        let mid = ((a.0 + b.0) / 2, (a.1 + b.1) / 2);
        let Some(fill) = self.named(Effect::Fill) else {
            return Ok(());
        };
        let mask = Mask::new(&rows, &self.twin);
        if let Some(spot) = Spot::around(&self.twin, mid, &mask, color, self.known.fill_gap) {
            self.click(&fill, spot, color)?;
        }
        Ok(())
    }

    /// Снять настоящий лист: двойник дальше такой же.
    fn look(&mut self) -> Result<(), Stop> {
        self.studio.io().pause_ms(60);
        self.twin = self.studio.io().grab(self.rect).ok_or(Stop::Io)?;
        Ok(())
    }

    /// Залить щелчками куски формы, которые краска не покинет.
    fn pour(&mut self, fill: &str, rows: &Rows, color: Rgb) -> Result<(), Stop> {
        let area: i32 = rows.iter().map(|r| r.2 - r.1 + 1).sum();
        if (area as usize) < MIN_FILL {
            return Ok(());
        }
        let mask = Mask::new(rows, &self.twin);
        let mut looked = vec![false; self.twin.px.len()];
        let mut spots: Vec<Spot> = Vec::new();
        for &(y, a, b) in rows {
            for x in a..=b {
                let i = y as usize * self.twin.w + x as usize;
                if looked[i] || self.twin.px[i] == color {
                    continue;
                }
                looked[i] = true;
                let Some(spot) =
                    Spot::around(&self.twin, (x, y), &mask, color, self.known.fill_gap)
                else {
                    // Весь этот кусок негоден: остальные его точки не проверяем заново.
                    mask.blot(&self.twin, &mut looked, (x, y));
                    continue;
                };
                for &d in &spot.dots {
                    looked[d] = true;
                }
                if spot.dots.len() >= MIN_FILL {
                    spots.push(spot);
                }
            }
        }
        spots.sort_by_key(|s| std::cmp::Reverse(s.dots.len()));
        spots.truncate(MAX_CLICKS);
        for spot in spots {
            if !self.click(fill, spot, color)? {
                break;
            }
        }
        Ok(())
    }

    /// Щёлкнуть заливкой и убедиться, что она легла где надо. `false`: вышло иначе, лист снят
    /// заново, и заливать этот объект дальше не надо.
    fn click(&mut self, fill: &str, spot: Spot, color: Rgb) -> Result<bool, Stop> {
        let w = self.twin.w;
        let marks = spot.marks(w);
        let mut landed = false;
        for &at in marks.iter().take(FILL_TRIES) {
            self.hold(fill, color, None)?;
            let p = self.on_screen(at);
            pull(self.studio, &[p], PAUSE_MS)?;
            self.done.fills += 1;
            // Одна точка под щелчком нужного цвета и у кисти: заливка видна по дальним.
            landed = marks.iter().all(|m| {
                let p = self.on_screen(*m);
                !matches!(end_visible(self.studio.io(), p, color), Visible::No)
            });
            if landed {
                break;
            }
            // Заливка могла выпасть из руки: берём её заново и щёлкаем в другом месте.
            self.tool = None;
        }
        // Сторожа: точки того же фона снаружи формы. Перекрасились — краска утекла.
        let guards = self.guards(&spot);
        let leaked = guards.iter().find(|g| {
            let p = self.on_screen(**g);
            self.studio.io().pixel(p.x, p.y) == Some(color)
        });
        self.missed += 1;
        if let Some(g) = leaked {
            self.done.leaks += 1;
            // Программа приняла за один цвет больше, чем мы думали: запоминаем.
            let there = self.twin.at(g.0 as usize, g.1 as usize);
            self.known.fill_gap = self
                .known
                .fill_gap
                .max(gap(there, spot.from).saturating_add(4))
                .max(gap(color, spot.from));
            if !self.studio.undo() {
                return Err(halted(self.studio).unwrap_or(Stop::Tool));
            }
            self.look()?;
            return Ok(false);
        }
        if !landed {
            self.done.leaks += 1;
            self.look()?;
            return Ok(false);
        }
        self.missed = 0;
        for i in spot.dots {
            self.twin.px[i] = color;
        }
        Ok(true)
    }

    /// До восьми точек листа вокруг куска, которые заливка тронуть не должна.
    fn guards(&self, spot: &Spot) -> Vec<Px> {
        let w = self.twin.w as i32;
        let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, 0, 0);
        for &i in &spot.dots {
            let (x, y) = (i as i32 % w, i as i32 / w);
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
        }
        let (mx, my) = ((x0 + x1) / 2, (y0 + y1) / 2);
        let out = 8;
        [
            (x0 - out, my),
            (x1 + out, my),
            (mx, y0 - out),
            (mx, y1 + out),
            (x0 - out, y0 - out),
            (x1 + out, y0 - out),
            (x0 - out, y1 + out),
            (x1 + out, y1 + out),
        ]
        .into_iter()
        .filter(|p| {
            p.0 > 1
                && p.1 > 1
                && p.0 < w - 2
                && p.1 < self.twin.h as i32 - 2
                && self.twin.at(p.0 as usize, p.1 as usize) != self.color.unwrap_or(Rgb(0, 0, 0))
        })
        .collect()
    }

    /// Докрыть кистью всё, что внутри формы ещё не того цвета: от толстой к тонкой, не выходя за
    /// край.
    fn cover(&mut self, rows: &Rows, color: Rgb) -> Result<(), Stop> {
        let sizes = self.brushes.widths();
        let thinnest = sizes.last().copied().unwrap_or(1);
        let mask = Mask::new(rows, &self.twin);
        for size in sizes {
            let left = rows
                .iter()
                .flat_map(|&(y, a, b)| (a..=b).map(move |x| (x, y)))
                .filter(|p| self.twin.at(p.0 as usize, p.1 as usize) != color)
                .count();
            if left <= CRUMBS {
                return Ok(());
            }
            // Толстая кисть ради горстки точек не нужна.
            if size != thinnest && left < usize::from(size) * usize::from(size) {
                continue;
            }
            for line in mask.runs(&self.twin, color, i32::from(size), size == thinnest) {
                self.stroke(&line, color, size)?;
            }
        }
        Ok(())
    }
}
