//! Тела фигуры: сколько до их поверхности и где на ней случайная точка. Больше лепке ничего не
//! нужно, поэтому новое тело добавляется одной структурой.

mod outline;
mod relief;
mod round;
mod svg;
mod turned;

pub use outline::spline;
pub use relief::Relief;
pub use svg::outline_from_svg;

use std::sync::Arc;

use crate::dice::Dice;
use crate::math::{Place, V3, add, len, scale, sub, unit};
use crate::scene::{Finish, Part, Shape, Solid};

/// Поверхность тела в его собственных координатах.
trait Surface: Send + Sync {
    /// Расстояние до поверхности, внутри меньше нуля.
    fn distance(&self, p: V3) -> f32;
    /// Площадь: по ней решается, сколько точек достанется телу.
    fn area(&self) -> f32;
    /// Случайная точка поверхности, равномерно по площади.
    fn touch(&self, dice: &mut Dice) -> V3;
    /// Во сколько раз дольше, чем у шара, меряется одно расстояние. Числа измерены.
    fn cost(&self) -> f32 {
        1.0
    }
    /// Краска в этой точке, если тело не одного цвета.
    fn paint(&self, _: V3) -> Option<Paint> {
        None
    }
}

/// Чем покрыта поверхность.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Paint {
    pub(crate) ink: [u8; 3],
    pub(crate) finish: Finish,
}

fn surface(shape: &Shape) -> Box<dyn Surface> {
    match shape {
        Shape::Ball(radii) => Box::new(round::Ball(*radii)),
        Shape::Block { size, round } => Box::new(round::Block::new(*size, *round)),
        Shape::Rod { ends, radii } => Box::new(round::Rod::new(*ends, *radii)),
        Shape::Tube { path, radii } => Box::new(round::Tube::new(path, radii)),
        Shape::Ring { radius, thick, arc } => Box::new(round::Ring::new(*radius, *thick, *arc)),
        Shape::Lathe { profile, wall } => Box::new(turned::Lathe::new(profile, *wall)),
        Shape::Flat {
            outline,
            thick,
            round,
        } => Box::new(turned::Flat::new(outline.clone(), *thick, *round)),
        Shape::Relief(relief) => Box::new(Arc::clone(relief)),
    }
}

/// Тело на своём месте в части.
pub(crate) struct Body {
    surface: Box<dyn Surface>,
    place: Place,
    back: Place,
    size: f32,
    /// Коробка, в которой тело лежит целиком: середина и половины сторон.
    middle: V3,
    half: V3,
    pub(crate) area: f32,
    cost: f32,
    paint: Paint,
    /// Куда смотрит лицо, если это рисунок на листе. Бока у него светлые, как лицо: иначе по краям
    /// строки шли бы тёмные крошки.
    pub(crate) face: Option<V3>,
    pub(crate) fine: f32,
    /// Тонкая стенка: её видно и снаружи, и изнутри.
    pub(crate) thin: bool,
}

impl Body {
    fn new(solid: &Solid) -> Self {
        let surface = surface(&solid.shape);
        let place = solid.place.of(&Place::grow([solid.size; 3]));
        let mut body = Self {
            area: surface.area() * solid.size * solid.size,
            cost: surface.cost(),
            back: place.back(),
            size: solid.size,
            surface,
            place,
            middle: [0.0; 3],
            half: [f32::INFINITY; 3],
            paint: Paint {
                ink: solid.ink,
                finish: solid.finish,
            },
            face: None,
            fine: solid.fine,
            thin: matches!(solid.shape, Shape::Lathe { wall: Some(_), .. }),
        };
        let mut dice = Dice::new(3);
        let seen: Vec<V3> = (0..260).map(|_| body.touch(&mut dice)).collect();
        let (low, high) = corners_of(&seen);
        body.middle = scale(add(low, high), 0.5);
        // Запас: 260 точек не обязаны попасть в самый край.
        body.half = sub(high, low).map(|side| side * 0.53 + 0.6);
        body
    }

