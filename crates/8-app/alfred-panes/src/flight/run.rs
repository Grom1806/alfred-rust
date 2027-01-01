//! Ход полёта: какая сейчас его секунда и когда сменить под слоем само окно.
//!
//! Открытие: точки летят, лист смыкается, под ним показывают окно, и слой уходит. Закрытие: слой
//! кладёт сомкнутый лист поверх окна, окно под ним убирают, и лист рассыпается.

use crate::kit::spread;

/// Во столько раз закрытие быстрее открытия.
const BACK: f32 = 5.0 / 3.0;
/// Столько секунд окно и слой видны вместе: Windows показывает и убирает окна не в тот же миг.
const TOGETHER: f64 = 0.04;

/// Что сделать после кадра.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Ничего: точки в воздухе.
    Air,
    /// Слой закрыл собой место окна: под ним его пора показать или убрать.
    Covered,
    /// Слой больше не нужен.
    Over,
}

/// Ход одного полёта. Время `now` в секундах по часам комнаты.
#[derive(Clone, Copy, Debug)]
pub struct Run {
    /// Сколько он длится.
    whole: f32,
    /// Точки летят обратно в знак.
    back: bool,
    /// С какой секунды полёта он идёт и когда это началось; `None`: лист ещё не рассыпается.
    from: f32,
    clock: Option<f64>,
    /// Сомкнутый лист уже отдан экрану.
    shut: bool,
    /// Когда он закрыл собой место окна.
    covered: Option<f64>,
}

impl Run {
    /// Из знака в окно за столько секунд.
    pub const fn here(whole: f32) -> Self {
        Self {
            whole,
            back: false,
            from: 0.0,
            clock: None,
            shut: false,
            covered: None,
        }
    }

    /// Тот же полёт назад, из окна в знак.
    pub const fn away(whole: f32) -> Self {
        Self {
            back: true,
            from: whole,
            ..Self::here(whole)
        }
    }

    /// Окно закрыли, пока оно собиралось: точки поворачивают с полдороги.
    pub fn turn_back(&mut self, now: f64) {
        let t = self.moment(now).unwrap_or(0.0);
        *self = Self {
            from: t,
            // Сомкнутый лист мог уже показать окно: сначала его надо убрать.
            clock: (t < self.whole).then_some(now),
            shut: self.shut,
            ..Self::away(self.whole)
        };
    }

    /// Какую секунду полёта рисовать. `None`: точки уже в знаке.
    pub fn moment(&self, now: f64) -> Option<f32> {
        let gone = self.clock.map_or(0.0, |clock| (now - clock) as f32);
        if self.back {
            Some(self.from - gone * BACK).filter(|t| *t > 0.0)
        } else {
            Some((self.from + gone).min(self.whole))
        }
    }

    /// Насколько видна тень под листом. У окна она своя: пока оно под слоем, вторая не нужна.
    pub fn shade(&self, t: f32) -> f32 {
        let is_over_window = if self.back {
            self.clock.is_none() && self.covered.is_none()
        } else {
            self.shut
        };
        if is_over_window {
            0.0
        } else {
            spread(0.55, 1.0, t / self.whole)
        }
    }

    /// Кадр секунды `t` отдан экрану.
    pub fn shown(&mut self, t: f32, now: f64) -> Step {
        if t < self.whole {
            self.clock.get_or_insert(now);
            return Step::Air;
        }
        // Экран берёт кадры по одному: попросил второй, значит, первый сомкнутый уже на нём.
        if !std::mem::replace(&mut self.shut, true) {
            return Step::Air;
        }
        if now - *self.covered.get_or_insert(now) < TOGETHER {
            return Step::Covered;
        }
        if self.back {
            self.clock = Some(now);
            Step::Covered
        } else {
            Step::Over
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHOLE: f32 = 0.75;

    /// Прокрутить полёт кадр за кадром: секунда полёта, время и что делать после кадра.
    fn play(mut run: Run, beats: f64) -> Vec<(f32, f64, Step)> {
        let mut seen = Vec::new();
        for n in 0..1_000 {
            let now = 5.0 + f64::from(n) / beats;
            let Some(t) = run.moment(now) else { break };
            let step = run.shown(t, now);
            seen.push((t, now, step));
            if step == Step::Over {
                break;
            }
        }
        seen
    }

    #[test]
    fn the_window_is_swapped_only_under_a_closed_sheet() {
        for beats in [24.0, 60.0, 240.0] {
            for run in [Run::here(WHOLE), Run::away(WHOLE)] {
                let seen = play(run, beats);
                let swap = seen.iter().position(|s| s.2 != Step::Air).unwrap();
                // Кадр до этого тоже сомкнут, и дальше слой ещё закрывает окно.
                assert_eq!(seen[swap].2, Step::Covered);
                assert!(seen[swap - 1].0 >= WHOLE && seen[swap].0 >= WHOLE);
                let last = seen[swap..].iter().rfind(|s| s.0 >= WHOLE).unwrap();
                assert!(last.1 - seen[swap].1 >= TOGETHER);
            }
        }
    }

    #[test]
    fn it_lasts_as_long_as_promised() {
        for (run, promised) in [(Run::here(WHOLE), 0.75), (Run::away(WHOLE), 0.45)] {
            let seen = play(run, 240.0);
            let (first, last) = (seen[0].1, seen[seen.len() - 1].1);
            let spent = last - first;
            assert!(spent >= promised && spent < promised + 0.06, "{spent}");
        }
    }

    #[test]
    fn closed_halfway_the_points_turn_back_from_where_they_are() {
        let mut run = Run::here(WHOLE);
        assert_eq!(run.shown(0.0, 0.0), Step::Air);
        let there = run.moment(0.4).unwrap();
        run.turn_back(0.4);
        assert_eq!(run.moment(0.4), Some(there));
        assert!(run.moment(0.5).unwrap() < there);
        assert_eq!(run.moment(0.7), None);
    }
}
