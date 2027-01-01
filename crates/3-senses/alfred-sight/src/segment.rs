//! Что лежит на холсте: пятна ровного или плавно меняющегося цвета, собранные в объекты.

use std::fmt;

use alfred_desktop::UiRect;

/// Соседние пиксели одного пятна отличаются не больше, на канал.
pub(crate) const STEP: u8 = 10;
/// Пятно меньше этого числа пикселей: шум и сглаживание краёв.
pub(crate) const MIN_PIXELS: u32 = 12;
/// Пятно ниже и уже этого похоже на букву.
const LETTER: i32 = 64;
/// Объектов в ответе.
pub(crate) const MAX_ITEMS: usize = 60;
/// Поля доходят до краёв снимка: рамка окна и линейки занимают не больше этой доли стороны.
const MARGIN: i32 = 50;
/// Лист посреди полей не меньше этой доли снимка: мельче бывает и поле ввода.
const PAGE_SHARE: i64 = 12;
/// Светлее этого каждый канал белого листа.
const PAPER: u8 = 245;

/// Снимок: пиксели RGB, строки сверху вниз.
pub struct Frame<'a> {
    /// Ширина.
    pub width: usize,
    /// По три байта на пиксель.
    pub rgb: &'a [u8],
}

impl Frame<'_> {
    fn height(&self) -> usize {
        self.rgb.len() / 3 / self.width.max(1)
    }
}

/// Цвет.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color(pub u8, pub u8, pub u8);

impl Color {
    pub(crate) fn near(self, other: Self, step: u8) -> bool {
        self.0.abs_diff(other.0) <= step
            && self.1.abs_diff(other.1) <= step
            && self.2.abs_diff(other.2) <= step
    }

    /// Белый, как бумага.
    const fn is_paper(self) -> bool {
        self.0 >= PAPER && self.1 >= PAPER && self.2 >= PAPER
    }
}

impl fmt::Display for Color {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{:02X}{:02X}{:02X}", self.0, self.1, self.2)
    }
}

/// Форма объекта.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Form {
    /// Прямоугольник.
    Rect,
    /// Овал или круг.
    Oval,
    /// Линия или мазок вдоль оси.
    Line,
    /// Надпись: ряд мелких пятен.
    Text,
    /// Другая фигура.
    Shape,
}

/// Объект на холсте.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Item {
    /// Место в пикселях снимка.
    pub rect: UiRect,
    /// Форма.
    pub form: Form,
    /// Основной цвет.
    pub color: Color,
}

/// Связное пятно.
#[derive(Clone, Copy)]
struct Blob {
    rect: UiRect,
    pixels: u32,
    sum: [u64; 3],
    /// Сумма длин строк от первого до последнего пикселя: площадь вместе с дырами.
    spans: u32,
}

impl Blob {
    fn color(&self) -> Color {
        let n = u64::from(self.pixels.max(1));
        let [r, g, b] = self.sum.map(|s| u8::try_from(s / n).unwrap_or(u8::MAX));
        Color(r, g, b)
    }

    fn form(&self) -> Form {
        let (w, h) = size(&self.rect);
        let (short, long) = (w.min(h), w.max(h));
        if short <= 6 && long >= short * 4 {
            return Form::Line;
        }
        let share = f64::from(self.spans) / (f64::from(w) * f64::from(h));
        if share > 0.95 {
            Form::Rect
        } else if (0.74..0.84).contains(&share) {
            Form::Oval
        } else {
            Form::Shape
        }
    }
}

const fn size(r: &UiRect) -> (i32, i32) {
    (r.right - r.left, r.bottom - r.top)
}

fn join(a: UiRect, b: UiRect) -> UiRect {
    UiRect {
        left: a.left.min(b.left),
        top: a.top.min(b.top),
        right: a.right.max(b.right),
        bottom: a.bottom.max(b.bottom),
    }
}

/// Лист и то, что на нём.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Canvas {
    /// Лист в пикселях снимка: слайд, страница, картинка.
    pub sheet: UiRect,
    /// Цвет листа.
    pub ground: Color,
    /// Объекты сверху вниз, слева направо.
    pub items: Vec<Item>,
}

