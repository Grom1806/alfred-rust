//! Лепка: из описания фигуры получается ровно столько точек, сколько просили, и все они лежат на
//! её поверхности.
//!
//! Порядок: разбросать кандидатов по телам с запасом, посадить их на сплавленную поверхность,
//! просеять до ровного шага, посчитать цвет и тени между частями. Работа делится на мелкие куски
//! между несколькими потоками; результат от числа потоков не зависит. Между кусками лепку можно
//! бросить, а работы в ней не больше [`WORK`], какую бы картину ни написал мозг.

use super::light::Light;
use super::share::{Halt, share};
use super::sieve::{Grain, sift};
use super::{Dot, PAPER, flag};
use crate::dice::Dice;
use crate::math::{Place, V3, add, scale};
use crate::scene::{Figure, Finish, Key, Move, MoveKind, Part, Solid};
use crate::shape::{Body, Lump, Near, Stuff, corners_of, middle_of, reach_of};

/// Во сколько раз больше кандидатов на видимой поверхности, чем точек: меньше даёт дыры, больше
/// тратит время зря.
const SPARE: f32 = 5.0;
/// Какая доля кандидатов по площади переживает сито.
const PACKED: f32 = 0.66;
/// Меньше стольких кандидатов на точку, и ровного ряда уже не выйдет: при двух пустой оставалась
/// тридцатая часть поверхности, чёрными дырочками. Лучше точек станет меньше, а сами они крупнее.
const EVENLY: f32 = 4.5;

/// Мельче этого `fine` точек не даёт вовсе: так вычтенное тело не оставляет на срезе своего цвета.
const DOTLESS: f32 = 0.1;
/// Точек в одном куске работы: достаточно мелко, чтобы потоки закончили вместе, а брошенная лепка
/// остановилась сразу.
const PIECE: usize = 1024;

/// Столько раз за одну лепку можно померить, далеко ли точка от шара, тело посложнее идёт за
/// несколько ([`Lump::crowd`]): доли секунды на четырёх потоках. Обычной картине хватает и половины,
/// а сотня длинных трубок друг в друге просила бы в сотни раз больше; такая выходит из более крупных
/// точек, но сразу.
const WORK: f32 = 6.0e7;

/// Готовая фигура.
pub struct Sculpture {
    /// Точки: сначала видимые, потом лишние.
    pub dots: Vec<Dot>,
    /// Рост и ширина.
    pub size: [f32; 2],
}

/// Часть фигуры в работе: из чего она слита, где стоит и куда упали кандидаты.
pub(super) struct Patch {
    pub(super) lump: Lump,
    /// Чем она загораживает свет. `None`: ничем.
    pub(super) shade: Option<Lump>,
    /// Часть, вместе с которой она уйдёт со своего места; ею может быть и она сама.
    pub(super) rides: Option<usize>,
    pub(super) rest: Place,
    pub(super) back: Place,
    pub(super) grains: Vec<Grain>,
    /// Шар вокруг части в общих координатах.
    pub(super) middle: V3,
    pub(super) reach: f32,
    /// Высота её самой нижней точки.
    pub(super) low: f32,
}

/// Сколько из `total` точек показать на фигуре ростом `tall` точек экрана. Мелкой столько не нужно,
/// а крупной отдаём не больше двух третей: остальные ждут следующую, вдруг она окажется больше.
pub fn enough(tall: f32, total: usize) -> usize {
    ((tall * tall * 0.17) as usize)
        .max(9_000)
        .min(total * 2 / 3)
}

/// Слепить `figure` из `total` точек, из них видно не больше `visible`. `None`: лепку бросили.
pub fn sculpt(
    figure: &Figure,
    total: usize,
    visible: usize,
    seed: u64,
    halt: &Halt,
) -> Option<Sculpture> {
    let mut patches = patches(figure);
    let wanted = visible.clamp(1, total.max(1));
    let mut dots = spread(figure, &mut patches, 0, wanted, seed, halt)?;
    let size = figure.size.unwrap_or_else(|| measure(&patches));
    let spare = stash(&dots, figure.words, total - dots.len(), seed);
    dots.extend(spare);
    Some(Sculpture { dots, size })
}

