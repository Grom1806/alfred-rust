//! Что на человеке надето и что у него в руках.

use super::{ACCENT, BLACK, DARK, GOLD, Limb, MINT, Maker, ORANGE, OWN, Skull, WHITE, Who};
use crate::math::{Place, V3, add, scale};
use crate::shape::outline_from_svg;
use crate::sketch::pose::Prop;
use crate::sketch::solid::Body;

impl Maker<'_> {
    pub(super) fn clothes(&mut self) {
        let k = self.build.body;
        if self.pose.has("scarf") {
            let round = Body::ring(OWN[3], self.at([0.0, 51.5, 1.0]), 8.6 * k, 4.2 * k);
            self.add(round.tilt([self.lean + 82.0, 0.0, 0.0]));
            let tail = [8.4, 25.0, 3.0];
            self.add(self.block(OWN[3], [7.5, 36.0, 13.6], tail, 1.4, [-5.0, 0.0, 5.0]));
        }
        if self.pose.has("apron") {
            self.add(self.block(WHITE, [0.0, 16.0, 12.6], [23.0, 34.0, 1.6], 0.6, [0.0; 3]));
            let bib = [15.0, 13.0, 1.6];
            self.add(self.block(WHITE, [0.0, 38.0, 12.8], bib, 0.6, [-4.0, 0.0, 0.0]));
        }
        if self.pose.has("backpack") {
            self.add(self.block(
                ORANGE,
                [0.0, 30.0, -18.0],
                [27.0, 36.0, 14.0],
                5.0,
                [0.0; 3],
            ));
            for side in [-1.0, 1.0] {
                let strap = [
                    [side * 10.0, 46.0, -11.0],
                    [side * 11.5, 51.0, 1.0],
                    [side * 11.0, 40.0, 12.0],
                    [side * 13.0, 24.0, 9.0],
                ];
                let strap = strap.map(|point| self.at(point));
                self.add(Body::tube(ORANGE, &strap, [2.0 * k; 2]));
            }
        }
        if self.pose.has("cape") {
            const CAPE: &str = "M-13 0 L13 0 C17 -24 25 -48 28 -68 C10 -63 -10 -63 -28 -68 \
                                C-25 -48 -17 -24 -13 0 Z";
            let outline = outline_from_svg(CAPE).unwrap_or_default().into_iter();
            let outline = outline.map(|line| line.iter().map(|p| p.map(|v| v * k)).collect());
            let cape = Body::flat(
                OWN[3],
                self.at([0.0, 48.0, -13.0]),
                2.4 * k,
                outline.collect(),
            );
            self.add(cape.tilt([self.lean + 9.0, 0.0, 0.0]));
        }
    }

    pub(super) fn shoe(&mut self, leg: Limb, foot: V3) {
        if self.pose.lies() {
            return;
        }
        let k = self.build.body;
        // Нога в воздухе: сзади носок вниз, впереди носок вверх.
        let raised = if self.pose.has("sit") {
            0.0
        } else if foot[2] > 12.0 && foot[1] < 0.0 {
            46.0
        } else if foot[2] > 3.0 {
            if foot[1] < 0.0 { 30.0 } else { -14.0 }
        } else {
            0.0
        };
        let out = if self.stance.legs.is_some() {
            0.0
        } else {
            leg.side * 9.0
        };
        let turn = Place::turn([raised, out, 0.0]);
        let at = add(leg.end, turn.way([0.0, -1.6 * k, 5.5 * k]));
        let [.., boot] = self.covers();
        self.add(Body::ball(boot, at, scale([5.4, 4.0, 10.4], k)).facing(&turn));
    }

    /// То, что он держит в руке.
    pub(super) fn prop(&mut self, arm: Limb) {
        let k = self.build.body;
        let (_, palm) = self.palm(arm);
        let near = |by: V3| add(palm, scale(by, k));
        let body = match self.stance.prop {
            Some(Prop::Pen) => {
                let ends = [near([1.5, -5.0, 5.0]), near([-3.0, 10.0, -4.0])];
                Body::rod(ACCENT, ends, [k; 2])
            }
            Some(Prop::Phone) => {
                let size = scale([3.0, 15.0, 7.0], k);
                Body::block(BLACK, near([1.5, 3.0, 2.0]), size, k).tilt([14.0, 0.0, -8.0])
            }
            Some(Prop::Cup) => {
                let size = scale([3.6, 4.4, 9.0], k);
                Body::cone(WHITE, near([1.0, -3.0, 4.0]), size).tilt([18.0, 0.0, 0.0])
            }
            Some(Prop::Book) | None => return,
        };
        self.add(body);
    }

    /// Раскрытая книга перед ним или лист, на котором он пишет.
    pub(super) fn reading(&mut self) {
        let k = self.build.body;
        let up = self.stance.desk;
        match self.stance.prop {
            Some(Prop::Book) => {
                let middle = self.at([0.0, 37.0 + up, 33.0]);
                let tilt = if self.pose.lies() {
                    0.0
                } else {
                    self.lean - 52.0
                };
                let turn = Place::turn([tilt, 0.0, 0.0]);
                for side in [-1.0, 1.0] {
                    let near = |by: V3| add(middle, turn.way(scale(by, k)));
                    let open = [tilt, 0.0, side * 4.0];
                    let (cover, page) = ([15.4, 21.0, 1.4], [14.0, 19.4, 1.8]);
                    let at = near([side * 7.6, 0.0, 0.0]);
                    self.add(Body::block(ACCENT, at, scale(cover, k), 0.5 * k).tilt(open));
                    let at = near([side * 7.4, 0.4, 1.3]);
                    self.add(Body::block(WHITE, at, scale(page, k), 0.5 * k).tilt(open));
                }
            }
            Some(Prop::Pen) => {
                let at = self.at([0.0, 22.4 + up, 38.0]);
                self.add(Body::block(WHITE, at, scale([19.0, 0.8, 25.0], k), 0.2 * k));
            }
            _ => {}
        }
    }

    pub(super) fn blanket(&mut self) {
        let (k, leg) = (self.build.body, self.build.leg);
        let quilt = [50.0 * k, 24.0 * k, leg * 2.36];
        self.add(Body::block(
            MINT,
            [0.0, 12.0 * k, leg * 0.92],
            quilt,
            10.0 * k,
        ));
        let hem = [50.4 * k, 24.4 * k, 9.0 * k];
        self.add(Body::block(
            WHITE,
            [0.0, 12.4 * k, leg * -0.3],
            hem,
            4.0 * k,
        ));
        let pillow = scale([27.0, 8.0, 17.0], k);
        self.add(Body::ball(WHITE, self.at([0.0, 77.0, -9.0]), pillow));
    }

    pub(super) fn on_head(&self, skull: &Skull) -> Vec<Body> {
        // Уши зверя выше человеческой макушки не поднимают корону, а каску поднимают.
        let beast = matches!(self.who, Who::Beast(_));
        let mut on = Vec::new();
        if self.pose.has("crown") {
            let low = if beast { 13.0 } else { 15.0 };
            let line = [
                [11.0, 0.0],
                [12.0, 0.0],
                [12.6, 7.0],
                [11.6, 7.0],
                [11.0, 0.0],
            ];
            let profile = line.map(|p| p.map(|v| v * skull.size)).to_vec();
            let band = Body::lathe(GOLD, skull.at([0.0, low, -1.0]), profile);
            on.push(band.facing(&skull.turn));
            for spike in 0..6_u8 {
                let (sin, cos) = (f32::from(spike) * 60.0).to_radians().sin_cos();
                let at = [sin * 12.0, low + 4.0, cos * 12.0 - 1.0];
                on.push(skull.cone(GOLD, at, [2.6, 0.4, 8.0]));
            }
            let gem = skull.at([0.0, low + 2.0, 11.6]);
            on.push(Body::ball(ACCENT, gem, scale([1.9, 1.9, 1.4], skull.size)));
        }
        if self.pose.has("helmet") {
            let up = if beast { 5.0 } else { 0.0 };
            let dome = [20.0, 17.0 - up * 0.6, 20.0];
            on.push(skull.ball(GOLD, [0.0, 8.6 + up, -0.6], dome));
            on.push(skull.cone(GOLD, [0.0, 7.4 + up, 3.4], [20.0, 21.4, 1.8]));
            let top = 25.6 + up * 0.4;
            on.push(skull.rod(GOLD, [[0.0, top, 6.0], [0.0, top, -9.0]], [2.0; 2]));
        }
        if self.pose.has("headphones") {
            let band = [
                [-17.0, 1.0, 0.0],
                [-14.0, 15.0, 0.0],
                [0.0, 21.5, 0.0],
                [14.0, 15.0, 0.0],
                [17.0, 1.0, 0.0],
            ];
            let band = band.map(|point| skull.at(point));
            on.push(Body::tube(DARK, &band, [1.7 * skull.size; 2]));
            let cup = |side: f32| skull.ball(ACCENT, [side * 17.4, -1.4, 0.0], [3.6, 7.0, 6.0]);
            on.extend([cup(-1.0), cup(1.0)]);
        }
        if self.pose.has("hat") {
            on.push(skull.cone(OWN[0], [0.0, 12.6, -1.0], [21.0, 21.0, 1.8]));
            on.push(skull.cone(OWN[0], [0.0, 13.8, -1.0], [14.4, 12.6, 12.0]));
        }
        on
    }
}
