//! Своё окно: Альфред собирает его по просьбе хозяина из готовых живых частей.

mod bars;
mod clock;
mod count;
mod flow;
mod keep;
mod knobs;
mod list;
pub(crate) mod loose;
mod number;
mod picture;
mod piece;
mod plan;
mod read;
mod rows;
mod table;
mod tell;
#[cfg(test)]
mod tests;
mod time;
mod watch;
mod words;

pub use plan::Plan;

use serde_json::{Value, json};

use crate::body::{Body, Manner};
use crate::deed::{Deeds, Outcome};
use crate::kit::dress::Dress;
use crate::kit::{Key, Rect, Ui};
use crate::line::{Open, Order, Say};
use crate::look::{Look, Palette};
use crate::store::Store;
use flow::{Flow, Part};
use keep::Kept;
use piece::Desk;
use plan::Block;

/// Насколько здешнее время впереди Гринвича, в секундах.
type Offset = fn() -> f64;

/// Столько секунд после первой перемены окно ждёт, прежде чем записать: пишут буква за буквой.
const LATER: f64 = 1.5;

/// Размер, в котором видно и описанное, и сделанное хозяином.
fn guess(plan: &Plan, parts: Vec<Part>, paint: &Palette) -> [f32; 2] {
    let mut flow = Flow::new(&plan.blocks, &plan.name);
    flow.recall(parts, None);
    flow.size(paint)
}

/// Своё окно.
pub struct Own {
    plan: Plan,
    flow: Flow,
    /// Что хозяин сделал в частях, которых в описании больше нет.
    lost: Vec<Part>,
    desk: Desk,
    size: [f32; 2],
    /// Размер хозяин поставил сам, и сам же его меняет.
    led: bool,
    look: Look,
    paint: Palette,
    dress: Dress,
    now: f64,
    /// Когда записать.
    due: Option<f64>,
    /// Каким окно знает Альфред.
    told: Vec<Block>,
}

impl Own {
    /// Собрать по описанию и вспомнить, что хозяин в этом окне уже делал.
    pub fn new(plan: Plan, look: Look, store: &Store, offset: Offset) -> Self {
        let mut kept = Kept::read(store, &plan.name);
        if let Some(seen) = plan.seen.as_ref().filter(|_| !kept.blocks.is_null()) {
            // Правили закрытое окно: сверяем с тем, каким его видели.
            let was = Plan::of(plan.name.clone(), kept.blocks.clone());
            let mut old = Flow::new(&was.blocks, &was.name);
            let lost = old.recall(kept.parts, None);
            old.hear(Flow::new(seen, &was.name));
            kept.parts = old.kept(0.0);
            kept.parts.extend(lost);
        }
        let mut size = plan.size;
        let plan = if plan.is_empty() {
            // Попросили просто открыть: окно такое, каким его оставили, а новое это чистый лист.
            let blocks = if kept.blocks.is_null() {
                json!([{ "note": "" }])
            } else {
                kept.blocks
            };
            size = size.or(kept.size);
            Plan {
                size: plan.size,
                bad: plan.bad,
                ..Plan::of(plan.name, blocks)
            }
        } else {
            plan
        };
        let paint = look.palette();
        let size = size.unwrap_or_else(|| guess(&plan, kept.parts.clone(), &paint));
        let mut flow = Flow::new(&plan.blocks, &plan.name);
        let lost = flow.recall(kept.parts, None);
        let mut own = Self {
            told: Vec::new(),
            flow,
            lost,
            desk: Desk {
                says: Vec::new(),
                touched: false,
                grown: false,
                seek: None,
                name: plan.name.clone(),
                offset,
            },
            size,
            led: kept.led,
            paint,
            look,
            dress: Dress::default(),
            now: 0.0,
            // Новое окно записывается сразу: упадёт программа, и вернётся оно, а не чистый лист.
            due: Some(0.0),
            plan,
        };
        own.tell();
        own
    }

