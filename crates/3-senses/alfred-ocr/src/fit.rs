//! Кусок больше предела распознавания уменьшается в целое число раз.

/// Уменьшить BGRA `width`×`height` так, чтобы обе стороны были не больше `limit`. Возвращает
/// пиксели, новые ширину и высоту и во сколько раз уменьшено. `None`: размеры не сходятся с
/// длиной, предел нулевой или картинка тоньше, чем кратность уменьшения.
pub(crate) fn fit(
    bgra: &[u8],
    width: usize,
    height: usize,
    limit: usize,
) -> Option<(Vec<u8>, usize, usize, usize)> {
    if width == 0 || height == 0 || width.checked_mul(height)?.checked_mul(4)? != bgra.len() {
        return None;
    }
    let factor = width.max(height).div_ceil(limit.max(1));
    if factor == 1 {
        return Some((bgra.to_vec(), width, height, 1));
    }
    let (w, h) = (width / factor, height / factor);
    if limit == 0 || w == 0 || h == 0 {
        return None;
    }
    let mut out = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            let mut sum = [0usize; 4];
            for sy in y * factor..(y + 1) * factor {
                let start = (sy * width + x * factor) * 4;
                for px in bgra[start..start + factor * 4].as_chunks::<4>().0 {
                    for (s, &c) in sum.iter_mut().zip(px) {
                        *s += usize::from(c);
                    }
                }
            }
            out.extend(sum.map(|s| u8::try_from(s / (factor * factor)).unwrap_or(u8::MAX)));
        }
    }
    Some((out, w, h, factor))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_is_untouched_big_is_averaged() {
        let px: Vec<u8> = [[0u8; 4], [100; 4], [0; 4], [100; 4]].concat();
        assert_eq!(fit(&px, 2, 2, 10), Some((px.clone(), 2, 2, 1)));
        assert_eq!(fit(&px, 2, 2, 1), Some((vec![50; 4], 1, 1, 2)));
        assert!(fit(&px, 3, 2, 10).is_none());
        assert!(fit(&px, 4, 1, 1).is_none());
    }
}