/// Разобрать снимок холста. Лист это самое большое пятно, поля вокруг него не объект. Поля бывают
/// и больше листа, см. [`page_in`]. `None`: снимок пуст.
#[must_use]
pub fn look(frame: &Frame<'_>) -> Option<Canvas> {
    let mut blobs = blobs(frame);
    let back = (0..blobs.len()).max_by_key(|&i| blobs[i].pixels)?;
    let whole = (
        i32::try_from(frame.width).unwrap_or(i32::MAX),
        i32::try_from(frame.height()).unwrap_or(i32::MAX),
    );
    let back = page_in(&blobs, back, whole).unwrap_or(back);
    let back = blobs.swap_remove(back);
    let sheet = back.rect;
    let ground = back.color();
    // Вне листа: поля, тень, линейки, полосы прокрутки.
    blobs.retain(|b| {
        let around = b.rect.left <= sheet.left
            && b.rect.top <= sheet.top
            && b.rect.right >= sheet.right
            && b.rect.bottom >= sheet.bottom;
        !around && on(&sheet, &b.rect)
    });
    Some(Canvas {
        sheet,
        ground,
        items: gather(blobs, ground),
    })
}

/// Белый лист посреди полей, которые больше него: маленькая картинка в широком окне, страница с
/// пустотой по бокам. Без этого листом считались сами поля, и рисовать на белом было нельзя: оно
/// казалось готовым объектом. Несколько белых карточек рядом это не лист.
fn page_in(blobs: &[Blob], margins: usize, (w, h): (i32, i32)) -> Option<usize> {
    let whole = |r: &UiRect| {
        let (w, h) = size(r);
        i64::from(w) * i64::from(h)
    };
    let around = &blobs[margins];
    let r = around.rect;
    let to_edges = r.left <= w / MARGIN
        && r.top <= h / MARGIN
        && r.right >= w - w / MARGIN
        && r.bottom >= h - h / MARGIN;
    let ground = around.color();
    if !to_edges || ground.is_paper() {
        return None;
    }
    let page = (0..blobs.len())
        .filter(|&i| i != margins && blobs[i].color().is_paper() && blobs[i].form() == Form::Rect)
        .max_by_key(|&i| whole(&blobs[i].rect))?;
    let sheet = blobs[page].rect;
    if whole(&sheet) * PAGE_SHARE < i64::from(w) * i64::from(h) {
        return None;
    }
    let beside: i64 = blobs
        .iter()
        .enumerate()
        .filter(|(i, b)| *i != margins && !on(&sheet, &b.rect))
        .map(|(_, b)| whole(&b.rect))
        .sum();
    (beside * 4 < whole(&sheet)).then_some(page)
}

/// Середина `r` на листе `sheet`.
fn on(sheet: &UiRect, r: &UiRect) -> bool {
    (sheet.left..sheet.right).contains(&i32::midpoint(r.left, r.right))
        && (sheet.top..sheet.bottom).contains(&i32::midpoint(r.top, r.bottom))
}

/// Собрать пятна в объекты.
fn gather(mut blobs: Vec<Blob>, ground: Color) -> Vec<Item> {
    let mut letters: Vec<Blob> = Vec::new();
    let mut shapes: Vec<Blob> = Vec::new();
    blobs.sort_unstable_by_key(|b| {
        let (w, h) = size(&b.rect);
        std::cmp::Reverse(i64::from(w) * i64::from(h))
    });
    for b in blobs {
        let (w, h) = size(&b.rect);
        if let Some(outer) = shapes.iter_mut().find(|s| wraps(&s.rect, &b.rect)) {
            // Контур и его заливка это один объект, и цвет у него от заливки. Просвет цвета
            // фона внутри контура объектом не считается.
            if !b.color().near(ground, STEP) && b.pixels > outer.pixels {
                (outer.pixels, outer.sum) = (b.pixels, b.sum);
            }
        } else if w < LETTER && h < LETTER {
            // Просвет в букве «о»: не буква.
            if !b.color().near(ground, STEP) {
                letters.push(b);
            }
        } else if !b.color().near(ground, 2) {
            shapes.push(b);
        }
    }
    let mut out: Vec<Item> = shapes
        .iter()
        .map(|b| Item {
            rect: b.rect,
            form: b.form(),
            color: b.color(),
        })
        .collect();
    out.extend(words(letters));
    // Крупное важнее, если всё не влезло; дальше порядок чтения.
    out.sort_unstable_by_key(|i| {
        let (w, h) = size(&i.rect);
        std::cmp::Reverse(i64::from(w) * i64::from(h))
    });
    out.truncate(MAX_ITEMS);
    out.sort_unstable_by_key(|i| (i.rect.top, i.rect.left));
    out
}

