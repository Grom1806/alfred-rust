//! Полоска красок: точные цвета без окна выбора цвета. Рисунок начинается на своём листе, у
//! которого под белым полем лежит ряд квадратиков нужных цветов, как краски на палитре художника.
//! Цвет берётся пипеткой программы: одно нажатие на инструмент и один щелчок по квадратику.
//! Подходит любой программе, которая открывает PNG и умеет брать цвет с холста.

use crate::canvas::Bitmap;
use crate::paint::Screen;
use crate::plan::{CanvasRect, ScreenPt, Stroke};
use crate::raster::Image;
use crate::scene::Rgb;

/// Самое большое белое поле листа: входит в окно на экране 1920×1080 вместе с лентой программы.
const FIELD: (usize, usize) = (1152, 616);
/// Пустая часть полоски между полем и красками: широкая кисть у края поля заходит за него на
/// половину своей толщины и без отступа замазала бы краски.
const GAP: usize = 32;
/// Место под одну краску и сторона её квадратика, пикселей.
const SLOT: usize = 32;
const CELL: usize = 24;
/// Высота всей полоски.
const STRIP: usize = GAP + SLOT;
/// Серый фон полоски: белое поле кончается ровно на её краю.
const BACK: Rgb = Rgb(200, 200, 200);
/// Белый лист, найденный по пикселям, меньше настоящего на два пикселя с каждой стороны.
const INSET: i32 = 2;
/// Чёрный нужен всегда: им измеряются кисти.
const BLACK: Rgb = Rgb(0, 0, 0);
/// Белым в конце закрашивают саму полоску.
pub const WHITE: Rgb = Rgb(255, 255, 255);
/// Сколько красок готовим на рисунок: смена цвета почти ничего не стоит.
pub const COLORS: usize = 28;

/// Лист с полоской красок: цвета по порядку слева направо.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dabs {
    colors: Vec<Rgb>,
    /// Белое поле под этот рисунок, пикселей.
    field: (usize, usize),
}

/// Поле с пропорциями картинки: рисунок ложится в край, без белых полос. Уже ряда красок поле не
/// бывает, а ниже половины самого большого его не отличить от белых мест окна.
fn field_for((iw, ih): (usize, usize)) -> Option<(usize, usize)> {
    if iw == 0 || ih == 0 {
        return None;
    }
    let row = (COLORS + 2) * SLOT;
    let wide = (iw * FIELD.1 / ih).clamp(row, FIELD.0);
    let high = (ih * wide / iw).clamp(FIELD.1 / 2, FIELD.1);
    Some((wide, high))
}

impl Dabs {
    /// Краски для картинки: чёрный, белый и главные цвета образца. `None` — картинка пуста.
    #[must_use]
    pub fn mix(image: &Image) -> Option<Self> {
        let mut colors = vec![BLACK, WHITE];
        let field = field_for((image.width as usize, image.height as usize))?;
        for c in Bitmap::fit(image, field.0, field.1)?.palette(COLORS) {
            if !colors.contains(&c) {
                colors.push(c);
            }
        }
        Some(Self { colors, field })
    }

    /// Ровно эти краски для листа с пропорциями `size`. Больше [`COLORS`] своих не помещается:
    /// лишние с конца отбрасываются.
    #[must_use]
    pub fn of(own: &[Rgb], size: (usize, usize)) -> Option<Self> {
        let mut colors = vec![BLACK, WHITE];
        for &c in own {
            if colors.len() < COLORS + 2 && !colors.contains(&c) {
                colors.push(c);
            }
        }
        Some(Self {
            colors,
            field: field_for(size)?,
        })
    }

    /// Готовые цвета.
    #[must_use]
    pub fn colors(&self) -> &[Rgb] {
        &self.colors
    }

    /// Лист: белое поле и полоска красок под ним.
    #[must_use]
    pub fn sheet(&self) -> Bitmap {
        let (w, h) = self.field;
        let mut sheet = Bitmap::white(w, h + STRIP);
        sheet.px[w * h..].fill(BACK);
        for (i, &c) in self.colors.iter().enumerate() {
            let (cx, cy) = self.cell_center(i);
            for y in cy - CELL / 2..cy + CELL / 2 {
                sheet.px[y * w + cx - CELL / 2..y * w + cx + CELL / 2].fill(c);
            }
        }
        sheet
    }

    /// Найти краски на экране под белым полем `canvas`. Каждый квадратик сверяется с экраном:
    /// это доказывает и масштаб листа, и то, что открыт именно он. `None` — хоть один не совпал.
    pub fn locate(&self, screen: &mut dyn Screen, canvas: CanvasRect) -> Option<Located> {
        let (left, top) = (canvas.left - INSET, canvas.top - INSET);
        let scale = f64::from(canvas.width() + 2 * INSET) / self.field.0 as f64;
        let at = |x: usize, y: usize| ScreenPt {
            x: left + (x as f64 * scale).round() as i32,
            y: top + (y as f64 * scale).round() as i32,
        };
        let dabs: Vec<(Rgb, ScreenPt)> = self
            .colors
            .iter()
            .enumerate()
            .map(|(i, &c)| {
                let (x, y) = self.cell_center(i);
                (c, at(x, y))
            })
            .collect();
        dabs.iter()
            .all(|(c, p)| screen.pixel(p.x, p.y) == Some(*c))
            .then(|| Located {
                dabs,
                strip: CanvasRect {
                    left,
                    top: at(0, self.field.1).y,
                    right: at(self.field.0, 0).x,
                    bottom: at(0, self.field.1 + STRIP).y,
                },
            })
    }

