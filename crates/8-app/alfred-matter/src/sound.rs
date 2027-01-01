//! Звук для волны: громкость последних двух секунд. Самого звука здесь нет, только его сила.

/// Сколько чисел громкости читает видеокарта: от сейчас до [`SPAN`] секунд назад.
pub const STEPS: usize = 128;
/// Сколько секунд видно на волне.
const SPAN: f32 = 1.75;
/// Замеров в секунду.
const RATE: f32 = 60.0;
const KEPT: usize = 120;

/// Громкость во времени.
#[derive(Clone, Debug)]
pub struct Loudness {
    past: [f32; KEPT],
    level: f32,
    owed: f32,
}

impl Default for Loudness {
    fn default() -> Self {
        Self {
            past: [0.0; KEPT],
            level: 0.0,
            owed: 0.0,
        }
    }
}

impl Loudness {
    /// Сейчас слышно `level` (от 0 до 1), с прошлого раза прошло `dt` секунд.
    pub fn hear(&mut self, level: f32, dt: f32) {
        // Вверх быстро, вниз мягко: так громкость ведёт себя на слух. Доли даны на 1/60 секунды:
        // на экране в 240 кадров волна должна жить так же.
        let left: f32 = if level > self.level { 0.45 } else { 0.84 };
        let quick = 1.0 - left.powf(dt * RATE);
        self.level += (level.clamp(0.0, 1.0) - self.level) * quick;
        self.owed = (self.owed + dt * RATE).min(KEPT as f32);
        while self.owed >= 1.0 {
            self.owed -= 1.0;
            self.past.copy_within(..KEPT - 1, 1);
            self.past[0] = self.level;
        }
    }

    /// Громкость сейчас.
    pub fn level(&self) -> f32 {
        self.level
    }

    /// Числа для видеокарты. В тишине волна не лежит мёртвой линией, а едва дышит.
    pub fn fill(&self, time: f32, out: &mut [f32; STEPS]) {
        let breath = 0.05 + 0.03 * (time * 1.4).sin();
        for (i, value) in out.iter_mut().enumerate() {
            let ago = i as f32 / STEPS as f32 * SPAN * RATE;
            let at = (ago as usize).min(KEPT - 2);
            let heard = crate::math::lerp(self.past[at], self.past[at + 1], ago.fract());
            let calm = breath * (0.25 + 0.25 * (i as f32 * 0.16 - time * 1.7).sin());
            *value = heard.max(calm).clamp(0.0, 1.0);
        }
    }
}
