//! Рендер проверенного SVG в картинку (`resvg`), локально: шрифты системы, без сети и без
//! чтения файлов по ссылкам.

use std::sync::mpsc;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use resvg::{tiny_skia, usvg};

use crate::safety::check_svg;
use crate::svg::SvgError;

/// Наибольшая сторона картинки, пикселей.
pub const MAX_SIDE: u32 = 4096;
/// Меньше этого по длинной стороне не рендерим: вектор растягивается без потерь.
const MIN_SIDE: f32 = 1600.0;
/// Сколько ждём рендер.
const RENDER_WAIT: Duration = Duration::from_secs(20);

/// Готовая картинка.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    /// Ширина, пикселей.
    pub width: u32,
    /// Высота, пикселей.
    pub height: u32,
    /// Файл PNG.
    pub png: Vec<u8>,
    /// Пиксели RGBA (не предумноженные), строки сверху вниз.
    pub rgba: Vec<u8>,
}

impl Image {
    /// Содержимое формата буфера `CF_DIBV5`: заголовок `BITMAPV5HEADER` и пиксели BGRA снизу
    /// вверх. У полностью прозрачных пикселей цвет белый: программы без альфы покажут белое.
    #[must_use]
    pub fn dibv5(&self) -> Vec<u8> {
        const HEADER: u32 = 124;
        let row = self.width as usize * 4;
        let mut out = Vec::with_capacity(HEADER as usize + self.rgba.len());
        let size = u32::try_from(self.rgba.len()).unwrap_or(u32::MAX);
        for v in [HEADER, self.width, self.height] {
            out.extend(v.to_le_bytes());
        }
        out.extend(1u16.to_le_bytes()); // плоскости
        out.extend(32u16.to_le_bytes()); // бит на пиксель
        for v in [0, size, 2835, 2835, 0, 0] {
            out.extend(u32::to_le_bytes(v));
        }
        // Маски R, G, B, A и пространство sRGB.
        for v in [
            0x00FF_0000,
            0x0000_FF00,
            0x0000_00FF,
            0xFF00_0000,
            0x7352_4742,
        ] {
            out.extend(u32::to_le_bytes(v));
        }
        out.resize(108, 0); // концевые точки и гамма
        for v in [4u32, 0, 0, 0] {
            out.extend(v.to_le_bytes());
        }
        if row > 0 {
            for line in self.rgba.chunks_exact(row).rev() {
                for p in line.as_chunks::<4>().0 {
                    let [r, g, b, a] = *p;
                    if a == 0 {
                        out.extend([255, 255, 255, 0]);
                    } else {
                        out.extend([b, g, r, a]);
                    }
                }
            }
        }
        out
    }
}

/// Шрифты системы читаются один раз, при первом тексте.
static FONTS: LazyLock<usvg::FontdbResolver> = LazyLock::new(|| {
    usvg::FontdbResolver::new(|| {
        let mut db = usvg::fontdb::Database::new();
        db.load_system_fonts();
        let (sans, serif) = if cfg!(windows) {
            ("Segoe UI", "Georgia")
        } else {
            ("DejaVu Sans", "DejaVu Serif")
        };
        db.set_sans_serif_family(sans);
        db.set_serif_family(serif);
        Arc::new(db)
    })
});

/// Проверить SVG и отрисовать в картинку: длинная сторона от 1600 до [`MAX_SIDE`].
///
/// # Errors
/// [`SvgError`]: не прошёл проверку, не разобрался или рисуется слишком долго.
pub fn render(svg: &str) -> Result<Image, SvgError> {
    check_svg(svg)?;
    let (tx, rx) = mpsc::channel();
    let owned = svg.to_owned();
    std::thread::Builder::new()
        .name("svg-render".into())
        .spawn(move || {
            let _ = tx.send(draw(&owned));
        })
        .map_err(|_| SvgError::Syntax("render thread"))?;
    rx.recv_timeout(RENDER_WAIT)
        .map_err(|_| SvgError::Unsupported("too slow to render, simplify"))?
}

fn draw(svg: &str) -> Result<Image, SvgError> {
    let options = usvg::Options {
        font_family: "sans-serif".into(),
        ..usvg::Options::default()
    };
    let resolvers = usvg::Resolvers {
        // Картинок нет ни из файлов, ни из `data:`.
        image_href: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _, _| None),
            resolve_string: Box::new(|_, _, _| None),
        },
        font: &*FONTS,
    };
    let tree = usvg::Tree::from_str(svg, &options, &resolvers)
        .map_err(|_| SvgError::Syntax("cannot parse"))?;
    let (w, h) = (tree.size().width(), tree.size().height());
    let long = w.max(h);
    let scale = long.clamp(MIN_SIDE, MAX_SIDE as f32) / long;
    let px = |v: f32| ((v * scale).round() as u32).clamp(1, MAX_SIDE);
    let mut pixmap = tiny_skia::Pixmap::new(px(w), px(h)).ok_or(SvgError::Syntax("canvas size"))?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let png = pixmap
        .encode_png()
        .map_err(|_| SvgError::Syntax("png encoding"))?;
    let rgba = pixmap
        .pixels()
        .iter()
        .flat_map(|p| {
            let c = p.demultiply();
            [c.red(), c.green(), c.blue(), c.alpha()]
        })
        .collect();
    Ok(Image {
        width: pixmap.width(),
        height: pixmap.height(),
        png,
        rgba,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_render_to_a_png_of_the_right_size() {
        for svg in [
            include_str!("../samples/sunset.svg"),
            include_str!("../samples/sleep.svg"),
        ] {
            let image = render(svg).unwrap_or_else(|e| panic!("{e}"));
            assert_eq!((image.width, image.height), (1600, 1000));
            assert!(image.png.starts_with(b"\x89PNG"));
            assert_eq!(image.dibv5().len(), 124 + 1600 * 1000 * 4);
        }
    }
}
