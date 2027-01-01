//! Куда встать окну на другом месте и какой дорогой до него ехать.
//!
//! Только счёт, без Windows: читает и двигает окна `sys::glide`.

use std::f64::consts::PI;

/// Края в точках экрана: левый, верхний, правый, нижний.
pub(crate) type Edges = [i32; 4];

/// Невидимые поля, за которые окно тянут мышью, всегда уже этого. Шире они выходят, только если
/// видимая часть прочитана от прежнего вида окна.
const WIDEST_FIELD: i32 = 48;

/// Окно: рамка, которую понимает система, и видимая часть внутри неё.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Frame {
    /// Рамка вместе с невидимыми полями.
    pub(crate) whole: Edges,
    /// Невидимые поля с каждой стороны.
    fields: Edges,
}

impl Frame {
    /// Рамка `whole`, внутри которой видно `seen`; `None`: видно всю.
    pub(crate) fn new(whole: Edges, seen: Option<Edges>) -> Self {
        let fields = seen
            .map(|seen| {
                [
                    seen[0] - whole[0],
                    seen[1] - whole[1],
                    whole[2] - seen[2],
                    whole[3] - seen[3],
                ]
            })
            .filter(|fields| fields.iter().all(|field| (0..WIDEST_FIELD).contains(field)));
        Self {
            whole,
            fields: fields.unwrap_or_default(),
        }
    }

    /// Видимая часть.
    pub(crate) fn seen(&self) -> Edges {
        let [left, top, right, bottom] = self.whole;
        [
            left + self.fields[0],
            top + self.fields[1],
            right - self.fields[2],
            bottom - self.fields[3],
        ]
    }

    /// Какой нужна рамка, чтобы видимая часть заняла `place`.
    pub(crate) fn around(&self, place: Edges) -> Edges {
        let [left, top, right, bottom] = place;
        [
            left - self.fields[0],
            top - self.fields[1],
            right + self.fields[2],
            bottom + self.fields[3],
        ]
    }
}

/// Ширина и высота.
pub(crate) fn size([left, top, right, bottom]: Edges) -> [i32; 2] {
    [right - left, bottom - top]
}

/// Помещается ли окно целиком в рабочую область.
pub(crate) fn inside(window: Edges, work: Edges) -> bool {
    window[0] >= work[0] && window[1] >= work[1] && window[2] <= work[2] && window[3] <= work[3]
}

/// Во сколько раз меняется каждая сторона по просьбе «поменьше» и «побольше».
const SMALLER: f64 = 0.75;
const LARGER: f64 = 1.35;

/// Окно `window` побольше или поменьше на том же месте рабочей области `work`, не выходя за неё.
pub(crate) fn resized(window: Edges, work: Edges, grow: bool) -> Edges {
    let times = if grow { LARGER } else { SMALLER };
    let [wide, high] = size(window);
    let room = size(work);
    let side = |k: usize, now: i32| whole(f64::from(now) * times).min(room[k]);
    let (w, h) = (side(0, wide), side(1, high));
    // Середина остаётся на месте, пока окно помещается.
    let left = (window[0] + (wide - w) / 2).clamp(work[0], work[2] - w);
    let top = (window[1] + (high - h) / 2).clamp(work[1], work[3] - h);
    [left, top, left + w, top + h]
}

/// Место окна на экране без оглядки на размеры обоих: какая доля свободного места осталась слева и
/// сверху. Стояло у правого края: у правого и встанет.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Spot([f64; 2]);

impl Spot {
    /// Где стоит `window` в рабочей области `work`.
    pub(crate) fn of(window: Edges, work: Edges) -> Self {
        let (wide, room) = (size(window), size(work));
        Self([0, 1].map(|k| {
            let spare = f64::from(room[k] - wide[k]);
            if spare > 0.0 {
                (f64::from(window[k] - work[k]) / spare).clamp(0.0, 1.0)
            } else {
                0.0
            }
        }))
    }

    /// То же место в рабочей области `work` для окна размером `wide`, которое по дороге вырастет в
    /// `grows` раз: у экранов бывает разный масштаб. Что не помещается, ужимается до неё.
    pub(crate) fn within(self, work: Edges, wide: [i32; 2], grows: f64) -> Edges {
        let room = size(work).map(f64::from);
        let [across, down] = [0, 1].map(|k| {
            let side = (f64::from(wide[k]) * grows).min(room[k]);
            let start = whole(f64::from(work[k]) + (room[k] - side) * self.0[k]);
            [start, start + whole(side)]
        });
        [across[0], down[0], across[1], down[1]]
    }

    /// Куда послать окно с другого экрана, чтобы оно попало [`Self::within`]. Размер прежний: на
    /// новом экране система сама умножит его на `grows`, и названный заранее вырос бы дважды.
    pub(crate) fn sent(self, work: Edges, wide: [i32; 2], grows: f64) -> Edges {
        let [left, top, ..] = self.within(work, wide, grows);
        let room = size(work).map(|side| whole(f64::from(side) / grows));
        let [wide, high] = [wide[0].min(room[0]), wide[1].min(room[1])];
        [left, top, left + wide, top + high]
    }
}