/// Лежит ли `inner` в `outer` почти край в край.
fn wraps(outer: &UiRect, inner: &UiRect) -> bool {
    let (w, h) = size(outer);
    let gap = (w.min(h) / 10).clamp(3, 12);
    let side = |a: i32, b: i32| (0..=gap).contains(&(a - b));
    side(inner.left, outer.left)
        && side(inner.top, outer.top)
        && side(outer.right, inner.right)
        && side(outer.bottom, inner.bottom)
}

/// Мелкие пятна, стоящие в ряд, это надпись; одиночные остаются мелкими фигурами.
fn words(mut letters: Vec<Blob>) -> Vec<Item> {
    letters.sort_unstable_by_key(|b| b.rect.left);
    let mut groups: Vec<(Blob, u32)> = Vec::new();
    for b in letters {
        let (_, h) = size(&b.rect);
        let near = groups.iter_mut().find(|(g, _)| {
            let tall = h.max(size(&g.rect).1);
            b.rect.left - g.rect.right <= tall
                && b.rect.top < g.rect.bottom
                && b.rect.bottom > g.rect.top
        });
        match near {
            Some((g, n)) => {
                g.rect = join(g.rect, b.rect);
                g.pixels += b.pixels;
                for (s, v) in g.sum.iter_mut().zip(b.sum) {
                    *s += v;
                }
                *n += 1;
            }
            None => groups.push((b, 1)),
        }
    }
    groups
        .into_iter()
        .map(|(b, n)| Item {
            rect: b.rect,
            form: if n >= 3 { Form::Text } else { b.form() },
            color: b.color(),
        })
        .collect()
}