    pub(crate) fn distance(&self, p: V3) -> f32 {
        self.surface.distance(self.back.point(p)) * self.size
    }

    pub(crate) fn touch(&self, dice: &mut Dice) -> V3 {
        self.place.point(self.surface.touch(dice))
    }

    /// Куда смотрит поверхность тела в этой точке.
    pub(crate) fn normal(&self, p: V3) -> V3 {
        outward(p, |p| self.distance(p))
    }

    /// Куда смотрит лицо тела с половиной толщины `half`, если оно лежит плашмя на одном из `sheets`
    /// побольше. `None`: оно торчит само по себе, как крыло или козырёк.
    fn face_on(&self, half: V3, sheets: &[&Self]) -> Option<V3> {
        /// На такой глубине под рисунком ищем лист: он бывает и тонким, и чуть поодаль.
        const DEEP: [f32; 3] = [0.4, 1.5, 3.0];
        let way = unit(half);
        [way, scale(way, -1.0)].into_iter().find(|face| {
            DEEP.iter().any(|deep| {
                let under = sub(self.middle, scale(*face, len(half) + deep));
                let mut bigger = sheets.iter().filter(|sheet| sheet.area > self.area);
                bigger.any(|sheet| sheet.distance(under) < 0.0)
            })
        })
    }

    pub(crate) fn is_glass(&self) -> bool {
        self.paint.finish == Finish::Glass
    }

    /// Чем оно покрыто в этой точке.
    pub(crate) fn paint(&self, p: V3) -> Paint {
        let own = self.surface.paint(self.back.point(p));
        own.unwrap_or(self.paint)
    }

    /// До коробки вокруг тела. Само тело ближе не бывает, а считается это во много раз быстрее.
    fn at_least(&self, p: V3) -> f32 {
        let out: V3 = std::array::from_fn(|i| (p[i] - self.middle[i]).abs() - self.half[i]);
        let inside = out[0].max(out[1]).max(out[2]).min(0.0);
        len(out.map(|v| v.max(0.0))) + inside
    }
}

/// Направление, в котором расстояние растёт быстрее всего: четыре замера по углам тетраэдра.
fn outward(p: V3, distance: impl Fn(V3) -> f32) -> V3 {
    const STEP: f32 = 0.35;
    const CORNERS: [V3; 4] = [
        [1.0, -1.0, -1.0],
        [-1.0, -1.0, 1.0],
        [-1.0, 1.0, -1.0],
        [1.0, 1.0, 1.0],
    ];
    let slope = CORNERS.iter().fold([0.0; 3], |sum, corner| {
        let d = distance(add(p, scale(*corner, STEP)));
        add(sum, scale(*corner, d))
    });
    unit(slope)
}

/// Случайные точки на теле, в осях его части: по ним видно, где оно кончается.
pub(crate) fn touches(solid: &Solid, count: usize, dice: &mut Dice) -> Vec<V3> {
    let surface = surface(&solid.shape);
    let place = solid.place.of(&Place::grow([solid.size; 3]));
    let points = (0..count).map(|_| place.point(surface.touch(dice)));
    points.collect()
}

/// Середина коробки, в которую помещаются точки.
pub(crate) fn middle_of(points: &[V3]) -> V3 {
    let (low, high) = corners_of(points);
    scale(add(low, high), 0.5)
}

/// Два угла этой коробки.
pub(crate) fn corners_of(points: &[V3]) -> (V3, V3) {
    points.iter().fold(
        ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]),
        |(low, high), p| {
            (
                std::array::from_fn(|i| low[i].min(p[i])),
                std::array::from_fn(|i| high[i].max(p[i])),
            )
        },
    )
}

/// Самая дальняя от середины точка.
pub(crate) fn reach_of(points: &[V3], middle: V3) -> f32 {
    points
        .iter()
        .map(|p| len(sub(*p, middle)))
        .fold(0.0, f32::max)
}

/// Чем тело приходится своей части.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stuff {
    /// Из таких она и состоит.
    Solid,
    /// Вычтено из неё.
    Cut,
    /// Стекло и строки поверх остального: с ним не сплавлены.
    Apart,
}

