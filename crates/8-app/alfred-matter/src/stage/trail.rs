//! След обхвата: где окно было последние полсекунды.
//!
//! По нему часть точек отстаёт от окна и догоняет его той же дорогой. Считать хвост по скорости
//! нельзя: окно пролетает экран быстрее, чем за секунду, и точки унесло бы далеко за то место,
//! откуда оно тронулось.

use std::collections::VecDeque;

use super::rebase::Shift;
use crate::form::Rect;
use crate::math::lerp;

/// Сдвиги идут через такую долю секунды; столько же записано в `sim.hlsl`.
const STEP: f32 = 1.0 / 60.0;
/// Сколько их: дальше самого давнего ни одна точка не отстаёт.
pub(super) const LAGS: usize = 32;
const LONGEST: f32 = (LAGS - 1) as f32 * STEP;

/// След одного окна.
#[derive(Debug, Default)]
pub(super) struct Trail {
    /// Секунда и где окно было в неё, последние в конце.
    places: VecDeque<(f32, Rect)>,
}

impl Trail {
    /// Столько хвост ещё едет после того, как окно встало: самый давний сдвиг и один долгий кадр.
    pub(super) const LASTS: f32 = 0.55;

    /// Окно другое, прежняя дорога не его.
    pub(super) fn clear(&mut self) {
        self.places.clear();
    }

    /// В секунду `time` окно здесь.
    pub(super) fn mark(&mut self, time: f32, window: Rect) {
        self.places.push_back((time, window));
        // Одно место старше самого давнего сдвига остаётся: без него у того не было бы начала.
        let old = time - LONGEST;
        while self.places.get(1).is_some_and(|(next, _)| *next <= old) {
            self.places.pop_front();
        }
    }

    /// Сцена перешла на другой экран: дорога остаётся под точками.
    pub(super) fn rebase(&mut self, shift: Shift) {
        for (_, window) in &mut self.places {
            *window = shift.rect(*window);
        }
    }

    /// Чем прежнее место окна отличалось от нынешнего: сейчас, 1/60 секунды назад, 2/60 и так далее.
    /// В строке сдвиг угла и насколько окно было шире и выше, в долях нынешней ширины и высоты:
    /// развёрнутое стягивается в руку, и точка с его правого края догоняет правый, а не левый.
    pub(super) fn lags(&self) -> [[f32; 4]; LAGS] {
        let Some(&(now, is)) = self.places.back() else {
            return [[0.0; 4]; LAGS];
        };
        let more = |was: f32, is: f32| was / is.max(1.0) - 1.0;
        std::array::from_fn(|step| {
            let was = self.place_at(now - step as f32 * STEP).unwrap_or(is);
            [
                was.x - is.x,
                was.y - is.y,
                more(was.w, is.w),
                more(was.h, is.h),
            ]
        })
    }

