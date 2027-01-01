//! Живопись слоями: готовая картинка-образец превращается в мазки разной толщины.
//!
//! Порядок как у художника: крупная кисть кладёт большие пятна, каждая следующая, более мелкая,
//! ложится только там, где холст ещё отличается от образца. Мазок идёт вдоль края формы, а не
//! поперёк, поэтому контуры остаются чистыми. План сразу проигрывается на виртуальном холсте:
//! так известно, насколько выйдет похоже, ещё до первого движения мыши.
//!
//! Идея слоёв: A. Hertzmann, «Painterly Rendering with Curved Brush Strokes of Multiple Sizes».

use crate::canvas::{Bitmap, blur, detail_score, score};
use crate::plan::{CanvasRect, Plan, ScreenPt, Stroke};
use crate::raster::Image;
use crate::scene::Rgb;

/// Сколько процентов остатка берёт слой, пока впереди есть более мелкие.
const LAYER_SHARE: usize = 50;
/// Шаг сетки мазков круглой кисти в долях поперечника: 1/√2, круг накрывает клетку.
const ROUND_GRID: f32 = std::f32::consts::FRAC_1_SQRT_2;
/// Точек в мазке, не больше: длинные мазки похожи не лучше, а времени мышь тратит вдвое больше.
const MAX_POINTS: usize = 10;

/// Настройка живописи: её и подбирает тренировка.
#[derive(Debug, Clone, PartialEq)]
pub struct Style {
    /// Толщины кисти по слоям, от крупной к мелкой.
    pub brushes: Vec<u8>,
    /// Сколько своих цветов смешать.
    pub colors: usize,
    /// Отличие от образца (0..255), с которого мелкий слой кладёт мазок.
    pub tolerance: f32,
    /// Предел мазков на весь рисунок.
    pub max_strokes: usize,
    /// Кисти не толще этого мазком квадратны, остальные круглы (измеряется в программе).
    pub square_max: u8,
    /// Готовые цвета программы: если не пусто, рисуем только ими, а свои не смешиваем.
    pub fixed: Vec<Rgb>,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            brushes: vec![40, 18, 8, 4, 2],
            // 20 цветов вместо 28: на 4000 мазков смен цвета 88 вместо 119, сходство ниже на 1,7
            // (82,1 против 83,9), а каждая смена в программе стоит около секунды.
            colors: 20,
            tolerance: 14.0,
            max_strokes: 12_000,
            square_max: 0,
            fixed: Vec::new(),
        }
    }
}

/// План живописи вместе с тем, что должно получиться.
#[derive(Debug, Clone)]
pub struct Painting {
    /// Мазки в координатах экрана.
    pub plan: Plan,
    /// Цвета, которые понадобятся.
    pub palette: Vec<Rgb>,
    /// Образец, вписанный в холст.
    pub target: Bitmap,
    /// Холст после всех мазков, как его видит расчёт.
    pub preview: Bitmap,
    /// Сходство с образцом, 0..100.
    pub score: f32,
    /// Сходство в местах деталей, 0..100. Узнаваемость определяет меньшее из двух.
    pub detail: f32,
}

/// Разложить картинку на мазки для холста `rect`. `None`: холст мал или картинка пуста.
#[must_use]
pub fn paint_plan(image: &Image, rect: CanvasRect, style: &Style) -> Option<Painting> {
    if !rect.usable() {
        return None;
    }
    let target = Bitmap::fit(image, rect.width() as usize, rect.height() as usize)?;
    let palette = if style.fixed.is_empty() {
        target.palette(style.colors)
    } else {
        style.fixed.clone()
    };
    let mut canvas = Bitmap::white(target.w, target.h);
    let mut plan = Plan::default();
    for (n, &size) in style.brushes.iter().enumerate() {
        let left = style.max_strokes.saturating_sub(plan.strokes.len());
        if left == 0 {
            break;
        }
        // Крупным слоям прощается больше: их поправят мелкие.
        let finer = (style.brushes.len() - 1 - n) as f32;
        let layer = Layer {
            reference: &blur(&target, usize::from(size) / 3),
            palette: &palette,
            size,
            square: size <= style.square_max,
            tolerance: style.tolerance * (1.0 + finer * 0.35),
            reverse: n % 2 == 1,
        };
        // Слой берёт долю остатка: пока впереди есть более мелкие, не больше половины, чтобы
        // на детали что-то осталось; что слой не истратил, переходит следующим. Первый слой
        // должен закрыть весь холст, иначе остаются белые дыры (проверено глазами на образце).
        let share = if finer > 0.0 {
            left * LAYER_SHARE / 100
        } else {
            left
        };
        layer.lay(&mut canvas, share, rect, &mut plan.strokes);
    }
    let (score, detail) = (score(&target, &canvas), detail_score(&target, &canvas));
    Some(Painting {
        plan,
        palette,
        target,
        preview: canvas,
        score,
        detail,
    })
}