    /// Чего в описании не понято и каким окно стало: мозг поправит себя, а окно работает и так.
    fn tell(&mut self) {
        self.desk.says.extend(self.plan.skipped());
        let inside = self.flow.inside(self.now);
        if inside != self.told {
            self.told = inside;
            self.desk.says.push(Say::Inside {
                name: self.plan.name.clone(),
                blocks: self.inside(),
            });
        }
    }

    /// Звенело, а теперь нет: таймер погасили здесь, рукой или словами, и звуку пора замолчать.
    fn calm(&mut self, rang: bool) {
        if rang && !self.flow.rings() {
            self.desk.says.push(Say::Heard);
        }
    }

    /// Окно в том виде, в каком его знает Альфред.
    fn inside(&self) -> Value {
        self.told.iter().map(Block::told).collect()
    }

    /// То же окно по новому описанию.
    fn update(&mut self, plan: Plan) {
        if let Some(size) = plan.size {
            self.size = size;
        }
        if plan.is_empty() {
            // Попросили только показать: оно уже такое, как надо.
            return;
        }
        let rang = self.flow.rings();
        let mut flow = Flow::new(&plan.blocks, &plan.name);
        let mut old = std::mem::take(&mut self.flow);
        if let Some(seen) = &plan.seen {
            old.hear(Flow::new(seen, &plan.name));
        }
        let mut parts = flow.follow(old, self.now);
        // Часть, которую описание однажды потеряло, могла вернуться.
        self.lost = flow.recall(std::mem::take(&mut self.lost), Some(self.now));
        self.lost.append(&mut parts);
        self.flow = flow;
        self.plan = plan;
        self.calm(rang);
        self.grow();
        self.due.get_or_insert(self.now + LATER);
        self.tell();
    }

    /// Содержимого стало больше, чем помещается: окно подрастает, а не прячет новое под край. Назван
    /// размер в описании или поставил его сам хозяин, и окно прокручивается.
    fn grow(&mut self) -> bool {
        if self.led || self.plan.size.is_some() {
            return false;
        }
        let asked = guess(&self.plan, self.flow.kept(self.now), &self.paint);
        let is_small = self
            .size
            .iter()
            .zip(asked)
            .any(|(side, asked)| asked > *side);
        for (side, asked) in self.size.iter_mut().zip(asked) {
            *side = side.max(asked);
        }
        is_small
    }

    /// Размер хозяин поставил сам: окно открывается таким, каким он его оставил, а не по содержимому.
    pub fn is_led(&self) -> bool {
        self.led
    }

    fn save(&mut self, now: f64, store: &Store) {
        self.due = None;
        self.tell();
        let parts = self.flow.kept(now);
        let window = (self.size, self.led);
        Kept::new(&self.plan, window, parts, &self.lost, self.inside()).write(store);
    }
}

impl Body for Own {
    fn manner(&self) -> Manner {
        Manner {
            size: self.size,
            least: [300.0, 220.0],
            quiet: false,
            private: false,
        }
    }

    fn name(&self) -> &str {
        &self.plan.name
    }

    fn title(&self) -> String {
        let name = &self.plan.name;
        match self.flow.brief(self.now) {
            Some(brief) => format!("{brief} · {name}"),
            None => name.clone(),
        }
    }

    fn paint(&self) -> Palette {
        self.paint.clone()
    }

    /// Знак говорит, что в окне главное.
    fn sign(&self, ui: &mut Ui<'_>, at: [f32; 2]) {
        const STEP: f32 = 4.0;
        let rows: [&[u8; 5]; 5] = match self.flow.main() {
            "list" => [b"r.###", b".....", b"#.###", b".....", b"#.###"],
            "timer" | "watch" | "clock" => [b".###.", b"#.r.#", b"#.r.#", b"#...#", b".###."],
            "count" => [b"###.#", b".....", b"##.##", b".....", b"r.###"],
            "number" | "bars" => [b"....r", b"..#.#", b"..#.#", b"#.#.#", b"#.#.#"],
            "table" => [b"#####", b".....", b"#.#.#", b"#.#.#", b"#.#.r"],
            "buttons" | "slider" | "choice" => [b"##r##", b".....", b"#o###", b".....", b"###o#"],
            "picture" => [b".#.#.", b"#####", b"#####", b".###.", b"..r.."],
            _ => [b"#####", b".....", b"#####", b".....", b"##r.."],
        };
        for (y, row) in rows.into_iter().enumerate() {
            for (x, sign) in row.iter().enumerate() {
                let (r, ink) = match sign {
                    b'#' => (1.55, ui.look.ink),
                    b'o' => (1.55, ui.look.pale),
                    b'r' => (2.0, ui.look.live),
                    _ => continue,
                };
                let spot = [x, y].map(|step| (step as f32 - 2.0) * STEP);
                ui.dot([at[0] + spot[0], at[1] + spot[1]], r, ink);
            }
        }
    }