/// Часть целиком: тела сплавлены, вычтенные вырезаны.
pub(crate) struct Lump {
    solids: Vec<Body>,
    cuts: Vec<Body>,
    apart: Vec<Body>,
    pub(crate) blend: f32,
}

impl Lump {
    pub(crate) fn new(part: &Part) -> Self {
        Self::of(&part.solids, part.blend)
    }

    /// Тела, сплавленные на `blend`.
    pub(crate) fn of(all: &[Solid], blend: f32) -> Self {
        let is_glass = |solid: &Solid| solid.finish == Finish::Glass;
        let is_inside = |solid: &&Solid| !solid.cut && !is_glass(solid);
        // Часть из одного стекла лепится как обычная: внутри неё ничего нет. А в сплавленной и в
        // вырезанной части порознь не лежит ничего.
        let holds = all.iter().any(|solid| is_inside(&solid));
        let is_whole = blend > 0.0 || all.iter().any(|solid| solid.cut);
        let is_sheet = |solid: &Solid| !is_whole && is_inside(&solid);
        let bodies: Vec<Body> = all.iter().map(Body::new).collect();
        let sheets = all.iter().zip(&bodies);
        let sheets = sheets.filter(|(solid, _)| is_sheet(solid));
        let sheets: Vec<&Body> = sheets.map(|(_, body)| body).collect();
        let face = |(solid, body): (&Solid, &Body)| {
            let half = solid.thin().filter(|_| is_sheet(solid))?;
            body.face_on(half, &sheets)
        };
        let faces: Vec<Option<V3>> = all.iter().zip(&bodies).map(face).collect();
        let mut lump = Self {
            solids: Vec::new(),
            cuts: Vec::new(),
            apart: Vec::new(),
            blend,
        };
        for ((solid, mut body), face) in all.iter().zip(bodies).zip(faces) {
            body.face = face;
            let room = if solid.cut {
                &mut lump.cuts
            } else if face.is_some() || holds && is_glass(solid) {
                &mut lump.apart
            } else {
                &mut lump.solids
            };
            room.push(body);
        }
        lump
    }

    /// Тела этого рода.
    pub(crate) fn bodies(&self, stuff: Stuff) -> &[Body] {
        match stuff {
            Stuff::Solid => &self.solids,
            Stuff::Cut => &self.cuts,
            Stuff::Apart => &self.apart,
        }
    }

    /// Расстояние до поверхности. Дальше `limit` ответ не уточняется: так тень считается быстро.
    pub(crate) fn distance(&self, p: V3, limit: f32) -> f32 {
        let within = limit.min(self.guess(p));
        let solids = self.solids.iter();
        let near = solids.filter(|body| body.at_least(p) <= within + self.blend);
        distance(near, self.cuts.iter(), self.blend, p, limit)
    }