/// Один слой: одна толщина кисти.
struct Layer<'a> {
    reference: &'a Bitmap,
    palette: &'a [Rgb],
    size: u8,
    /// Квадратная ли кисть этой толщины.
    square: bool,
    tolerance: f32,
    /// Порядок цветов в слое обратный: слой начинается с цвета, которым закончился прошлый.
    reverse: bool,
}

/// Мазок до переноса на экран.
struct Draft {
    pts: Vec<(f32, f32)>,
    color: usize,
    gain: f32,
}

impl Layer<'_> {
    fn lay(&self, canvas: &mut Bitmap, left: usize, rect: CanvasRect, out: &mut Vec<Stroke>) {
        let mut drafts = self.drafts(canvas);
        // Не хватает мазков: остаются самые нужные.
        if drafts.len() > left {
            drafts.sort_unstable_by(|a, b| b.gain.total_cmp(&a.gain));
            drafts.truncate(left);
        }
        // Один цвет подряд: каждая смена цвета в программе стоит времени. Тёмное раньше светлого.
        let luma = |c: Rgb| 3 * u32::from(c.0) + 6 * u32::from(c.1) + u32::from(c.2);
        // Каждый слой идёт по цветам в обратном порядке к прошлому: на стыке слоёв смена цвета
        // не нужна.
        drafts.sort_by_key(|d| {
            let key = (luma(self.palette[d.color]), d.color);
            if self.reverse {
                (u32::MAX - key.0, usize::MAX - key.1)
            } else {
                key
            }
        });
        for d in drafts {
            let color = self.palette[d.color];
            canvas.stroke(&d.pts, color, self.size, self.square);
            let mut pts: Vec<ScreenPt> = d
                .pts
                .iter()
                .map(|&(x, y)| {
                    rect.clamp(ScreenPt {
                        x: rect.left + x.round() as i32,
                        y: rect.top + y.round() as i32,
                    })
                })
                .collect();
            if pts.len() == 1 {
                pts.push(pts[0]);
            }
            out.push(Stroke {
                pts,
                color,
                size: self.size,
            });
        }
    }

    /// Где холст отличается от образца: по мазку на клетку сетки, из самой непохожей точки.
    /// Положенный мазок сразу виден следующим: одно место дважды не закрашивается.
    fn drafts(&self, canvas: &Bitmap) -> Vec<Draft> {
        let mut wet = canvas.clone();
        // Круглые мазки по сетке с шагом в поперечник оставляют ромбы между собой (брызги белого
        // по всему небу): круг покрывает клетку целиком, только если сторона клетки не больше
        // поперечника, делённого на корень из двух. Квадратной кисти хватает целого поперечника.
        let step = if self.square {
            usize::from(self.size)
        } else {
            (f32::from(self.size) * ROUND_GRID).round() as usize
        }
        .max(1);
        let (w, h) = (canvas.w, canvas.h);
        let mut out = Vec::new();
        for gy in (0..h).step_by(step) {
            for gx in (0..w).step_by(step) {
                let (mut worst, mut at, mut sum, mut n) = (0.0, (gx, gy), 0.0, 0.0_f32);
                for y in gy..(gy + step).min(h) {
                    for x in gx..(gx + step).min(w) {
                        let e = self.reference.at(x, y).dist(wet.at(x, y));
                        // Считается только то, что мазок может исправить: у готовой палитры
                        // бывает нечем закрасить точнее, и разница с образцом остаётся.
                        let r = self.reference.at(x, y);
                        sum += (e - r.dist(self.palette[nearest(self.palette, r)])).max(0.0);
                        n += 1.0;
                        if e > worst {
                            (worst, at) = (e, (x, y));
                        }
                    }
                }
                if sum / n > self.tolerance
                    && let Some(d) = self.trace(&wet, at)
                {
                    wet.stroke(&d.pts, self.palette[d.color], self.size, self.square);
                    out.push(d);
                }
            }
        }
        out
    }

    /// Провести мазок вдоль края формы, пока он улучшает холст.
    fn trace(&self, canvas: &Bitmap, (x0, y0): (usize, usize)) -> Option<Draft> {
        let color = nearest(self.palette, self.reference.at(x0, y0));
        let rgb = self.palette[color];
        let better = |x: usize, y: usize| {
            let r = self.reference.at(x, y);
            r.dist(canvas.at(x, y)) - r.dist(rgb)
        };
        let mut gain = better(x0, y0);
        if gain <= 0.0 {
            return None;
        }
        let step = (f32::from(self.size) * 0.5).max(1.0);
        let (mut x, mut y) = (x0 as f32, y0 as f32);
        let (mut dx, mut dy) = (0.0_f32, 0.0_f32);
        let mut pts = vec![(x, y)];
        while pts.len() < MAX_POINTS {
            let (gx, gy) = self.reference.gradient(x as usize, y as usize);
            let g = gx.hypot(gy);
            // Поперёк перепада яркости; на ровном месте прежнее направление, вначале вбок.
            let (mut nx, mut ny) = if g > 1.0 {
                (-gy / g, gx / g)
            } else if pts.len() > 1 {
                (dx, dy)
            } else {
                (1.0, 0.0)
            };
            if nx * dx + ny * dy < 0.0 {
                (nx, ny) = (-nx, -ny);
            }
            let (ax, ay) = (0.6 * nx + 0.4 * dx, 0.6 * ny + 0.4 * dy);
            let len = ax.hypot(ay).max(f32::EPSILON);
            (dx, dy) = (ax / len, ay / len);
            let (tx, ty) = (x + dx * step, y + dy * step);
            if tx < 0.0 || ty < 0.0 || tx >= canvas.w as f32 || ty >= canvas.h as f32 {
                break;
            }
            let b = better(tx as usize, ty as usize);
            if b <= 0.0 {
                break;
            }
            gain += b;
            (x, y) = (tx, ty);
            pts.push((x, y));
        }
        Some(Draft { pts, color, gain })
    }
}