    fn draw(&mut self, ui: &mut Ui<'_>, body: Rect) {
        self.now = ui.now();
        let mut sides = [body.right(), body.bottom()].into_iter().zip(self.size);
        let led = sides.any(|(is, asked)| (is - asked).abs() > 2.0);
        if std::mem::replace(&mut self.led, led) && !led {
            // Обычный размер вернулся, а содержимого за это время могло стать больше.
            self.desk.grown = true;
            ui.stay_awake();
        }
        if self.dress.is_open() {
            if ui.take_key(Key::Escape) {
                self.dress.shut();
                ui.stay_awake();
            }
            let news = ui.above(|ui| self.dress.plain(ui, body, &self.look));
            if let Some(look) = news {
                self.wear(look);
                ui.stay_awake();
            }
        }
        let rang = self.flow.rings();
        self.flow.draw(ui, body, &mut self.desk);
        self.flow.keys(ui, &mut self.desk);
        self.calm(rang);
        if std::mem::take(&mut self.desk.touched) {
            self.due.get_or_insert(self.now + LATER);
        }
    }

    fn take(&mut self, order: Order) {
        if let Order::Open(Open::Own(plan)) = order {
            self.update(plan);
        }
    }

    fn does(&mut self, deeds: &Deeds, now: f64) -> Outcome {
        self.now = now;
        let mut outcome = Outcome::default();
        if !self.flow.has(&deeds.of) {
            outcome.missed.push(format!("of {}", deeds.of));
            return outcome;
        }
        let rang = self.flow.rings();
        for deed in deeds.all.iter().filter(|deed| !deed.is_outer()) {
            let did = self.flow.does(deed, &deeds.of, now, &mut self.desk);
            outcome.add(deed, did);
        }
        self.calm(rang);
        if std::mem::take(&mut self.desk.grown) {
            self.grow();
        }
        if std::mem::take(&mut self.desk.touched) {
            self.due.get_or_insert(now + LATER);
        }
        self.tell();
        outcome
    }

    fn says(&mut self) -> Vec<Say> {
        std::mem::take(&mut self.desk.says)
    }

    fn look(&self) -> Option<&Look> {
        Some(&self.look)
    }

    fn wear(&mut self, look: Look) {
        self.paint = look.palette();
        self.look = look;
        // Крупным буквам нужно больше места.
        self.desk.grown = true;
    }

    fn flip_look(&mut self) {
        self.dress.flip();
    }

    fn turn(&mut self, now: f64, store: &Store) -> bool {
        self.now = now;
        let mut news = self.flow.turn(now, &mut self.desk);
        if std::mem::take(&mut self.desk.grown) {
            news |= self.grow();
        }
        if std::mem::take(&mut self.desk.touched) {
            self.due.get_or_insert(now + LATER);
        }
        if self.due.is_some_and(|due| due <= now) {
            self.save(now, store);
        }
        news
    }

    fn next_turn(&self, now: f64) -> Option<f64> {
        let turns = [self.flow.next_turn(now), self.due];
        turns.into_iter().flatten().reduce(f64::min)
    }

    fn leave(&mut self, now: f64, store: &Store) {
        self.save(now, store);
    }

    fn hushed(&mut self) {
        self.flow.hushed();
    }
}
