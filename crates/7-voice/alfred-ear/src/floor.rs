//! Самое тихое за последние секунды: по нему виден новый постоянный шум.
//!
//! Плавающая оценка шума учится только в тишине. Включившийся вентилятор громче порога, тишины
//! больше нет, и без этой поправки детектор навсегда счёл бы его речью. В живой речи между
//! звуками всегда есть почти тихие кадры, в ровном шуме их нет.

/// Кадров в одном отрезке (2 с); помнятся два, то есть от 2 до 4 секунд.
const SPAN: u32 = 100;
/// Самый тихий кадр шума тише его среднего уровня; поправка возвращает среднее.
const BIAS: f32 = 1.5;

/// Наименьшая энергия кадра за последние 2–4 секунды.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Quietest {
    now: f32,
    before: Option<f32>,
    frames: u32,
}

impl Quietest {
    pub(crate) const fn new() -> Self {
        Self {
            now: f32::INFINITY,
            before: None,
            frames: 0,
        }
    }

    /// Учесть кадр и поднять оценку шума, если тише уже давно не бывает.
    pub(crate) fn lift(&mut self, energy: f32, floor: f32) -> f32 {
        self.now = self.now.min(energy);
        self.frames += 1;
        let lifted = self
            .before
            .map_or(floor, |b| floor.max(b.min(self.now) * BIAS));
        if self.frames == SPAN {
            *self = Self {
                before: Some(self.now),
                ..Self::new()
            };
        }
        lifted
    }
}
