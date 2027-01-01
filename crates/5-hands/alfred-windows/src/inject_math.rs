//! Чистая арифметика ввода пером и касанием (проверяется на любой ОС).

/// `InjectSyntheticPointerInput` отсчитывает `ptPixelLocation` от левого верхнего угла ВСЕГО
/// виртуального стола, а не от основного экрана, как остальные экранные координаты. Если экран
/// стоит левее или выше основного, координаты без сдвига попадут на другой экран. Способ взят из
/// Cua Driver (MIT, `platform-windows/src/input/inject.rs`, случай #1981); на нашем столе
/// (второй экран правее, начало 0,0) сдвиг нулевой, вживую на сдвинутой раскладке не проверен.
#[must_use]
pub(crate) fn to_injection(sx: i32, sy: i32, virtual_left: i32, virtual_top: i32) -> (i32, i32) {
    (
        sx.saturating_sub(virtual_left),
        sy.saturating_sub(virtual_top),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origin_at_zero_changes_nothing() {
        assert_eq!(to_injection(2600, 100, 0, 0), (2600, 100));
    }

    #[test]
    fn monitor_left_of_primary_shifts_by_the_negative_origin() {
        // Экран слева: начало стола (-1920, 0); точка на основном (100, 50) идёт как (2020, 50).
        assert_eq!(to_injection(100, 50, -1920, 0), (2020, 50));
        assert_eq!(to_injection(-1000, 10, -1920, 0), (920, 10));
    }

    #[test]
    fn extreme_values_do_not_overflow() {
        assert_eq!(to_injection(i32::MAX, 0, i32::MIN, 0).0, i32::MAX);
    }
}