    /// Что видно спереди, вдоль оси z, над местом `[x, y]`: точка поверхности и куда она смотрит.
    pub(crate) fn front(&self, [x, y]: [f32; 2]) -> Option<(V3, V3)> {
        let ends = self.solids.iter();
        let ends = ends.map(|body| (body.middle[2] - body.half[2], body.middle[2] + body.half[2]));
        let (back, front) = ends.reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))?;
        let far = |p| self.distance(p, f32::INFINITY);
        let mut at = [x, y, front + self.blend];
        while at[2] > back {
            let left = far(at);
            if left < 0.05 {
                return Some((at, outward(at, far)));
            }
            at[2] -= left;
        }
        None
    }

    /// Расстояние до тела с ближайшей коробкой: дальше него искать незачем.
    fn guess(&self, p: V3) -> f32 {
        let mut first = (f32::INFINITY, None);
        for body in &self.solids {
            let gap = body.at_least(p);
            if gap < first.0 {
                first = (gap, Some(body));
            }
        }
        first.1.map_or(f32::INFINITY, |body| body.distance(p))
    }

    /// Лежит ли точка глубже `deep` внутри одного из тел. У грозди внутри соседей почти вся
    /// поверхность, а ответ находится на первом же таком теле, поэтому остальные не меряются.
    pub(crate) fn buries(&self, p: V3, deep: f32) -> bool {
        let deeper = |body: &Body| body.at_least(p) < -deep && body.distance(p) < -deep;
        // Вырез может вывести наружу и то, что было глубоко.
        self.cuts.is_empty() && self.solids.iter().any(deeper)
    }

    /// Закрыто ли место `p` тела `own` строкой: лист просвечивал бы между её точками.
    pub(crate) fn covers(&self, own: &Body, p: V3) -> bool {
        const JUST_OUTSIDE: f32 = 0.3;
        let others = self.apart.iter().filter(|body| !std::ptr::eq(*body, own));
        let lines = others.filter(|body| !body.is_glass() && body.at_least(p) <= JUST_OUTSIDE);
        let mut lines = lines.peekable();
        if lines.peek().is_none() {
            return false;
        }
        let outside = add(p, scale(own.normal(p), JUST_OUTSIDE));
        lines.any(|line| line.distance(outside) < 0.0)
    }

    /// Во сколько шаров обходится каждой точке тела `own` смерить соседей: тела части, чьи коробки
    /// задевают его коробку, и все вырезы.
    pub(crate) fn crowd(&self, own: &Body) -> f32 {
        let touches = |body: &&Body| {
            (0..3).all(|i| (body.middle[i] - own.middle[i]).abs() <= body.half[i] + own.half[i])
        };
        let near = self.solids.iter().filter(touches);
        near.chain(&self.cuts).map(|body| body.cost).sum()
    }

    /// Часть, какой она видна вблизи `p`: тела, которые ничего не решают в пределах `slack` от
    /// неё, отсеяны. Без этого у пера из сотни бородок каждая точка по двадцать раз мерила бы их
    /// все.
    pub(crate) fn near<'a>(&'a self, p: V3, slack: f32, near: &mut Near<'a>) {
        let spare = self.blend + 2.0 * slack;
        let mut nearest = self.guess(p);
        near.found.clear();
        for body in &self.solids {
            if body.at_least(p) <= nearest + spare {
                let d = body.distance(p);
                nearest = nearest.min(d);
                near.found.push((d, body));
            }
        }
        near.blend = self.blend;
        near.solids.clear();
        let found = near.found.iter().filter(|(d, _)| *d <= nearest + spare);
        near.solids.extend(found.map(|(_, body)| body));
        near.cuts.clear();
        near.cuts.extend(&self.cuts);
    }
}

/// Тела части, которые что-то решают вблизи одной точки.
#[derive(Default)]
pub(crate) struct Near<'a> {
    found: Vec<(f32, &'a Body)>,
    solids: Vec<&'a Body>,
    cuts: Vec<&'a Body>,
    blend: f32,
}

impl Near<'_> {
    /// Расстояние до поверхности.
    pub(crate) fn distance(&self, p: V3) -> f32 {
        let (solids, cuts) = (self.solids.iter(), self.cuts.iter());
        distance(solids.copied(), cuts.copied(), self.blend, p, f32::INFINITY)
    }

    /// Куда смотрит поверхность в этой точке.
    pub(crate) fn normal(&self, p: V3) -> V3 {
        outward(p, |p| self.distance(p))
    }

    /// Лежит ли точка тела `own` под другим телом той же части: стол под бумагой, стена под рамой.
    /// Самой её не видно, но между чужими точками она просвечивала бы крапинками.
    pub(crate) fn hides(&self, own: &Body, p: V3) -> bool {
        const TOUCHING: f32 = 1.2;
        const JUST_OUTSIDE: f32 = 0.9;
        const INSIDE: f32 = -0.3;
        let others = self.solids.iter().filter(|body| !std::ptr::eq(**body, own));
        let mut above = others
            .filter(|body| body.at_least(p) <= TOUCHING && body.distance(p) <= TOUCHING)
            .peekable();
        if above.peek().is_none() {
            return false;
        }
        let outside = add(p, scale(own.normal(p), JUST_OUTSIDE));
        above.any(|body| body.distance(outside) < INSIDE)
    }

    /// Чей цвет у точки: ближайшего тела.
    pub(crate) fn owner(&self, p: V3) -> Option<&Body> {
        let mut best = None;
        let mut nearest = f32::INFINITY;
        for body in &self.solids {
            if body.at_least(p) > nearest {
                continue;
            }
            let d = body.distance(p).abs();
            if d < nearest - 0.01 {
                (best, nearest) = (Some(*body), d);
            }
        }
        for body in &self.cuts {
            let d = body.distance(p).abs();
            // Срез красится в цвет вычтенного тела, только если точка точно на срезе.
            if d < nearest - 0.3 {
                (best, nearest) = (Some(*body), d);
            }
        }
        best
    }
}