    /// Где окно было в секунду `when`. Раньше первого известного места оно стояло там же: иначе
    /// самые поздние точки прыгали бы, как только след дорастёт до них.
    fn place_at(&self, when: f32) -> Option<Rect> {
        let next = self.places.partition_point(|(time, _)| *time <= when);
        let was = next.checked_sub(1).and_then(|last| self.places.get(last));
        match (was, self.places.get(next)) {
            (Some(&(since, from)), Some(&(until, to))) => {
                let part = (when - since) / (until - since);
                Some(Rect {
                    x: lerp(from.x, to.x, part),
                    y: lerp(from.y, to.y, part),
                    w: lerp(from.w, to.w, part),
                    h: lerp(from.h, to.h, part),
                })
            }
            (Some(&(_, at)), None) | (None, Some(&(_, at))) => Some(at),
            (None, None) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cloud::rope;
    use crate::flow::Manner;
    use crate::form::{Form, Rect, waiting};
    use crate::stage::Stage;

    const STILL: [[f32; 4]; LAGS] = [[0.0; 4]; LAGS];

    #[test]
    fn a_dot_that_is_late_stands_where_the_window_was() {
        const FRAME: f32 = 1.0 / 240.0;
        let mut trail = Trail::default();
        assert_eq!(trail.lags(), STILL);
        // Окно едет вправо и вверх, 1200 и 300 единиц в секунду.
        let place = |time: f32| Rect {
            x: 100.0 + 1200.0 * time,
            y: 500.0 - 300.0 * time,
            w: 400.0,
            h: 300.0,
        };
        for frame in 0..=240 {
            let time = frame as f32 * FRAME;
            trail.mark(time, place(time));
        }
        for (step, [x, y, wide, high]) in trail.lags().into_iter().enumerate() {
            let ago = step as f32 / 60.0;
            let gap = (x + 1200.0 * ago).hypot(y - 300.0 * ago);
            assert!(gap < 0.1 && wide.hypot(high) < 1e-6, "{ago}: {x} {y}");
        }
        assert!(trail.places.len() < 130);

        // Встало: через полсекунды догонять нечего.
        for frame in 241..=385 {
            trail.mark(frame as f32 * FRAME, place(1.0));
        }
        assert_eq!(trail.lags(), STILL);

        // Развёрнутое окно сжалось на месте: поздняя точка с правого края ещё у прежнего края.
        let small = Rect {
            x: 300.0,
            y: 200.0,
            w: 500.0,
            h: 250.0,
        };
        let whole = Rect {
            x: 0.0,
            y: 0.0,
            w: 2000.0,
            h: 1000.0,
        };
        let mut trail = Trail::default();
        trail.mark(0.0, whole);
        trail.mark(0.1, small);
        let [x, y, wide, high] = trail.lags()[10];
        assert_eq!((small.x + x, small.y + y), (0.0, 0.0));
        let far = [small.w * (1.0 + wide), small.h * (1.0 + high)];
        assert_eq!(far, [whole.w, whole.h]);
    }

    #[test]
    fn the_tail_follows_to_another_screen_and_then_the_stage_sleeps() {
        const FRAME: f32 = 1.0 / 60.0;
        let window = |x: f32| Rect {
            x,
            y: 200.0,
            w: 380.0,
            h: 240.0,
        };
        let run = |stage: &mut Stage, frames: usize| {
            (0..frames).for_each(|_| stage.advance(FRAME));
        };
        let mut stage = Stage::new(2000, [1600.0, 900.0], 1.5);
        let hug = Form::Rope {
            window: window(100.0),
            grip: 0.4,
        };
        stage.begin(
            stage
                .plan(rope(2000, window(100.0)), hug, Manner::HUG)
                .run(),
        );
        run(&mut stage, 120);
        assert_eq!(stage.frame().trail, STILL);
        for frame in 1..=20 {
            stage.follow(window(100.0 + 30.0 * frame as f32), 1.0, FRAME);
            stage.advance(FRAME);
        }
        let was = stage.frame().trail;
        // Окно едет только треть секунды, а до этого стояло: дальше того места не отстаёт никто.
        assert!((was[10][0] + 300.0).abs() < 0.1 && (was[31][0] + 600.0).abs() < 0.1);

        let shift = Shift {
            by: [2560.0, 40.0],
            grow: 1.5,
        };
        stage.rebase([4160.0, 1440.0], 1.0, shift);
        // Окно уже стоит, а кадры нужны на каждом такте экрана: хвост ещё едет.
        run(&mut stage, 10);
        assert!(!stage.is_calm());
        // Точки пошли от окна прочь, и хвост дотекает к нему той же дорогой.
        let away = Stage::away([4160.0, 1440.0]);
        stage.begin(stage.plan(waiting(2000), away, Manner::HUG).run());
        run(&mut stage, 1);
        let is = stage.frame().trail;
        assert!((is[21][0] - was[10][0] * 1.5).abs() < 0.1, "{is:?}");
        assert!(is.iter().all(|lag| lag[1].abs() < 0.01));
        run(&mut stage, 22);
        assert_eq!(stage.frame().trail, STILL);
        run(&mut stage, 90);
        assert!(stage.is_empty() && !stage.alive());
    }
}
