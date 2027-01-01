//! Слово, раскрошенное на точки: какие узлы ровной сетки попали внутрь букв.

use windows::Win32::Graphics::Direct2D::{
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1CreateFactory, ID2D1Factory,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL,
    IDWriteFontCollection, IDWriteFontFace,
};
use windows::core::{BOOL, HSTRING};
use windows_numerics::Vector2;

use super::{Result, What};
use crate::kit::{Letter, Style};

/// Точки слова, стоящего в одну строку; место считается от его левого верхнего угла. Буква, которой
/// нет в нашем шрифте, точек не даёт.
pub(super) fn grains(
    fonts: &IDWriteFontCollection,
    family: &HSTRING,
    text: &str,
    letters: &[Letter],
    style: &Style,
    step: f32,
) -> Result<Vec<[f32; 2]>> {
    let signs = letters.iter().map(|letter| {
        let sign = text.get(letter.from..).and_then(|t| t.chars().next());
        sign.map_or(0, u32::from)
    });
    let signs: Vec<u32> = signs.collect();
    let steps: Vec<f32> = letters.iter().map(|letter| letter.wide).collect();
    let mut shapes = vec![0_u16; signs.len()];
    let count = signs.len() as u32;
    // SAFETY: во всех списках ровно `count` записей, и они живы до конца вызовов; очертание закрыто
    // раньше, чем его спрашивают.
    let shape = unsafe {
        let face = face(fonts, family)?;
        face.GetGlyphIndices(signs.as_ptr(), count, shapes.as_mut_ptr())
            .what("буквы")?;
        let factory: ID2D1Factory =
            D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).what("буквы")?;
        let shape = factory.CreatePathGeometry().what("буквы")?;
        let pen = shape.Open().what("буквы")?;
        face.GetGlyphRunOutline(
            style.size,
            shapes.as_ptr(),
            Some(steps.as_ptr()),
            None,
            count,
            false,
            false,
            &pen,
        )
        .what("буквы")?;
        pen.Close().what("буквы")?;
        shape
    };
    let wide: f32 = steps.iter().sum();
    let high = style.size * style.lead;
    // Очертание стоит на строке, а она там же, где у обычной надписи.
    let base = style.size * (style.lead / 2.0 + 0.35);
    let mut made = Vec::new();
    for down in 0..(high / step) as usize {
        for along in 0..(wide / step) as usize {
            let [x, y] = [along, down].map(|n| (n as f32 + 0.5) * step);
            // SAFETY: очертание живо и закрыто.
            let inside = unsafe { shape.FillContainsPoint(Vector2::new(x, y - base), None, 0.25) };
            if inside.is_ok_and(BOOL::as_bool) {
                made.push([x, y]);
            }
        }
    }
    Ok(made)
}

/// SAFETY: набор шрифтов жив до конца вызова.
unsafe fn face(fonts: &IDWriteFontCollection, family: &HSTRING) -> Result<IDWriteFontFace> {
    let (mut at, mut known) = (0, BOOL::default());
    // SAFETY: имя кончается нулём, ответы живут до конца вызова.
    unsafe {
        fonts
            .FindFamilyName(family, &raw mut at, &raw mut known)
            .what("шрифт")?;
        fonts
            .GetFontFamily(at)
            .and_then(|family| {
                family.GetFirstMatchingFont(
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    DWRITE_FONT_STYLE_NORMAL,
                )
            })
            .and_then(|font| font.CreateFontFace())
            .what("шрифт")
    }
}