fn distance<'a>(
    solids: impl Iterator<Item = &'a Body>,
    cuts: impl Iterator<Item = &'a Body>,
    blend: f32,
    p: V3,
    limit: f32,
) -> f32 {
    let mut nearest = limit;
    for body in solids {
        if body.at_least(p) > nearest + blend {
            continue;
        }
        let d = body.distance(p);
        nearest = if nearest.is_finite() && blend > 0.0 {
            melt(nearest, d, blend)
        } else {
            nearest.min(d)
        };
    }
    for body in cuts {
        if body.at_least(p) > -nearest {
            continue;
        }
        nearest = nearest.max(-body.distance(p));
    }
    nearest
}

/// Гладкое соединение двух тел: шов заплывает на ширину `k`.
fn melt(a: f32, b: f32, k: f32) -> f32 {
    let h = (k - (a - b).abs()).max(0.0) / k;
    a.min(b) - h * h * k * 0.25
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::scene::figure_from_json;

    /// Каждое тело обязано раскладывать точки там, где его же расстояние равно нулю: иначе точки
    /// висят в воздухе или прячутся внутри.
    #[test]
    fn every_shape_puts_points_on_its_own_surface() {
        let shapes = [
            r#"{"ball":[10,20,30]}"#,
            r#"{"box":[20,30,40],"round":0}"#,
            r#"{"rod":[[0,0,0],[10,40,5]],"r":[8,3]}"#,
            r#"{"tube":[[0,0,0],[10,20,0],[0,40,10]],"r":[6,4,2]}"#,
            r#"{"ring":[30,4]}"#,
            r#"{"ring":[30,4],"arc":120}"#,
            r#"{"lathe":[[0,0],[20,0],[10,40],[0,40]]}"#,
            r#"{"lathe":[[27,0],[15,32]],"open":true,"thick":1}"#,
            r#"{"cyl":[12,30]}"#,
            r#"{"flat":"M-20 -20 L20 -20 L20 20 C10 30 -10 30 -20 20 Z","thick":8}"#,
        ];
        for shape in shapes {
            let text = format!(r#"{{"parts":[{{"id":"a","solids":[{shape}]}}]}}"#);
            let figure = figure_from_json(&text).unwrap();
            let lump = Lump::new(&figure.parts[0]);
            let body = &lump.solids[0];
            assert!(body.area > 100.0, "{shape}");
            let mut dice = Dice::new(1);
            let off = (0..400)
                .map(|_| body.distance(body.touch(&mut dice)).abs())
                .fold(0.0, f32::max);
            assert!(off < 0.6, "{shape}: точка в {off} от поверхности");
        }
    }

    #[test]
    fn a_cut_leaves_a_hole() {
        let text = r#"{"parts":[{"id":"a","solids":[{"ball":20},
            {"ball":10,"at":[0,0,20],"cut":true}]}]}"#;
        let lump = Lump::new(&figure_from_json(text).unwrap().parts[0]);
        assert!(lump.distance([0.0, 0.0, 15.0], f32::INFINITY) > 0.0);
        assert!(lump.distance([0.0, 0.0, -15.0], f32::INFINITY) < 0.0);
    }
}