    /// Середина квадратика номер `i` на листе.
    const fn cell_center(&self, i: usize) -> (usize, usize) {
        (SLOT / 2 + i * SLOT, self.field.1 + GAP + SLOT / 2)
    }
}

/// Краски, найденные на экране.
#[derive(Debug, Clone)]
pub struct Located {
    dabs: Vec<(Rgb, ScreenPt)>,
    /// Вся полоска: в конце её закрашивают.
    pub strip: CanvasRect,
}

impl Located {
    /// Где на экране краска этого цвета.
    #[must_use]
    pub fn find(&self, c: Rgb) -> Option<ScreenPt> {
        self.dabs.iter().find(|(d, _)| *d == c).map(|(_, p)| *p)
    }

    /// Видна ли ещё хоть одна краска: после закраски белым не должно остаться ни одной.
    pub fn visible(&self, screen: &mut dyn Screen) -> bool {
        self.dabs
            .iter()
            .any(|(c, p)| *c != WHITE && screen.pixel(p.x, p.y) == Some(*c))
    }

    /// Мазки, которые прячут полоску: ряды кисти `size` цветом `color`, не заходя на рисунок.
    #[must_use]
    pub fn cover(&self, color: Rgb, size: u8) -> Vec<Stroke> {
        let half = i32::from(size) / 2;
        let step = usize::from(size.max(2) / 2);
        (self.strip.top + half..self.strip.bottom + half)
            .step_by(step)
            .map(|y| Stroke {
                pts: vec![
                    ScreenPt {
                        x: self.strip.left,
                        y,
                    },
                    ScreenPt {
                        x: self.strip.right,
                        y,
                    },
                ],
                color,
                size,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]
    use super::*;
    use alfred_domain::WindowRef;

    /// Экран, где лист показан с отступом и растянут в `zoom` раз.
    struct Shown(Bitmap, i32, f64);
    impl Screen for Shown {
        fn pixel(&mut self, x: i32, y: i32) -> Option<Rgb> {
            let to = |v: i32| (f64::from(v - self.1) / self.2).floor();
            let (x, y) = (to(x), to(y));
            let inside = x >= 0.0 && y >= 0.0 && x < self.0.w as f64 && y < self.0.h as f64;
            Some(if inside {
                self.0.px[y as usize * self.0.w + x as usize]
            } else {
                Rgb(230, 230, 230)
            })
        }
        fn window_rect(&mut self, _: WindowRef) -> Option<CanvasRect> {
            None
        }
        fn foreground(&mut self) -> Option<WindowRef> {
            None
        }
    }

    #[test]
    fn a_very_wide_or_tall_picture_still_gets_a_sheet_that_can_be_found() {
        for size in ["1600 200", "200 1600"] {
            let (w, h) = size.split_once(' ').expect("размер");
            let svg = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}"><rect width="60" height="60" fill="red"/></svg>"#
            );
            let dabs = Dabs::mix(&crate::render(&svg).expect("рисунок")).expect("краски");
            let mut screen = Shown(dabs.sheet(), 200, 1.0);
            let window = CanvasRect {
                left: 0,
                top: 0,
                right: 1700,
                bottom: 1000,
            };
            let canvas = crate::paint::find_canvas(&mut screen, window).expect("поле");
            assert!(dabs.locate(&mut screen, canvas).is_some(), "{size}");
        }
    }

    #[test]
    fn dabs_are_found_on_the_screen_only_on_their_own_sheet() {
        let image = crate::render(include_str!("../samples/lake.svg")).expect("образец");
        let dabs = Dabs::mix(&image).expect("краски");
        assert!(dabs.colors().len() > 20);
        for zoom in [1.0, 1.25, 0.75] {
            let window = CanvasRect {
                left: 0,
                top: 0,
                right: 1700,
                bottom: 1000,
            };
            let mut screen = Shown(dabs.sheet(), 60, zoom);
            let canvas = crate::paint::find_canvas(&mut screen, window).expect("поле");
            let found = dabs.locate(&mut screen, canvas).expect("краски видны");
            assert!((found.strip.top - canvas.bottom).abs() <= 3, "{zoom}");
            // Самая широкая кисть по нижнему краю поля не достаёт до красок.
            let widest = crate::painter::Style::default().brushes[0];
            let reach = canvas.bottom + i32::from(widest) / 2;
            assert!(found.dabs.iter().all(|(_, p)| p.y > reach), "{zoom}");
            // На чужом белом листе красок нет.
            let mut blank = Shown(Bitmap::white(FIELD.0, FIELD.1 + STRIP), 60, zoom);
            assert!(dabs.locate(&mut blank, canvas).is_none());
        }
    }
}
