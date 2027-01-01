//! Где в окне холст: самый большой прямоугольник, в котором нет ни одной кнопки и ни одного поля.

use alfred_desktop::UiRect;

/// Клеток по каждой стороне окна.
const GRID: usize = 64;
/// Холст меньше этой доли окна не холст.
const MIN_SHARE: usize = 12;

/// Самая большая свободная от элементов управления область окна. `controls` это места кнопок,
/// полей, вкладок и списков; контейнеры и документы передавать не нужно. `None`: места нет.
#[must_use]
pub fn canvas_area(window: UiRect, controls: &[UiRect]) -> Option<UiRect> {
    if window.is_empty() {
        return None;
    }
    let (w, h) = (window.right - window.left, window.bottom - window.top);
    let grid = i32::try_from(GRID).ok()?;
    let mut busy = [[false; GRID]; GRID];
    for c in controls.iter().filter(|c| !c.is_empty()) {
        let cell = |v: i32, origin: i32, size: i32| ((v - origin) * grid).div_euclid(size);
        let (x0, x1) = (
            cell(c.left, window.left, w),
            cell(c.right - 1, window.left, w),
        );
        let (y0, y1) = (
            cell(c.top, window.top, h),
            cell(c.bottom - 1, window.top, h),
        );
        for y in y0.max(0)..=y1.min(grid - 1) {
            for x in x0.max(0)..=x1.min(grid - 1) {
                if let (Ok(y), Ok(x)) = (usize::try_from(y), usize::try_from(x)) {
                    busy[y][x] = true;
                }
            }
        }
    }
    let (left, top, right, bottom) = largest_free(&busy)?;
    if (right - left) * (bottom - top) * MIN_SHARE < GRID * GRID {
        return None;
    }
    let edge = |v: usize, origin: i32, size: i32, up: bool| {
        let v = i32::try_from(v).unwrap_or(0) * size;
        let round = if up { grid - 1 } else { 0 };
        origin + (v + round) / grid
    };
    Some(UiRect {
        left: edge(left, window.left, w, true),
        top: edge(top, window.top, h, true),
        right: edge(right, window.left, w, false),
        bottom: edge(bottom, window.top, h, false),
    })
}

/// Довести края холста до самих кнопок. Сетка грубая: кнопка, задевшая клетку краем, забирает её
/// целиком, и край первой ячейки таблицы в холст уже не попадал.
#[must_use]
pub fn snug(window: UiRect, controls: &[UiRect], area: UiRect) -> UiRect {
    let grid = i32::try_from(GRID).unwrap_or(1);
    let (dx, dy) = (
        (window.right - window.left) / grid + 1,
        (window.bottom - window.top) / grid + 1,
    );
    let mut a = area;
    // Кнопки, чья полоса пересекает холст по другой оси.
    let beside = |a: &UiRect| {
        let (top, bottom) = (a.top, a.bottom);
        controls
            .iter()
            .filter(move |c| !c.is_empty() && c.top < bottom && c.bottom > top)
    };
    let left = (a.left - dx).max(window.left);
    a.left = beside(&a)
        .filter(|c| c.right > left && c.left < a.left)
        .map(|c| c.right)
        .fold(left, i32::max)
        .min(a.left);
    let right = (a.right + dx).min(window.right);
    a.right = beside(&a)
        .filter(|c| c.left < right && c.right > a.right)
        .map(|c| c.left)
        .fold(right, i32::min)
        .max(a.right);
    let above = |a: &UiRect| {
        let (left, right) = (a.left, a.right);
        controls
            .iter()
            .filter(move |c| !c.is_empty() && c.left < right && c.right > left)
    };
    let top = (a.top - dy).max(window.top);
    a.top = above(&a)
        .filter(|c| c.bottom > top && c.top < a.top)
        .map(|c| c.bottom)
        .fold(top, i32::max)
        .min(a.top);
    let bottom = (a.bottom + dy).min(window.bottom);
    a.bottom = above(&a)
        .filter(|c| c.top < bottom && c.bottom > a.bottom)
        .map(|c| c.top)
        .fold(bottom, i32::min)
        .max(a.bottom);
    a
}

/// Наибольший свободный прямоугольник сетки: высоты столбцов и стек по каждой строке.
fn largest_free(busy: &[[bool; GRID]; GRID]) -> Option<(usize, usize, usize, usize)> {
    let mut heights = [0usize; GRID + 1];
    let mut best = None;
    let mut best_area = 0;
    for (y, row) in busy.iter().enumerate() {
        for (height, taken) in heights.iter_mut().zip(row) {
            *height = if *taken { 0 } else { *height + 1 };
        }
        // Столбцы с растущей высотой: (начало, высота). Последняя, нулевая, высота закрывает все.
        let mut stack: Vec<(usize, usize)> = Vec::with_capacity(GRID);
        for (x, &height) in heights.iter().enumerate() {
            let mut start = x;
            while let Some(&(from, tall)) = stack.last()
                && tall > height
            {
                stack.pop();
                start = from;
                if tall * (x - from) > best_area {
                    best_area = tall * (x - from);
                    best = Some((from, y + 1 - tall, x, y + 1));
                }
            }
            if stack.last().is_none_or(|&(_, tall)| tall < height) {
                stack.push((start, height));
            }
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn rect(left: i32, top: i32, right: i32, bottom: i32) -> UiRect {
        UiRect {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn canvas_is_the_free_space_between_ribbon_and_panels() {
        // Окно не в начале экрана, лента сверху, панель справа, строка состояния снизу.
        let window = rect(100, 50, 1380, 770);
        let controls = [
            rect(100, 50, 1380, 200),
            rect(1100, 200, 1380, 740),
            rect(100, 740, 1380, 770),
        ];
        let got = canvas_area(window, &controls).unwrap_or(rect(0, 0, 0, 0));
        assert!(controls.iter().all(|c| {
            got.right <= c.left || got.left >= c.right || got.bottom <= c.top || got.top >= c.bottom
        }));
        assert!(
            got.right - got.left > 950 && got.bottom - got.top > 500,
            "{got:?}"
        );
        assert_eq!(canvas_area(window, &[window]), None);
    }

    /// Таблица под лентой: кнопка в углу заголовков забирает у сетки край первого столбца.
    #[test]
    fn the_edge_of_the_first_cell_belongs_to_the_sheet() {
        let r = |left, top, right, bottom| UiRect {
            left,
            top,
            right,
            bottom,
        };
        let window = r(0, 0, 1920, 1040);
        let controls = [
            r(0, 0, 1920, 210),
            r(0, 212, 26, 232),
            r(1900, 232, 1920, 1000),
        ];
        let area = canvas_area(window, &controls).unwrap_or(window);
        assert_eq!(area.left, 30);
        let snug = snug(window, &controls, area);
        assert_eq!((snug.left, snug.top, snug.right), (26, 210, 1900));
    }
}
