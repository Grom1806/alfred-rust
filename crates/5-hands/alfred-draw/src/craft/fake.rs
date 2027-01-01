//! Поддельная программа с листом: инструменты под чужими подписями, у каждого своё поведение.

use crate::canvas::Bitmap;
use crate::plan::{CanvasRect, ScreenPt};
use crate::run::{DrawIo, Stop};
use crate::scene::Rgb;

use super::effect::oval;
use super::studio::{Studio, Took};

pub(super) const SHEET: CanvasRect = CanvasRect {
    left: 100,
    top: 200,
    right: 1100,
    bottom: 760,
};

pub(super) struct Fake {
    pub sheet: Bitmap,
    undo: Vec<Bitmap>,
    tools: Vec<&'static str>,
    tool: &'static str,
    color: Rgb,
    width: i32,
    path: Vec<(i32, i32)>,
    moved: bool,
    /// При взятии этого инструмента возвращается хозяин и двигает лист.
    pub(super) owner_at: Option<&'static str>,
    owner: bool,
    pub taken: Vec<Box<str>>,
    /// Сколько щелчков заливки программа ещё сделает прежней кистью.
    pub(super) slips: usize,
}

impl Fake {
    pub(super) fn new(tools: &[&'static str]) -> Self {
        Self {
            sheet: Bitmap::white(SHEET.width() as usize, SHEET.height() as usize),
            undo: Vec::new(),
            tools: tools.to_vec(),
            tool: "",
            color: Rgb(0, 0, 0),
            width: 5,
            path: Vec::new(),
            moved: false,
            owner_at: None,
            owner: false,
            taken: Vec::new(),
            slips: 0,
        }
    }

    fn line(&mut self, pts: &[(i32, i32)], size: u8) {
        let pts: Vec<(f32, f32)> = pts.iter().map(|p| (p.0 as f32, p.1 as f32)).collect();
        self.sheet.stroke(&pts, self.color, size, size <= 4);
    }

    fn flood(&mut self, at: (i32, i32)) {
        let (w, h) = (self.sheet.w as i32, self.sheet.h as i32);
        let from = self.sheet.at(at.0 as usize, at.1 as usize);
        let mut todo = vec![at];
        while let Some((x, y)) = todo.pop() {
            if x < 0 || y < 0 || x >= w || y >= h {
                continue;
            }
            let i = (y * w + x) as usize;
            if self.sheet.px[i] != from || from == self.color {
                continue;
            }
            self.sheet.px[i] = self.color;
            todo.extend([(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)]);
        }
    }

    fn apply(&mut self) {
        let path = std::mem::take(&mut self.path);
        let (Some(&a), Some(&b)) = (path.first(), path.last()) else {
            return;
        };
        let before = self.sheet.clone();
        let size = u8::try_from(self.width).unwrap_or(1).max(1);
        match self.tool {
            "грифель" => self.line(&path, size),
            "прямая" => self.line(&[a, b], 5),
            "короб" => self.line(&[a, (b.0, a.1), b, (a.0, b.1), a], 5),
            "круг" => self.line(&oval(a, b), 5),
            "треуг" => self.line(
                &[
                    (i32::midpoint(a.0, b.0), a.1),
                    b,
                    (a.0, b.1),
                    (i32::midpoint(a.0, b.0), a.1),
                ],
                5,
            ),
            "ведро" if self.slips > 0 => {
                self.slips -= 1;
                self.line(&[a, a], size);
            }
            "ведро" | "залить цветом" => self.flood(a),
            "лупа" => self.moved = true,
            _ => {}
        }
        if self.sheet != before {
            self.undo.push(before);
        }
    }
}

fn local(p: ScreenPt) -> (i32, i32) {
    (p.x - SHEET.left, p.y - SHEET.top)
}

impl crate::paint::Screen for Fake {
    fn pixel(&mut self, x: i32, y: i32) -> Option<Rgb> {
        let (x, y) = local(ScreenPt { x, y });
        (x >= 0 && y >= 0 && x < SHEET.width() && y < SHEET.height())
            .then(|| self.sheet.at(x as usize, y as usize))
    }
    fn window_rect(&mut self, _: alfred_domain::WindowRef) -> Option<CanvasRect> {
        Some(SHEET)
    }
    fn foreground(&mut self) -> Option<alfred_domain::WindowRef> {
        None
    }
    fn grab(&mut self, _: CanvasRect) -> Option<Bitmap> {
        Some(self.sheet.clone())
    }
}

impl DrawIo for Fake {
    fn press(&mut self, p: ScreenPt) -> bool {
        self.path = vec![local(p)];
        true
    }
    fn drag(&mut self, pts: &[ScreenPt]) -> bool {
        self.path.extend(pts.iter().map(|p| local(*p)));
        true
    }
    fn release(&mut self) {
        self.apply();
    }
    fn interrupted(&mut self) -> Option<Stop> {
        self.owner.then_some(Stop::Owner)
    }
    fn pause_ms(&mut self, _: u64) {}
}

impl Studio for Fake {
    fn io(&mut self) -> &mut dyn DrawIo {
        self
    }
    fn tools(&mut self) -> Vec<Box<str>> {
        self.tools.iter().map(|t| (*t).into()).collect()
    }
    fn take(&mut self, name: &str) -> Took {
        self.taken.push(name.into());
        if self.owner_at == Some(name) {
            (self.owner, self.moved) = (true, true);
        }
        match self.tools.iter().find(|t| **t == name) {
            Some(t) => {
                self.tool = t;
                Took::Yes
            }
            None => Took::No,
        }
    }
    fn healthy(&mut self) -> bool {
        true
    }
    fn own_front(&mut self) -> bool {
        true
    }
    fn width(&mut self, value: i32) -> bool {
        self.width = value;
        true
    }
    fn undo(&mut self) -> bool {
        if let Some(old) = self.undo.pop() {
            self.sheet = old;
        }
        true
    }
    fn color(&mut self, c: Rgb) -> bool {
        self.color = c;
        true
    }
    fn sheet_in_place(&mut self) -> bool {
        !self.moved
    }
    fn show(&mut self, _: &str, _: &Bitmap) {}
    fn note(&mut self, _: &str) {}
    fn cancelled(&self) -> bool {
        false
    }
}