/// Слепить не больше чем из `count` точек все части фигуры, начиная с `from`; прежние нужны только
/// для теней.
/// `None`: лепку бросили.
pub fn sculpt_from(
    figure: &Figure,
    from: usize,
    count: usize,
    seed: u64,
    halt: &Halt,
) -> Option<Vec<Dot>> {
    let mut patches = patches(figure);
    if from >= patches.len() || count == 0 {
        return Some(Vec::new());
    }
    spread(figure, &mut patches, from, count, seed, halt)
}

/// Разложить `wanted` точек ровно по всем частям, начиная с `from`.
fn spread(
    figure: &Figure,
    patches: &mut [Patch],
    from: usize,
    wanted: usize,
    seed: u64,
    halt: &Halt,
) -> Option<Vec<Dot>> {
    let gap = |live: f32| (PACKED * live / wanted as f32).sqrt();
    let live = cast(patches, |part| part >= from, gap, seed, halt)?.live;
    // Работы оказалось слишком много, и кандидатов меньше обычного: точек тоже выйдет меньше.
    let found: usize = patches.iter().map(|patch| patch.grains.len()).sum();
    let wanted = wanted.min(((found as f32 / EVENLY) as usize).max(1));
    let (gap, mut kept) = settle(patches, from, live, wanted, halt)?;
    Dice::new(seed ^ 0xD07).shuffle(&mut kept);
    kept.truncate(wanted);
    finish(figure, patches, &kept, gap, halt)
}

/// Слепить одну часть растущей картины: шаг между точками `step`, но самих точек не больше `most`.
/// Остальные части нужны только для теней на ней. Точки идут снизу вверх: так часть и вырастет.
/// `None`: лепку бросили.
pub fn sculpt_part(
    figure: &Figure,
    part: usize,
    step: f32,
    most: usize,
    seed: u64,
    halt: &Halt,
) -> Option<Vec<Dot>> {
    /// С таким запасом лишних точек почти не бывает.
    const CLOSE: f32 = 0.70;
    /// Шаг здесь не подбирается, сито идёт один раз. Чтобы точки легли ровно, кандидатов нужно
    /// чуть больше, как для шага помельче.
    const EVEN: f32 = 0.9;
    /// Насколько рваный у растущей части край.
    const RAGGED: f32 = 0.30;

    let mut patches = patches(figure);
    if part >= patches.len() || most == 0 {
        return Some(Vec::new());
    }
    let gap = |live: f32| step.max((CLOSE * live / most as f32).sqrt());
    let own = |number| number == part;
    let found = cast(&mut patches, own, |live| gap(live) * EVEN, seed, halt)?;
    let gap = gap(found.live).max(found.finest);
    let sifted = sift(&patches[part].grains, gap).into_iter().take(most);
    let kept: Vec<(u32, u32)> = sifted.map(|grain| (part as u32, grain)).collect();
    let dots = finish(figure, &patches, &kept, gap, halt)?;

    let rest = &patches[part].rest;
    let height = |dot: &Dot| rest.point(dot.pos)[1];
    let ends = |(low, high): (f32, f32), at: f32| (low.min(at), high.max(at));
    let edge = (f32::INFINITY, f32::NEG_INFINITY);
    let (low, high) = dots.iter().map(height).fold(edge, ends);
    let mut dice = Dice::new(seed ^ 0x6120);
    let mut rising: Vec<(f32, Dot)> = dots
        .into_iter()
        .map(|dot| {
            let up = (height(&dot) - low) / (high - low).max(1.0);
            (up + (dice.roll() - 0.5) * RAGGED, dot)
        })
        .collect();
    rising.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    let count = rising.len().max(1) as f32;
    let ranked = rising.into_iter().enumerate();
    let ranked = ranked.map(|(rank, (_, dot))| Dot {
        order: rank as f32 / count,
        ..dot
    });
    Some(ranked.collect())
}

/// Лишние точки фигуры `dots`, всего `count`: они стоят внутри видимых и понадобятся, когда
/// следующая фигура окажется больше. У собеседника все они ждут в части `words`, и лист с его
/// словами выходит оттуда. Точек всегда ровно столько, даже если видимых нет вовсе (всё вырезано):
/// материя не пропадает.
pub fn stash(dots: &[Dot], words: Option<usize>, count: usize, seed: u64) -> Vec<Dot> {
    let shown = |dot: &&Dot| dot.flags & flag::MUTE == 0 && dot.part != PAPER;
    let holds = |dot: &&Dot| words.is_none_or(|part| usize::from(dot.part) == part);
    let inside: Vec<&Dot> = dots.iter().filter(shown).filter(holds).collect();
    let mut dice = Dice::new(seed ^ 0x57A5);
    (0..count)
        .map(|_| {
            let mut dot = inside
                .get(dice.below(inside.len()))
                .map_or_else(Dot::default, |dot| **dot);
            dot.flags |= flag::MUTE;
            dot
        })
        .collect()
}

