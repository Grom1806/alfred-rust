//! Главная кнопка окна, ползунок, ссылка, закладки, строка списка.

use super::icons::ripple;
use super::{Id, Rect, Side, Style, Touch, Ui, mix};

/// Ползунок: откуда, докуда, где стоит и где на нём метка.
#[derive(Clone, Copy, Debug)]
pub struct SliderAsk<'a> {
    /// Как он называется.
    pub name: &'a str,
    /// Самое маленькое значение.
    pub low: f32,
    /// Самое большое.
    pub high: f32,
    /// Где стоит.
    pub at: f32,
    /// Обычное значение, под ним маленькая точка.
    pub usual: Option<f32>,
}

impl Ui<'_> {
    /// Главная кнопка окна: тёмная, во всю ширину, вокруг слова точки. Они спят мелкими, а под рукой
    /// вспухают. `swell` говорит, насколько точка в этом месте вспухла сама, от 0 до 1. Нажать могли и
    /// рядом с кнопкой, поэтому `touch` приходит готовым.
    pub fn grainy(
        &mut self,
        id: Id,
        place: Rect,
        name: &str,
        touch: Touch,
        swell: impl Fn([f32; 2]) -> f32,
    ) {
        const STEP: f32 = 7.4;
        let push = self.spring(id, f32::from(touch.is_held()), 26.0);
        let place = place.shrink(push);
        self.fill(place, 14.0, self.look.ink);
        let style = Style::new(16.0).strong();
        self.line_in(name, style.side(Side::Middle), place, self.look.paper);
        let [wide, _] = self.measure(name, style, place.w);
        let free = wide / 2.0 + 14.0;
        let [middle, y] = place.center();
        let across = ((place.w / 2.0 - 12.0) / STEP) as i32;
        let (sleep, awake) = (self.look.soft, self.look.live);
        for col in -across..=across {
            for down in -2..=2 {
                let at = [middle + col as f32 * STEP, y + down as f32 * STEP];
                if (at[0] - middle).abs() < free {
                    continue;
                }
                let far = (at[0] - touch.at[0]).hypot(at[1] - touch.at[1]);
                let near = (-(far / 34.0).powi(2)).exp() * touch.warm;
                let swell = near.max(swell(at));
                let ink = sleep.mix(awake, (swell - 0.45).max(0.0) * 1.8);
                self.dot(at, 0.85 + swell * 1.9, ink);
            }
        }
    }

    /// Куда отходит точка, стоящая в `at`: ближе `reach` к пальцу они расступаются.
    pub fn parted(&self, at: [f32; 2], reach: f32, touch: Touch) -> [f32; 2] {
        let (dx, dy) = (at[0] - touch.at[0], at[1] - touch.at[1]);
        let far = dx.hypot(dy) + 0.1;
        if touch.warm <= 0.0 || far >= reach || !self.may_move() {
            return at;
        }
        let push = (1.0 - far / reach).powi(2) * reach * 0.4 * touch.warm;
        [at[0] + dx / far * push, at[1] + dy / far * push]
    }

    /// Ползунок. Пройденное срослось в сплошную черту, впереди ждут мелкие точки, под пальцем они
    /// вспухают. Отвечает новым значением, если его сдвинули.
    pub fn slider(&mut self, id: Id, place: Rect, ask: &SliderAsk) -> Option<f32> {
        const STEP: f32 = 6.4;
        let touch = self.button(id, place);
        let (left, right) = (place.x + 9.0, place.right() - 9.0);
        let y = place.center()[1];
        let span = ask.high - ask.low;
        let mut at = ((ask.at - ask.low) / span).clamp(0.0, 1.0);
        let mut moved = None;
        // Быстрое касание приходит целиком в одном кадре: и взяли, и отпустили.
        if touch.is_held() {
            at = ((touch.at[0] - left) / (right - left)).clamp(0.0, 1.0);
            moved = Some(ask.low + span * at);
        }
        if self.hands.is_walked(id) {
            let step = f32::from(self.take_key(super::Key::Right))
                - f32::from(self.take_key(super::Key::Left));
            if step != 0.0 {
                at = (at + step * 0.05).clamp(0.0, 1.0);
                moved = Some(ask.low + span * at);
            }
        }
        let swell = self.spring(
            Id("swell", id.0.len() * 64 + id.1),
            f32::from(touch.is_held()),
            12.0,
        );
        let x = mix(left, right, at);
        let (ink, pale, live) = (self.look.ink, self.look.rail, self.look.live);
        if x > left + 1.0 {
            self.line([left, y], [x, y], 3.2, ink);
        }
        let count = ((right - left) / STEP).round().max(1.0);
        for i in 0..=count as usize {
            let px = mix(left, right, i as f32 / count);
            let near = (-(px - x).powi(2) / 520.0).exp() * swell;
            if px < x {
                self.dot([px, y], 1.6 + near * 2.4, ink);
            } else {
                self.dot([px, y], 1.25 + near * 2.2, pale);
            }
        }
        self.dot([x, y], 6.2 + swell * 2.6 + touch.warm * 0.6, live);
        if let Some(usual) = ask.usual {
            let px = mix(left, right, (usual - ask.low) / span);
            self.dot([px, y + 10.0], 1.5, self.look.soft);
        }
        moved
    }

    /// Выбрана ли эта вещь клавишами.
    pub fn is_chosen(&self, id: Id) -> bool {
        self.hands.is_chosen(id)
    }

    /// Слова, которые можно нажать: под ними строка точек. Отвечает, нажали ли, и ширину.
    pub fn link(&mut self, id: Id, at: [f32; 2], text: &str, size: f32) -> (bool, f32) {
        let style = Style::new(size);
        let [wide, high] = self.measure(text, style, 600.0);
        let place = Rect::new(at[0], at[1], wide, high + 9.0);
        let touch = self.button(id, place.inset(-4.0, -5.0));
        let ink = self.look.ink.mix(self.look.accent, touch.warm);
        self.words(text, style, Rect::new(at[0], at[1], wide + 2.0, high), ink);
        self.dotted(at[0], at[0] + wide, at[1] + high + 4.0, ink);
        (touch.clicked, wide)
    }

    /// Строка мелких точек.
    pub fn dotted(&mut self, from: f32, to: f32, y: f32, ink: super::Ink) {
        const STEP: f32 = 4.4;
        let count = ((to - from) / STEP).round().max(1.0);
        for i in 0..=count as usize {
            self.dot([mix(from, to, i as f32 / count), y], 0.95, ink);
        }
    }

    /// Закладки в ряд; под открытой живая черта. Отвечает той, которую нажали.
    pub fn tabs(
        &mut self,
        id: &'static str,
        at: [f32; 2],
        names: &[&str],
        open: usize,
    ) -> Option<usize> {
        let mut x = at[0];
        let mut asked = None;
        let mut mark = [x, x];
        for (n, name) in names.iter().enumerate() {
            let style = Style::new(15.0);
            let style = if n == open { style.strong() } else { style };
            let [wide, high] = self.measure(name, Style::new(15.0).strong(), 300.0);
            let place = Rect::new(x, at[1], wide, high);
            let touch = self.button(Id(id, n), place.inset(-6.0, -8.0));
            let ink = if n == open {
                self.look.ink
            } else {
                self.look.soft.mix(self.look.ink, touch.warm)
            };
            self.words(
                name,
                style,
                Rect {
                    w: wide + 4.0,
                    ..place
                },
                ink,
            );
            if n == open {
                mark = [x, x + wide];
            }
            if touch.clicked && n != open {
                asked = Some(n);
            }
            x += wide + 20.0;
        }
        let from = self.spring(Id(id, 900), mark[0], 18.0);
        let to = self.spring(Id(id, 901), mark[1], 18.0);
        let y = at[1] + 27.0;
        self.line([from + 1.5, y], [to - 1.5, y], 3.0, self.look.live);
        asked
    }

    /// Строка списка: под указателем подсвечена. Отвечает, нажали ли.
    pub fn row(&mut self, id: Id, place: Rect, open: bool) -> bool {
        if !self.sees(place) {
            return false;
        }
        let touch = self.button(id, place);
        let on = if open { 0.75 } else { 0.0 };
        self.fill(place, 10.0, self.look.mint.faded(touch.warm.max(on)));
        touch.clicked
    }

    /// Насколько точка крупнее, пока по рисунку под рукой пробегает волна. `along` от 0 до 1.
    pub fn wave_over(&self, warm: f32, along: f32) -> f32 {
        ripple(warm * 1.8 - along * 0.8)
    }
}
