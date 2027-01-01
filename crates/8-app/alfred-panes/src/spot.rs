//! Где встать окну: новому рядом с открытыми, а открытому там, куда его просят подвинуть.

/// Угол и размер на экране, в точках.
pub type Place = [i32; 4];

/// Окно заходит на соседа такой частью меньшего из двух: ради края место, выбранное хозяином, не
/// меняется.
const EDGE: i64 = 20;

/// Угол для окна `own`: рядом с открытыми `taken` и как можно ближе к тому месту, где оно уже стоит.
/// `work` свободная часть экрана, `gap` просвет между окнами. Если свободное место на экране есть, оно
/// найдётся: тогда окно можно сдвинуть к краю соседа или экрана, а здесь сверяются все такие края.
#[must_use]
pub fn beside(own: Place, taken: &[Place], work: Place, gap: i32) -> [i32; 2] {
    let [x, y, wide, high] = own;
    let hidden = |[x, y]: [i32; 2]| -> i64 {
        let seen = taken.iter().map(|other| common([x, y, wide, high], *other));
        seen.sum()
    };
    let covers = |other: &Place| common(own, *other) * EDGE > area(own).min(area(*other));
    if !taken.iter().any(covers) {
        return [x, y];
    }
    // За соседом, перед ним, вровень с его началом и вровень с концом; потом края экрана.
    let edges = |n: usize| -> Vec<i32> {
        let size = own[n + 2];
        let most = work[n] + work[n + 2] - size;
        let near = taken.iter().flat_map(|other| {
            let (from, to) = (other[n], other[n] + other[n + 2]);
            [from, to - size, to + gap, from - gap - size]
        });
        near.chain([work[n] + gap, most - gap])
            .map(|at| at.min(most).max(work[n]))
            .collect()
    };
    let (across, down) = (edges(0), edges(1));
    let ways = across
        .iter()
        .flat_map(|&x| down.iter().map(move |&y| [x, y]));
    let far = |at: [i32; 2]| -> i64 {
        let [dx, dy] = [at[0] - x, at[1] - y].map(i64::from);
        dx * dx + dy * dy
    };
    ways.min_by_key(|&at| (hidden(at), far(at)))
        .unwrap_or([x, y])
}

/// Угол окна `own` у края экрана, в углу или в центре: по каждой стороне -1 начало, 1 конец, 0
/// середина, `None` как стоит. От края остаётся просвет `gap`. Окно больше экрана: видно его начало.
#[must_use]
pub fn aside(own: Place, to: [Option<i8>; 2], work: Place, gap: i32) -> [i32; 2] {
    [0, 1].map(|n| {
        let (from, most) = (work[n], work[n] + work[n + 2] - own[n + 2]);
        let at = match to[n] {
            None => own[n],
            Some(0) => i32::midpoint(from, most),
            Some(side) if side < 0 => from + gap,
            Some(_) => most - gap,
        };
        at.min(most).max(from)
    })
}

/// Окно `own` другого размера вокруг своей середины, а у края экрана от этого края. Больше экрана оно
/// не бывает и за край не уходит.
#[must_use]
pub fn around(own: Place, size: [i32; 2], work: Place, gap: i32) -> Place {
    let sides = [0, 1].map(|n| size[n].min(work[n + 2]));
    let [x, y] = [0, 1].map(|n| {
        let (from, to) = (work[n], work[n] + work[n + 2]);
        let more = own[n + 2] - sides[n];
        let is_near = (own[n] <= from + gap, own[n] + own[n + 2] >= to - gap);
        let at = match is_near {
            (true, false) => own[n],
            (false, true) => own[n] + more,
            _ => own[n] + more / 2,
        };
        at.min(to - sides[n]).max(from)
    });
    [x, y, sides[0], sides[1]]
}

/// То же место на другом экране: свободное вокруг окна делится в той же доле. `zoom`: во сколько раз
/// там крупнее точки.
#[must_use]
pub fn across(own: Place, from: Place, to: Place, zoom: f32) -> Place {
    let sides = [0, 1].map(|n| ((own[n + 2] as f32 * zoom).round() as i32).min(to[n + 2]));
    let [x, y] = [0, 1].map(|n| {
        let was = (from[n + 2] - own[n + 2]).max(1) as f32;
        let share = ((own[n] - from[n]) as f32 / was).clamp(0.0, 1.0);
        to[n] + ((to[n + 2] - sides[n]) as f32 * share).round() as i32
    });
    [x, y, sides[0], sides[1]]
}