fn patches(figure: &Figure) -> Vec<Patch> {
    let mut rests: Vec<(Place, Option<usize>)> = Vec::with_capacity(figure.parts.len());
    for (number, part) in figure.parts.iter().enumerate() {
        // Опора всегда раньше, это проверено при чтении.
        let (under, rides) = part.parent.map_or((Place::HERE, None), |p| rests[p]);
        let rides = if roams(part) { Some(number) } else { rides };
        rests.push((under.of(&part.place), rides));
    }
    let parts = figure.parts.iter().zip(rests);
    parts
        .map(|(part, (rest, rides))| Patch {
            lump: Lump::new(part),
            shade: shade(part),
            rides,
            rest,
            back: rest.back(),
            grains: Vec::new(),
            middle: [0.0; 3],
            reach: 0.0,
            low: f32::INFINITY,
        })
        .collect()
}

/// Тела части, которые бросают тень. Стекло свет пропускает, а ровный цвет это огонь, блики и стрелки
/// часов.
fn shade(part: &Part) -> Option<Lump> {
    let is_dark = |solid: &&Solid| !matches!(solid.finish, Finish::Glass | Finish::Plain);
    let bodies = part.solids.iter().filter(|solid| !solid.cut);
    bodies.clone().find(is_dark)?;
    let cuts = part.solids.iter().filter(|solid| solid.cut);
    let solids: Vec<Solid> = bodies.filter(is_dark).chain(cuts).cloned().collect();
    Some(Lump::of(&solids, part.blend))
}

/// Уйдёт ли часть со своего места или придёт на него, когда вся фигура уже стоит. Тень кладётся один
/// раз, при сборке: от пера, которое пишет строку, на листе осталось бы пятно.
fn roams(part: &Part) -> bool {
    /// Пришедшее быстрее садится вместе с точками.
    const SOON: f32 = 1.3;
    /// Меньшего сдвига, поворота и качки тень не замечает.
    const STEP: f32 = 4.0;
    const TURN: f32 = 8.0;
    const SWAY: f32 = 10.0;
    let is_away = |key: &Key| {
        let far = |way: V3, limit: f32| way.iter().any(|shift| shift.abs() > limit);
        far(key.at, STEP) || far(key.rot, TURN)
    };
    let stands = part.keys.first().map_or(0.0, |first| first.t + SOON);
    let last = part.keys.iter().rposition(|key| key.t <= stands);
    let sways = |step: &Move| {
        let goes = matches!(
            step.kind,
            MoveKind::Bob | MoveKind::Slide | MoveKind::Push | MoveKind::Hop
        );
        goes && step.amount.abs() > SWAY
    };
    let leaves = part.keys.iter().skip(last.unwrap_or(0)).any(is_away);
    part.roams || leaves || part.moves.iter().any(sways)
}

/// Тело части, на которое нужно бросать точки.
#[derive(Clone, Copy)]
struct Target {
    part: usize,
    body: usize,
    stuff: Stuff,
    /// Его площадь в мелких шагах.
    area: f32,
}

/// Кусок работы: бросить на одно тело `tries` точек.
struct Throw {
    target: Target,
    tries: usize,
    /// Какой площади стоит одна попавшая точка.
    worth: f32,
    seed: u64,
}

impl Throw {
    fn grains(&self, patches: &[Patch]) -> Vec<Grain> {
        let Target {
            part, body, stuff, ..
        } = self.target;
        let lump = &patches[part].lump;
        let own = &lump.bodies(stuff)[body];
        let grain = |at, apart| Grain {
            at,
            fine: own.fine,
            apart,
        };
        let mut dice = Dice::new(self.seed);
        // Стекло и строки ни с чем не сплавлены: их точки сразу на месте. Изнанки у строки не видно.
        if stuff == Stuff::Apart {
            let is_seen = |at: &V3| {
                own.is_glass() || lump.distance(*at, 1.0) > 0.05 && !lump.covers(own, *at)
            };
            let points = (0..self.tries).map(|_| own.touch(&mut dice));
            let points = points.filter(is_seen);
            return points.map(|at| grain(at, Some(body as u16))).collect();
        }
        let may_hide = stuff == Stuff::Solid && lump.blend == 0.0;
        let mut near = Near::default();
        (0..self.tries)
            .filter_map(|_| {
                let at = seat(lump, own.touch(&mut dice), &mut near)?;
                let hidden = may_hide && (near.hides(own, at) || lump.covers(own, at));
                (!hidden).then(|| grain(at, None))
            })
            .collect()
    }
}

