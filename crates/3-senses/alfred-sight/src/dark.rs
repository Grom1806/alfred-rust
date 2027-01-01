//! Пустой кадр: окна на `DirectX` при обычном снимке отдают заголовок и чёрное поле.

/// Сверху это заголовок окна (с запасом на масштаб 200 %).
const TITLE: usize = 64;
/// По бокам и снизу это рамка и невидимый край окна.
const EDGE: usize = 16;
/// Ярче этого точка уже не чёрная.
const BLACK: u8 = 8;
/// Нечёрных точек не больше одной на столько: пустой кадр.
const RARE: usize = 200;

/// Черно ли всё внутри окна. `bgrx` шириной `width`, сверху вниз. Окно меньше своей рамки не
/// судится.
#[must_use]
pub fn dark_inside(bgrx: &[u8], width: usize) -> bool {
    let height = bgrx.len().checked_div(width * 4).unwrap_or(0);
    if width <= EDGE * 2 || height <= TITLE + EDGE {
        return false;
    }
    let inner = (width - EDGE * 2) * (height - TITLE - EDGE);
    let lit = bgrx
        .chunks_exact(width * 4)
        .take(height - EDGE)
        .skip(TITLE)
        .flat_map(|row| row[EDGE * 4..(width - EDGE) * 4].as_chunks::<4>().0)
        .filter(|p| p[0] > BLACK || p[1] > BLACK || p[2] > BLACK);
    lit.take(inner / RARE + 1).count() <= inner / RARE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_bar_over_black_is_an_empty_frame() {
        let (w, h) = (320, 240);
        let mut frame = vec![0u8; w * h * 4];
        frame[..w * 40 * 4].fill(230);
        assert!(dark_inside(&frame, w));
        // Нарисованное внутри: кадр настоящий.
        for y in 100..140 {
            frame[(y * w + 100) * 4..(y * w + 160) * 4].fill(200);
        }
        assert!(!dark_inside(&frame, w));
    }
}
