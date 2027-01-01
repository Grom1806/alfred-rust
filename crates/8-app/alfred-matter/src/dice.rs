//! Случайные числа для раскладки точек. Одинаковое зерно даёт одинаковую фигуру, поэтому её можно
//! сравнивать и показывать повторно; для защиты эти числа не годятся.

/// Генератор `SplitMix64`: одно сложение и три перемешивания на число.
#[derive(Clone, Debug)]
pub(crate) struct Dice(u64);

impl Dice {
    /// Новый бросок с зерном.
    pub(crate) fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x51_7C_C1)
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Число от 0 (включительно) до 1 (не включая).
    pub(crate) fn roll(&mut self) -> f32 {
        // 24 старших бита: столько помещается в мантиссу без округления до единицы.
        (self.next() >> 40) as f32 / 16_777_216.0
    }

    /// Число от -1 до 1.
    pub(crate) fn swing(&mut self) -> f32 {
        self.roll() * 2.0 - 1.0
    }

    /// Номер меньше `count`; при пустом наборе 0.
    pub(crate) fn below(&mut self, count: usize) -> usize {
        if count == 0 {
            return 0;
        }
        (self.next() % count as u64) as usize
    }

    /// Перемешать.
    pub(crate) fn shuffle<T>(&mut self, items: &mut [T]) {
        for last in (1..items.len()).rev() {
            let other = self.below(last + 1);
            items.swap(last, other);
        }
    }
}