/// Все тела, которым положены точки, и сколько площади каждое просит.
fn throws(patches: &[Patch]) -> impl Iterator<Item = (Target, f32)> {
    let all = patches.iter().enumerate().flat_map(|(part, patch)| {
        let stuffs = [Stuff::Solid, Stuff::Cut, Stuff::Apart];
        stuffs.into_iter().flat_map(move |stuff| {
            let bodies = patch.lump.bodies(stuff).iter().enumerate();
            let dotted = bodies.filter(|(_, body)| body.fine >= DOTLESS);
            dotted.map(move |(number, body)| Target {
                part,
                body: number,
                stuff,
                area: weight(body),
            })
        })
    });
    all.map(|target| {
        // Срез виден обычно только наполовину, поэтому и точек на него вдвое меньше.
        let seen = if target.stuff == Stuff::Cut { 0.5 } else { 1.0 };
        (target, target.area * seen)
    })
}

/// Площадь тела в мелких шагах: столько точек оно просит.
fn weight(body: &Body) -> f32 {
    body.area * body.fine * body.fine
}

/// Что вышло из разброса.
struct Found {
    /// Площадь выбранных частей, которая правда видна.
    live: f32,
    /// Мельче такого шага кандидатов уже не хватит.
    finest: f32,
}

/// Разбросать кандидатов. На части, которые выбрал `own`, их хватит для шага `gap`: он зависит от
/// видимой площади. Остальным достаётся по горстке: по ней видно, где они стоят.
fn cast(
    patches: &mut [Patch],
    own: impl Fn(usize) -> bool,
    gap: impl Fn(f32) -> f32,
    seed: u64,
    halt: &Halt,
) -> Option<Found> {
    /// Столько точек получает и самое мелкое тело.
    const FEWEST: usize = 24;
    /// По стольким видно, какая доля тела снаружи.
    const PROBES: usize = 48;
    /// Столько мерок уходит на точку, спрятанную внутри, и столько на каждого соседа видимой.
    const HIDDEN: f32 = 4.0;
    const SEEN: f32 = 3.0;

    let targets: Vec<(Target, f32)> = throws(patches).collect();
    let probes: Vec<Throw> = (targets.iter().zip(1..))
        .filter(|((target, _), _)| own(target.part))
        .map(|((target, _), number)| Throw {
            target: *target,
            tries: PROBES,
            worth: target.area / PROBES as f32,
            seed: seed ^ (number * 0x9E37),
        })
        .collect();
    let landed = share(halt, &probes, |throw| throw.grains(patches).len())?;
    let (mut live, mut whole, mut work) = (0.0, 0.0, 0.0);
    for (throw, landed) in probes.iter().zip(landed) {
        let Target { part, area, .. } = throw.target;
        let lump = &patches[part].lump;
        let crowd = lump.crowd(&lump.bodies(throw.target.stuff)[throw.target.body]);
        live += throw.worth * landed as f32;
        whole += area;
        let share = landed as f32 / PROBES as f32;
        work += area * (HIDDEN + SEEN * share * crowd);
    }
    // Не видно ничего: пусть снаружи меньше, чем могла заметить проба.
    let live = live.max(whole / (PROBES * probes.len().max(1)) as f32);
    let gap = gap(live).max(0.05);
    let dense = (SPARE * PACKED / (gap * gap)).min(WORK / f32::max(work, 1.0));

    let mut jobs = Vec::new();
    for (target, asked) in targets {
        let asked = if own(target.part) { asked * dense } else { 0.0 };
        let whole = (asked.ceil() as usize).max(FEWEST);
        for from in (0..whole).step_by(PIECE) {
            jobs.push(Throw {
                target,
                tries: PIECE.min(whole - from),
                worth: target.area / whole as f32,
                seed: seed.wrapping_add(jobs.len() as u64 * 977),
            });
        }
    }
    let found = share(halt, &jobs, |throw| throw.grains(patches))?;
    let mut live = 0.0;
    for (throw, grains) in jobs.iter().zip(found) {
        let part = throw.target.part;
        if own(part) {
            live += throw.worth * grains.len() as f32;
        }
        patches[part].grains.extend(grains);
    }
    for (number, patch) in patches.iter_mut().enumerate() {
        patch.gather(seed.wrapping_add(number as u64 * 7919));
    }
    Some(Found {
        live,
        finest: (SPARE * PACKED / dense).sqrt(),
    })
}