fn area([_, _, wide, high]: Place) -> i64 {
    i64::from(wide) * i64::from(high)
}

/// Сколько точек экрана у прямоугольников общие.
fn common(one: Place, other: Place) -> i64 {
    let side = |n: usize| {
        let from = one[n].max(other[n]);
        let to = (one[n] + one[n + 2]).min(other[n] + other[n + 2]);
        i64::from((to - from).max(0))
    };
    side(0) * side(1)
}

#[cfg(test)]
mod tests {
    use super::{Place, across, around, aside, beside, common};

    const WORK: Place = [0, 0, 2560, 1400];

    /// Окно `size` посередине, как встаёт новое.
    fn middle([wide, high]: [i32; 2]) -> Place {
        [(2560 - wide) / 2, (1400 - high) / 2, wide, high]
    }

    #[test]
    fn a_new_window_stands_beside_the_open_ones() {
        let mut open = vec![middle([380, 520])];
        for size in [[360, 300], [320, 420], [300, 300], [700, 500], [360, 300]] {
            let own = middle(size);
            let [x, y] = beside(own, &open, WORK, 20);
            let own = [x, y, own[2], own[3]];
            let hidden: i64 = open.iter().map(|other| common(own, *other)).sum();
            assert_eq!(hidden, 0, "{own:?} на {open:?}");
            assert!(x >= 0 && y >= 0 && x + own[2] <= 2560 && y + own[3] <= 1400);
            open.push(own);
        }
        // Таймер встал справа от списка, верхние края вровень.
        assert_eq!(open[1], [1490, 440, 360, 300]);
    }

    #[test]
    fn a_window_moves_only_when_it_would_hide_another() {
        let list = [100, 100, 380, 520];
        for free in [[600, 100, 360, 300], [470, 110, 360, 300]] {
            assert_eq!(beside(free, &[list], WORK, 20), [free[0], free[1]]);
        }
        // Маленькое окно целиком под большим.
        let [x, y] = beside(middle([1100, 700]), &[middle([200, 200])], WORK, 20);
        assert_eq!([x, y], [1400, 600]);
        // Экран занят целиком: окно остаётся на нём и закрывает как можно меньше.
        let all = [0, 0, 2560, 1400];
        let [x, y] = beside([1000, 500, 360, 300], &[all], WORK, 20);
        assert!(x >= 0 && y >= 0 && x + 360 <= 2560 && y + 300 <= 1400);
    }

    #[test]
    fn an_open_window_goes_where_it_is_asked_and_stays_on_the_screen() {
        let own = [700, 300, 400, 500];
        let corner = aside(own, [Some(1), Some(-1)], WORK, 20);
        assert_eq!(corner, [2560 - 400 - 20, 20]);
        assert_eq!(aside(own, [Some(-1), None], WORK, 20), [20, 300]);
        assert_eq!(aside(own, [Some(0), Some(0)], WORK, 20), [1080, 450]);
        // Больше и меньше вокруг середины, а прижатое к краю остаётся у края.
        let more = around(own, [500, 624], WORK, 20);
        assert_eq!(more, [650, 238, 500, 624]);
        assert_eq!(around(more, [300, 220], WORK, 20), [750, 440, 300, 220]);
        let edge = around([2140, 20, 400, 500], [500, 625], WORK, 20);
        assert_eq!(edge, [2040, 20, 500, 625]);
        assert_eq!(around(own, [9_000, 9_000], WORK, 20), WORK);
        // Второй экран слева, меньше и крупнее точками: угол остаётся углом.
        let left = [-1920, 0, 1920, 1040];
        let there = across([2140, 880, 400, 500], WORK, left, 1.5);
        assert_eq!(there, [-1920 + 1308, 284, 600, 750]);
        assert_eq!(
            across([2160, 900, 400, 500], WORK, left, 1.0),
            [-400, 540, 400, 500]
        );
    }
}
