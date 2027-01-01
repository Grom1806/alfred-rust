//! Читаемость: контраст по WCAG. Цвета здесь в виде `0xRRGGBB`.

/// Светлый и тёмный цвета текста, из которых выбирается читаемый.
const LIGHT: u32 = 0x00FF_FFFF;
const DARK: u32 = 0x000F_172A;

/// Меньше этого обычный текст читается плохо.
pub(crate) const NORMAL_TEXT: f64 = 4.5;
/// Порог для крупного текста (от 18 пт).
pub(crate) const LARGE_TEXT: f64 = 3.0;

/// `#RRGGBB` → `0xRRGGBB`.
pub(crate) fn parse(hex: &str) -> u32 {
    hex.strip_prefix('#')
        .and_then(|h| u32::from_str_radix(h, 16).ok())
        .unwrap_or(0)
}

/// Число Office (`BGR`) ↔ `0xRRGGBB`: перестановка в обе стороны одна.
pub(crate) const fn swap(color: u32) -> u32 {
    ((color & 0xff) << 16) | (color & 0xff00) | ((color >> 16) & 0xff)
}

fn luminance(color: u32) -> f64 {
    let [_, r, g, b] = color.to_be_bytes().map(|c| {
        let c = f64::from(c) / 255.0;
        if c <= 0.040_45 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn ratio(a: u32, b: u32) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Худший контраст с фоном (у градиента краёв два).
pub(crate) fn worst(ink: u32, back: &[u32]) -> f64 {
    back.iter().map(|b| ratio(ink, *b)).fold(21.0, f64::min)
}

/// Читаемый на этом фоне цвет текста.
pub(crate) fn ink(back: &[u32]) -> u32 {
    if worst(LIGHT, back) >= worst(DARK, back) {
        LIGHT
    } else {
        DARK
    }
}

/// Тёмный ли фон.
pub(crate) fn is_dark(back: &[u32]) -> bool {
    ink(back) == LIGHT
}