impl Patch {
    /// Кандидаты собраны: перемешать их, чтобы сито не шло по телам, и измерить часть.
    fn gather(&mut self, seed: u64) {
        Dice::new(seed).shuffle(&mut self.grains);
        let world: Vec<V3> = self.grains.iter().map(|g| self.rest.point(g.at)).collect();
        if !world.is_empty() {
            self.middle = middle_of(&world);
            self.reach = reach_of(&world, self.middle);
            self.low = world.iter().fold(self.low, |low, at| low.min(at[1]));
        }
    }
}

/// Посадить точку на поверхность части; спрятанная глубоко в другом теле не нужна.
fn seat<'a>(lump: &'a Lump, mut at: V3, near: &mut Near<'a>) -> Option<V3> {
    let deepest = 1.2 + lump.blend;
    if lump.buries(at, deepest) {
        return None;
    }
    lump.near(at, deepest, near);
    let mut off = near.distance(at);
    if off.abs() > deepest {
        return None;
    }
    for _ in 0..4 {
        if off.abs() <= 0.12 {
            break;
        }
        at = add(at, scale(near.normal(at), -off));
        off = near.distance(at);
    }
    (off.abs() <= 0.6).then_some(at)
}

/// Во сколько раз менять шаг, когда точек вышло не столько: сито насыщается, поэтому это не ровно
/// корень. Число измерено на готовых фигурах, и второго прохода почти всегда хватает.
const BEND: f32 = 0.6;

/// Подобрать шаг, при котором на частях, начиная с `from`, точек остаётся сколько нужно или чуть
/// меньше.
fn settle(
    patches: &[Patch],
    from: usize,
    live: f32,
    wanted: usize,
    halt: &Halt,
) -> Option<(f32, Vec<(u32, u32)>)> {
    let mut gap = (PACKED * live / wanted as f32).sqrt().max(0.05);
    let mut kept = Vec::new();
    for _ in 0..5 {
        kept.clear();
        let sifted = share(halt, &patches[from..], |patch| sift(&patch.grains, gap))?;
        for (part, grains) in (from as u32..).zip(sifted) {
            kept.extend(grains.into_iter().map(|grain| (part, grain)));
        }
        // Лишних быть не должно: каждая точка, вынутая из ровного ряда, оставила бы чёрную дырочку.
        let ratio = kept.len() as f32 / wanted as f32;
        if (0.965..=1.0).contains(&ratio) {
            break;
        }
        gap *= (ratio.clamp(0.4, 2.5) / 0.985).powf(BEND);
    }
    Some((gap, kept))
}

/// Закончить оставшиеся точки: направление, тень, цвет.
fn finish(
    figure: &Figure,
    patches: &[Patch],
    kept: &[(u32, u32)],
    gap: f32,
    halt: &Halt,
) -> Option<Vec<Dot>> {
    let light = Light::new(figure, patches);
    let pieces: Vec<&[(u32, u32)]> = kept.chunks(PIECE).collect();
    Some(share(halt, &pieces, |piece| light.finish(piece, gap))?.concat())
}