/// Дорога окна: трогается и тормозит мягко, посередине чуть приподнята, как будто его несут. Длится
/// она не дольше секунды, но и не меньше половины: быстрее окно оставило бы провожатых позади.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Glide {
    from: [f64; 2],
    to: [f64; 2],
    lift: f64,
    seconds: f64,
}

impl Glide {
    /// От угла `from` до угла `to`. `above`: сколько места над окном, выше него не поднимать.
    pub(crate) fn new(from: [i32; 2], to: [i32; 2], above: i32) -> Self {
        let [from, to] = [from, to].map(|at| at.map(f64::from));
        let way = (to[0] - from[0]).hypot(to[1] - from[1]);
        Self {
            from,
            to,
            lift: (way * 0.04).min(48.0).min(f64::from(above.max(0))),
            seconds: 0.50 + 0.25 * (way / 2500.0).min(1.0),
        }
    }

    /// Где угол окна через `seconds` секунд пути. `None`: доехало.
    pub(crate) fn at(&self, seconds: f64) -> Option<[i32; 2]> {
        let part = (seconds / self.seconds).max(0.0);
        if part >= 1.0 {
            return None;
        }
        let eased = part * part * part * (part * (part * 6.0 - 15.0) + 10.0);
        let [x, y] = [0, 1].map(|k| self.from[k] + (self.to[k] - self.from[k]) * eased);
        Some([whole(x), whole(y - self.lift * (PI * eased).sin())])
    }
}

/// До целой точки экрана.
fn whole(value: f64) -> i32 {
    // Места на экранах до десятков тысяч точек, а лишнее `as` прижмёт к краю.
    #[allow(clippy::cast_possible_truncation)]
    let whole = value.round() as i32;
    whole
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_keeps_its_place_on_another_screen() {
        let (old, new) = ([0, 0, 1920, 1040], [1920, 0, 4480, 1400]);
        // Прижатое вправо остаётся прижатым вправо, верх остаётся верхом.
        let spot = Spot::of([1120, 0, 1920, 600], old);
        assert_eq!(spot.within(new, [800, 600], 1.0), [3680, 0, 4480, 600]);
        // Масштаб нового экрана больше: место считается для выросшего окна, и оно не торчит.
        assert_eq!(spot.within(new, [800, 600], 1.5), [3280, 0, 4480, 900]);
        assert_eq!(spot.sent(new, [800, 600], 1.5), [3280, 0, 4080, 600]);
        // Больше экрана: ужимается до рабочей области.
        let all = Spot::of([-8, -8, 3000, 2000], old);
        assert_eq!(all.sent(new, [3008, 2008], 1.0), new);
        assert!(inside(new, new) && !inside([-8, -8, 3000, 2000], old));
    }

    #[test]
    fn a_resized_window_stays_around_its_middle_and_on_its_screen() {
        let work = [0, 0, 1920, 1040];
        assert_eq!(
            resized([400, 200, 1200, 800], work, false),
            [500, 275, 1100, 725]
        );
        // У края места нет: окно растёт внутрь, а не за экран.
        assert_eq!(
            resized([1520, 0, 1920, 400], work, true),
            [1380, 0, 1920, 540]
        );
        assert_eq!(resized([0, 0, 1900, 1000], work, true), work);
    }

    #[test]
    fn invisible_fields_do_not_shift_the_window() {
        let frame = Frame::new([93, 50, 907, 657], Some([100, 50, 900, 650]));
        assert_eq!(frame.seen(), [100, 50, 900, 650]);
        assert_eq!(frame.around([0, 0, 800, 600]), [-7, 0, 807, 607]);
        // Видимая часть осталась от развёрнутого вида: верить ей нельзя.
        let stale = Frame::new([500, 300, 900, 700], Some([0, 0, 1920, 1040]));
        assert_eq!(stale.seen(), [500, 300, 900, 700]);
    }

    #[test]
    fn a_glide_goes_one_way_and_stops_at_its_end() {
        let glide = Glide::new([200, 300], [2760, 120], 100);
        assert_eq!(glide.at(0.0), Some([200, 300]));
        let way: Vec<_> = (0..)
            .map_while(|step| glide.at(f64::from(step) / 240.0))
            .collect();
        assert!(way.len() < 240, "дольше секунды: {}", way.len());
        assert!(way.windows(2).all(|pair| pair[0][0] <= pair[1][0]));
        let last = way[way.len() - 1];
        assert!(
            (last[0] - 2760).abs() <= 1 && (last[1] - 120).abs() <= 1,
            "{last:?}"
        );
        // Над окном нет места: оно не выезжает за верх экрана.
        let low = Glide::new([0, 0], [1000, 0], 0);
        assert!(
            (0..120)
                .filter_map(|step| low.at(f64::from(step) / 120.0))
                .all(|at| at[1] == 0)
        );
    }
}