/// Связные пятна холста (соседи по стороне, волна по стеку).
fn blobs(frame: &Frame<'_>) -> Vec<Blob> {
    let (w, h) = (frame.width, frame.height());
    if w == 0 || h == 0 {
        return Vec::new();
    }
    let at = |i: usize| Color(frame.rgb[i * 3], frame.rgb[i * 3 + 1], frame.rgb[i * 3 + 2]);
    let mut seen = vec![false; w * h];
    let mut stack: Vec<usize> = Vec::new();
    // Края текущего пятна по строкам; чистятся только тронутые строки.
    let mut rows: Vec<(usize, usize)> = vec![(usize::MAX, 0); h];
    let mut out = Vec::new();
    for start in 0..w * h {
        if seen[start] {
            continue;
        }
        seen[start] = true;
        stack.push(start);
        let (mut pixels, mut sum) = (0u32, [0u64; 3]);
        let (mut top, mut bottom) = (h, 0);
        while let Some(i) = stack.pop() {
            let here = at(i);
            let (x, y) = (i % w, i / w);
            pixels += 1;
            for (s, v) in sum.iter_mut().zip([here.0, here.1, here.2]) {
                *s += u64::from(v);
            }
            rows[y] = (rows[y].0.min(x), rows[y].1.max(x));
            (top, bottom) = (top.min(y), bottom.max(y));
            let mut visit = |n: usize| {
                if !seen[n] && at(n).near(here, STEP) {
                    seen[n] = true;
                    stack.push(n);
                }
            };
            if x > 0 {
                visit(i - 1);
            }
            if x + 1 < w {
                visit(i + 1);
            }
            if y > 0 {
                visit(i - w);
            }
            if y + 1 < h {
                visit(i + w);
            }
        }
        let (mut left, mut right, mut spans) = (w, 0, 0);
        for row in &mut rows[top..=bottom] {
            (left, right) = (left.min(row.0), right.max(row.1));
            spans += row.1 + 1 - row.0;
            *row = (usize::MAX, 0);
        }
        if pixels >= MIN_PIXELS {
            let int = |v: usize| i32::try_from(v).unwrap_or(i32::MAX);
            out.push(Blob {
                rect: UiRect {
                    left: int(left),
                    top: int(top),
                    right: int(right + 1),
                    bottom: int(bottom + 1),
                },
                pixels,
                sum,
                spans: u32::try_from(spans).unwrap_or(u32::MAX),
            });
        }
    }
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Белый лист, на котором рисуют тесты.
    pub(crate) struct Paper {
        pub(crate) w: usize,
        pub(crate) rgb: Vec<u8>,
    }

    impl Paper {
        pub(crate) fn new(w: usize, h: usize) -> Self {
            Self {
                w,
                rgb: vec![255; w * h * 3],
            }
        }

        pub(crate) fn fill(&mut self, c: Color, inside: impl Fn(i32, i32) -> bool) {
            for (i, p) in self.rgb.as_chunks_mut::<3>().0.iter_mut().enumerate() {
                let (x, y) = (i % self.w, i / self.w);
                if inside(i32::try_from(x).unwrap_or(0), i32::try_from(y).unwrap_or(0)) {
                    *p = [c.0, c.1, c.2];
                }
            }
        }

        pub(crate) fn items(&self) -> Vec<Item> {
            look(&Frame {
                width: self.w,
                rgb: &self.rgb,
            })
            .map_or_else(Vec::new, |c| c.items)
        }
    }

    #[test]
    fn sheet_is_found_inside_the_grey_margins() {
        let mut p = Paper::new(800, 500);
        // Серые поля вокруг слайда, на слайде одна фигура.
        p.fill(Color(200, 200, 200), |x, y| {
            !((60..740).contains(&x) && (40..460).contains(&y))
        });
        p.fill(RED, |x, y| {
            (100..300).contains(&x) && (100..200).contains(&y)
        });
        let got = look(&Frame {
            width: p.w,
            rgb: &p.rgb,
        });
        let got = got.map(|c| (c.sheet.left, c.sheet.bottom, c.items.len()));
        assert_eq!(got, Some((60, 460, 1)));
    }

    /// Живая проба 24.12: Paint с маленькой картинкой в широком тёмном окне. Листом считались поля,
    /// и мазок по белому отклонялся как движение готового объекта.
    #[test]
    fn a_small_page_in_a_wide_window_is_the_sheet_and_cards_are_not() {
        let dark = Color(32, 32, 32);
        let sheet = |p: &Paper| {
            let got = look(&Frame {
                width: p.w,
                rgb: &p.rgb,
            });
            got.map(|c| (c.sheet.left, c.sheet.right, c.items.len()))
        };
        let page = |x: i32, y: i32| (300..700).contains(&x) && (100..400).contains(&y);
        let mut p = Paper::new(1000, 500);
        p.fill(dark, |x, y| !page(x, y));
        p.fill(RED, |x, y| {
            (350..450).contains(&x) && (150..250).contains(&y)
        });
        // Полоска текста над листом листом его быть не мешает.
        p.fill(Color(90, 90, 90), |x, y| {
            (400..600).contains(&x) && (20..40).contains(&y)
        });
        assert_eq!(sheet(&p), Some((300, 700, 1)));

        // Карточки ленты: листа среди них нет, видно всё окно.
        let mut p = Paper::new(1000, 500);
        let card = |x: i32, y: i32| (100..900).contains(&x) && (y % 170) > 40;
        p.fill(Color(225, 228, 232), |x, y| !card(x, y));
        assert_eq!(
            sheet(&p).map(|(left, right, _)| (left, right)),
            Some((0, 1000))
        );
    }

    const BLUE: Color = Color(20, 60, 200);
    const RED: Color = Color(220, 30, 30);

    #[test]
    fn slide_becomes_objects_with_place_colour_and_form() {
        let mut p = Paper::new(600, 400);
        assert_eq!(p.items(), []);
        // Прямоугольник с тёмным контуром и синей заливкой: один объект, цвет от заливки.
        p.fill(Color(0, 0, 0), |x, y| {
            (50..250).contains(&x) && (40..160).contains(&y)
        });
        p.fill(BLUE, |x, y| {
            (53..247).contains(&x) && (43..157).contains(&y)
        });
        // Красный круг.
        p.fill(RED, |x, y| (x - 430).pow(2) + (y - 110).pow(2) < 70 * 70);
        // «Буквы» в ряд.
        for k in 0..6 {
            p.fill(Color(10, 10, 10), |x, y| {
                (100 + k * 16..108 + k * 16).contains(&x) && (300..320).contains(&y)
            });
        }
        let got = p.items();
        assert_eq!(got.len(), 3, "{got:?}");
        let rect = got.iter().find(|i| i.form == Form::Rect);
        assert_eq!(rect.map(|i| i.color), Some(BLUE));
        assert_eq!(rect.map(|i| (i.rect.left, i.rect.right)), Some((50, 250)));
        let oval = got.iter().find(|i| i.form == Form::Oval);
        assert_eq!(oval.map(|i| i.color), Some(RED));
        let text = got.iter().find(|i| i.form == Form::Text);
        assert_eq!(text.map(|i| (i.rect.left, i.rect.right)), Some((100, 188)));
    }
}