fn measure(patches: &[Patch]) -> [f32; 2] {
    let all: Vec<V3> = patches
        .iter()
        .flat_map(|p| p.grains.iter().step_by(17).map(|g| p.rest.point(g.at)))
        .collect();
    let (low, high) = corners_of(&all);
    if all.is_empty() {
        return [1.0, 1.0];
    }
    // Рост считается от пола: фигура, висящая в воздухе, так и должна висеть.
    [
        high[1].max(1.0),
        (high[0].abs().max(low[0].abs()) * 2.0).max(1.0),
    ]
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::scene::figure_from_json;

    fn pair() -> Figure {
        figure_from_json(
            r#"{"floor":0,"parts":[
                {"id":"низ","solids":[{"box":[80,10,80],"at":[0,5,0],"ink":"dark"}]},
                {"id":"шар","parent":"низ","at":[0,40,0],"solids":[{"ball":30,"ink":"mint"}]}]}"#,
        )
        .unwrap()
    }

    #[test]
    fn gives_exactly_the_asked_number_evenly_spread() {
        let done = sculpt(&pair(), 6000, 4000, 7, &Halt::default()).unwrap();
        assert_eq!(done.dots.len(), 6000);
        let seen: Vec<_> = done
            .dots
            .iter()
            .filter(|d| d.flags & flag::MUTE == 0)
            .collect();
        assert!((3600..=4000).contains(&seen.len()), "{}", seen.len());
        // Ни одна видимая точка не лежит вплотную к соседке.
        let gap = f32::from(seen[0].gap) * WIDEST / 255.0;
        for (i, a) in seen.iter().enumerate().step_by(97) {
            for b in seen.iter().skip(i + 1).filter(|b| b.part == a.part) {
                let away = crate::math::len(crate::math::sub(a.pos, b.pos));
                assert!(away > gap * 0.8, "{away} при шаге {gap}");
            }
        }
        assert!((done.size[0] - 70.0).abs() < 3.0, "{:?}", done.size);
    }

    const WIDEST: f32 = super::super::WIDEST_GAP;

    #[test]
    fn matter_is_never_lost() {
        let gone = r#"{"parts":[{"id":"а","solids":[{"ball":10},{"ball":30,"cut":true}]}]}"#;
        let done = sculpt(
            &figure_from_json(gone).unwrap(),
            500,
            500,
            1,
            &Halt::default(),
        )
        .unwrap();
        assert_eq!(done.dots.len(), 500);
        assert!(done.dots.iter().all(|dot| dot.flags & flag::MUTE != 0));
        // Самый малый набор точек: две трети меньше, чем просит самая мелкая фигура.
        assert_eq!(enough(100.0, 5_000), 3_333);
    }

    #[test]
    fn the_same_seed_gives_the_same_figure() {
        let (a, b) = (
            sculpt(&pair(), 900, 900, 3, &Halt::default()).unwrap(),
            sculpt(&pair(), 900, 900, 3, &Halt::default()).unwrap(),
        );
        assert_eq!(a.dots, b.dots);
    }

    /// Вокруг тонких строк белый лист рябил чёрными точками, и по краям самих строк шли такие же.
    #[test]
    fn a_line_leaves_the_sheet_under_it_clean() {
        let sheet = r#"{"parts":[{"id":"лист","solids":[{"box":[100,100,5],"ink":"white"},
            {"box":[80,4,3],"at":[0,0,3],"ink":"mint","plain":true},
            {"box":[80,4,3],"at":[0,20,3],"ink":"dark"}]}]}"#;
        let sheet = figure_from_json(sheet).unwrap();
        let done = sculpt(&sheet, 8000, 8000, 5, &Halt::default()).unwrap();
        let front = done.dots.iter().filter(|dot| dot.normal[2] > 120);
        let front = front.filter(|dot| dot.flags & (flag::PLAIN | flag::MUTE) == 0);
        let open: Vec<i8> = front.map(|dot| dot.open).collect();
        assert!(
            open.len() > 1000 && open.iter().all(|open| *open > 120),
            "{open:?}"
        );
        let mut line = done.dots.iter().filter(|dot| dot.ink[0] < 60);
        assert!(line.all(|dot| dot.normal[1] == 0), "бок строки тёмный");
    }

    #[test]
    fn a_ball_shades_the_slab_under_it() {
        let done = sculpt(&pair(), 8000, 8000, 5, &Halt::default()).unwrap();
        let top = |far: bool| {
            let open: Vec<f32> = done
                .dots
                .iter()
                .filter(|d| d.part == 0 && d.normal[1] > 100)
                .filter(|d| (d.pos[0].hypot(d.pos[2]) > 34.0) == far)
                .map(|d| f32::from(d.open))
                .collect();
            open.iter().sum::<f32>() / open.len() as f32
        };
        assert!(
            top(false) + 15.0 < top(true),
            "{} {}",
            top(false),
            top(true)
        );
    }
}