/// Номер ближайшего цвета палитры.
fn nearest(palette: &[Rgb], c: Rgb) -> usize {
    (0..palette.len())
        .min_by_key(|&i| palette[i].dist2(c))
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]
    use super::*;

    #[test]
    fn layers_come_close_to_the_model_and_stay_on_the_canvas() {
        let image = crate::render(include_str!("../samples/lake.svg")).expect("образец");
        let rect = CanvasRect {
            left: 200,
            top: 150,
            right: 600,
            bottom: 400,
        };
        let p = paint_plan(&image, rect, &Style::default()).expect("холст годен");
        assert!(p.score > 80.0, "{}", p.score);
        assert!(p.plan.strokes.len() <= Style::default().max_strokes);
        assert!(
            p.plan
                .strokes
                .iter()
                .flat_map(|s| &s.pts)
                .all(|q| rect.contains(*q))
        );
        // Один цвет не разбросан: смен цвета не больше, чем цветов на каждый слой.
        let swaps = p
            .plan
            .strokes
            .windows(2)
            .filter(|w| w[0].color != w[1].color)
            .count();
        assert!(swaps <= p.palette.len() * Style::default().brushes.len());
    }

    #[test]
    fn a_fixed_palette_is_the_only_colour_source() {
        let image = crate::render(include_str!("../samples/lake.svg")).expect("образец");
        let rect = CanvasRect {
            left: 0,
            top: 0,
            right: 400,
            bottom: 250,
        };
        let fixed = vec![
            Rgb(0, 0, 0),
            Rgb(255, 255, 255),
            Rgb(237, 28, 36),
            Rgb(0, 162, 232),
            Rgb(34, 177, 76),
            Rgb(255, 242, 0),
        ];
        let style = Style {
            fixed: fixed.clone(),
            ..Style::default()
        };
        let p = paint_plan(&image, rect, &style).expect("холст годен");
        assert!(p.plan.strokes.iter().all(|s| fixed.contains(&s.color)));
        assert_eq!(p.palette, fixed);
        // Мазков мало, а цвета неточны: на мелкие кисти, которыми видны формы, всё равно хватает.
        let few = Style {
            max_strokes: 300,
            ..style
        };
        let p = paint_plan(&image, rect, &few).expect("холст годен");
        assert!(p.plan.strokes.len() <= 300);
        assert!(p.plan.strokes.iter().any(|s| s.size <= 8));
    }

    #[test]
    fn round_brush_leaves_no_white_gaps_on_a_flat_area() {
        let image = crate::render(
            "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 100 60'><rect width='100' height='60' fill='#336699'/></svg>",
        )
        .expect("образец");
        let rect = CanvasRect {
            left: 0,
            top: 0,
            right: 400,
            bottom: 240,
        };
        let style = Style {
            brushes: vec![40],
            ..Style::default()
        };
        let p = paint_plan(&image, rect, &style).expect("холст годен");
        let white = p
            .preview
            .px
            .iter()
            .filter(|c| **c == Rgb(255, 255, 255))
            .count();
        // Без дыр между мазками (прежняя сетка давала их тысячами); у края холста горсть точек терпима.
        assert!(white * 500 < p.preview.px.len(), "белых точек: {white}");
    }
}
