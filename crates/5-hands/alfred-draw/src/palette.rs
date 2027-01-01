//! Поиск палитры цветов в окне любой программы без знания имён: палитра это сетка рядом
//! стоящих однотонных квадратиков одного размера, среди которых не меньше четырёх разных
//! цветов. Берутся элементы интерфейса (их рамки и цвета на экране), имена и вид не важны.
//!
//! Образец в живой программе не идеально ровный: у рамки и блика цвет чуть светлее (измерено
//! в Paint Windows 11: разница до 11 единиц на канал), поэтому однотонным считается элемент,
//! у которого пять точек внутри отличаются от центральной не больше допуска.

use alfred_desktop::{UiElement, UiRect, UiRole};

use crate::paint::Screen;
use crate::plan::CanvasRect;
use crate::scene::Rgb;

/// Допуск однотонности: на сколько единиц канала точка может отличаться от центра.
const SOLID_TOL: u8 = 16;
/// Цвета разные, если какой-то канал отличается больше этого.
const DISTINCT: u8 = 32;
/// Сколько разных цветов нужно, чтобы сетка считалась палитрой.
const MIN_COLORS: usize = 4;
/// Сторона образца, пикселей: от мелкого до крупного на экране с масштабом 250 %.
const SWATCH: std::ops::RangeInclusive<i32> = 10..=64;
/// Наибольший просвет между соседними образцами, пикселей.
const GAP: i32 = 8;

fn near(a: Rgb, b: Rgb, tol: u8) -> bool {
    a.0.abs_diff(b.0) <= tol && a.1.abs_diff(b.1) <= tol && a.2.abs_diff(b.2) <= tol
}

/// Квадратный ли элемент размером с образец цвета палитры.
fn swatch_size(r: &UiRect) -> Option<(i32, i32)> {
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    (SWATCH.contains(&w) && SWATCH.contains(&h) && (w - h).abs() <= 3).then_some((w, h))
}

/// Один ли размер: при дробном масштабе экрана образцы одной палитры отличаются на единицу.
fn same_size(a: (i32, i32), b: (i32, i32)) -> bool {
    (a.0 - b.0).abs() <= 1 && (a.1 - b.1).abs() <= 1
}

/// Однотонный ли элемент: пять точек внутри близки к центральной. Значки инструментов не
/// однотонны. Цвет образца берётся из центра.
fn solid_color(screen: &mut dyn Screen, r: &UiRect) -> Option<Rgb> {
    let (cx, cy) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
    let d = ((r.right - r.left) / 4).max(2);
    let c = screen.pixel(cx, cy)?;
    [(d, 0), (-d, 0), (0, d), (0, -d)]
        .iter()
        .all(|(dx, dy)| {
            screen
                .pixel(cx + dx, cy + dy)
                .is_some_and(|p| near(p, c, SOLID_TOL))
        })
        .then_some(c)
}

/// Однотонный образец: ключ размера, рамка, цвет, номер элемента.
#[derive(Clone, Copy)]
struct Cell {
    key: (i32, i32),
    rect: UiRect,
    color: Rgb,
    idx: usize,
}

impl Cell {
    fn centre(&self) -> (i32, i32) {
        (
            (self.rect.left + self.rect.right) / 2,
            (self.rect.top + self.rect.bottom) / 2,
        )
    }

    fn area(&self) -> i32 {
        (self.rect.right - self.rect.left) * (self.rect.bottom - self.rect.top)
    }
}

/// Соседи ли образцы: рядом по горизонтали или по вертикали с общей полосой.
fn adjacent(a: &Cell, b: &Cell) -> bool {
    let gap_x = a.rect.left.max(b.rect.left) - a.rect.right.min(b.rect.right);
    let gap_y = a.rect.top.max(b.rect.top) - a.rect.bottom.min(b.rect.bottom);
    let (w, h) = (a.rect.right - a.rect.left, a.rect.bottom - a.rect.top);
    (gap_x <= GAP && gap_y <= -(h / 2)) || (gap_y <= GAP && gap_x <= -(w / 2))
}

/// Сколько в наборе попарно разных цветов.
fn distinct_colors(cells: impl Iterator<Item = Rgb>) -> usize {
    let mut seen: Vec<Rgb> = Vec::new();
    for c in cells {
        if !seen.iter().any(|s| near(*s, c, DISTINCT)) {
            seen.push(c);
        }
    }
    seen.len()
}

fn root(parent: &mut [usize], mut i: usize) -> usize {
    while parent[i] != i {
        parent[i] = parent[parent[i]];
        i = parent[i];
    }
    i
}

/// Все однотонные образцы окна, без вложенных двойников одного места.
fn solid_cells(screen: &mut dyn Screen, els: &[UiElement]) -> Vec<Cell> {
    let mut cells: Vec<Cell> = Vec::new();
    for (idx, el) in els.iter().enumerate() {
        if !el.enabled || !role_ok(el.role) {
            continue;
        }
        let Some(r) = el.rect.as_ref() else { continue };
        let Some(key) = swatch_size(r) else { continue };
        let Some(color) = solid_color(screen, r) else {
            continue;
        };
        let cell = Cell {
            key,
            rect: *r,
            color,
            idx,
        };
        // Вложенный двойник (кнопка внутри элемента списка): остаётся больший.
        let dup = cells.iter().position(|c| {
            let ((ax, ay), (bx, by)) = (c.centre(), cell.centre());
            (ax - bx).abs() <= 3 && (ay - by).abs() <= 3
        });
        match dup {
            Some(i) if cells[i].area() >= cell.area() => {}
            Some(i) => cells[i] = cell,
            None => cells.push(cell),
        }
    }
    cells
}

const fn role_ok(role: UiRole) -> bool {
    matches!(
        role,
        UiRole::Button | UiRole::ListItem | UiRole::RadioButton | UiRole::Other
    )
}

/// Палитра окна: связная сетка соседних однотонных квадратов одного размера, где не меньше
/// четырёх разных цветов. Из нескольких таких берётся с наибольшим числом цветов. К ней
/// добавляются выровненные по ней образцы того же размера рядом (ряд своих цветов под
/// палитрой). Нет сетки — пусто.
pub fn find_palette(screen: &mut dyn Screen, els: &[UiElement]) -> Vec<(Rgb, UiElement)> {
    let cells = solid_cells(screen, els);
    let n = cells.len();
    let mut parent: Vec<usize> = (0..n).collect();
    for i in 0..n {
        for j in i + 1..n {
            if same_size(cells[i].key, cells[j].key) && adjacent(&cells[i], &cells[j]) {
                let (a, b) = (root(&mut parent, i), root(&mut parent, j));
                parent[a] = b;
            }
        }
    }
    let mut best: Option<(usize, usize, usize)> = None;
    for i in 0..n {
        if root(&mut parent, i) != i {
            continue;
        }
        let members: Vec<usize> = (0..n).filter(|&k| root(&mut parent, k) == i).collect();
        let colors = distinct_colors(members.iter().map(|&k| cells[k].color));
        if colors >= MIN_COLORS && members.len() >= MIN_COLORS {
            let score = (colors, members.len(), i);
            if best.is_none_or(|b| (score.0, score.1) > (b.0, b.1)) {
                best = Some(score);
            }
        }
    }
    let Some((_, _, win)) = best else {
        return Vec::new();
    };
    let core: Vec<usize> = (0..n).filter(|&k| root(&mut parent, k) == win).collect();
    let key = cells[core[0]].key;
    let w = cells[core[0]].rect.right - cells[core[0]].rect.left;
    let bbox = core
        .iter()
        .fold((i32::MAX, i32::MAX, i32::MIN, i32::MIN), |b, &k| {
            let r = cells[k].rect;
            (
                b.0.min(r.left),
                b.1.min(r.top),
                b.2.max(r.right),
                b.3.max(r.bottom),
            )
        });
    let mut picked: Vec<usize> = core.clone();
    for k in 0..n {
        if core.contains(&k) || !same_size(cells[k].key, key) {
            continue;
        }
        let (cx, cy) = cells[k].centre();
        let near_box = cx >= bbox.0 - 2 * w
            && cx <= bbox.2 + 2 * w
            && cy >= bbox.1 - 2 * w
            && cy <= bbox.3 + 2 * w;
        let aligned = core.iter().any(|&c| {
            let (px, py) = cells[c].centre();
            (px - cx).abs() <= 3 || (py - cy).abs() <= 3
        });
        if near_box && aligned {
            picked.push(k);
        }
    }
    picked.sort_by_key(|&k| (cells[k].rect.top, cells[k].rect.left));
    picked
        .into_iter()
        .map(|k| (cells[k].color, els[cells[k].idx].clone()))
        .collect()
}

/// Почему элемент не стал образцом цвета (для разбора, как ищется палитра).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Reject {
    /// Вид элемента не из тех, что бывают у образцов.
    Role,
    /// Элемент недоступен.
    Disabled,
    /// Программа не отдала прямоугольник.
    NoRect,
    /// Прямоугольник пуст или лежит за пределами любого экрана.
    Hidden,
    /// Прямоугольник вне окна программы.
    OutsideWindow,
    /// Размер не как у образца.
    Size,
    /// Внутри не один цвет.
    NotSolid,
}

impl Reject {
    const fn label(self) -> &'static str {
        match self {
            Self::Role => "вид элемента",
            Self::Disabled => "недоступен",
            Self::NoRect => "нет прямоугольника",
            Self::Hidden => "скрыт или за экраном",
            Self::OutsideWindow => "вне окна",
            Self::Size => "размер не образца",
            Self::NotSolid => "не однотонный",
        }
    }
}

fn role_name(role: UiRole) -> String {
    format!("{role:?}")
}

fn reject_of(
    screen: &mut dyn Screen,
    el: &UiElement,
    win: CanvasRect,
) -> Result<((i32, i32), Rgb), Reject> {
    if !role_ok(el.role) {
        return Err(Reject::Role);
    }
    if !el.enabled {
        return Err(Reject::Disabled);
    }
    let r = el.rect.as_ref().ok_or(Reject::NoRect)?;
    if r.right <= r.left || r.bottom <= r.top || r.left < -30_000 || r.top < -30_000 {
        return Err(Reject::Hidden);
    }
    if r.left < win.left || r.top < win.top || r.right > win.right || r.bottom > win.bottom {
        return Err(Reject::OutsideWindow);
    }
    let size = swatch_size(r).ok_or(Reject::Size)?;
    let color = solid_color(screen, r).ok_or(Reject::NotSolid)?;
    Ok((size, color))
}

/// Разбор поиска палитры: каждый однотонный образец построчно, счёт отказов по причинам и
/// итог поиска. Читает только окно `win`: подписи и значения берутся из его элементов.
pub fn palette_report(screen: &mut dyn Screen, els: &[UiElement], win: CanvasRect) -> String {
    use std::collections::BTreeMap;
    use std::fmt::Write as _;
    let mut out = String::new();
    let mut rejects: BTreeMap<Reject, usize> = BTreeMap::new();
    let mut by_role: BTreeMap<String, usize> = BTreeMap::new();
    let mut sizes: BTreeMap<(i32, i32), usize> = BTreeMap::new();
    let mut solid_lines = Vec::new();
    for el in els {
        *by_role.entry(role_name(el.role)).or_default() += 1;
        match reject_of(screen, el, win) {
            Ok((size, color)) => {
                *sizes.entry(size).or_default() += 1;
                solid_lines.push(format!(
                    "ОБРАЗЕЦ ключ {size:?} вид {} имя {:?} рамка {:?} цвет {},{},{}",
                    role_name(el.role),
                    el.name,
                    el.rect.map(|r| (r.left, r.top, r.right, r.bottom)),
                    color.0,
                    color.1,
                    color.2
                ));
            }
            Err(why) => *rejects.entry(why).or_default() += 1,
        }
    }
    let palette = find_palette(screen, els);
    let _ = writeln!(
        out,
        "окно {win:?}; элементов {}; однотонных образцов {}; палитра найдена: {} образцов, разных цветов {}",
        els.len(),
        solid_lines.len(),
        palette.len(),
        distinct_colors(palette.iter().map(|(c, _)| *c))
    );
    let _ = writeln!(out, "виды элементов: {by_role:?}");
    for (why, n) in &rejects {
        let _ = writeln!(out, "отказ {}: {n}", why.label());
    }
    for (size, n) in &sizes {
        let _ = writeln!(out, "ключ размера {size:?}: однотонных {n}");
    }
    for line in solid_lines {
        let _ = writeln!(out, "{line}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use alfred_domain::WindowRef;

    /// Экран из квадратов: у каждого свой базовый цвет и «блик» (+delta вправо и вниз от центра).
    struct Fake {
        cells: Vec<(UiRect, Rgb, u8)>,
    }

    impl Screen for Fake {
        fn pixel(&mut self, x: i32, y: i32) -> Option<Rgb> {
            let hit = self
                .cells
                .iter()
                .find(|(r, ..)| x >= r.left && x < r.right && y >= r.top && y < r.bottom);
            Some(match hit {
                Some((r, c, glow)) => {
                    let (cx, cy) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
                    let up = if x > cx || y > cy { *glow } else { 0 };
                    Rgb(
                        c.0.saturating_add(up),
                        c.1.saturating_add(up),
                        c.2.saturating_add(up),
                    )
                }
                // Всё остальное: пёстрый фон, не однотонный ни в одной точке.
                None => Rgb(u8::try_from((x * 7 + y * 13) % 251).unwrap_or(0), 9, 9),
            })
        }
        fn window_rect(&mut self, _: WindowRef) -> Option<CanvasRect> {
            None
        }
        fn foreground(&mut self) -> Option<WindowRef> {
            None
        }
    }

    fn rect(l: i32, t: i32, w: i32, h: i32) -> UiRect {
        UiRect {
            left: l,
            top: t,
            right: l + w,
            bottom: t + h,
        }
    }

    fn el(role: UiRole, r: UiRect) -> UiElement {
        let mut e = UiElement::new(Box::new([r.left, r.top]), "", role, true);
        e.rect = Some(r);
        e
    }

    /// Сетка `cols` x `rows` образцов 24 на 24 без просвета, цвет i-го из списка `colors`.
    fn grid(
        world: &mut (Fake, Vec<UiElement>),
        at: (i32, i32),
        size: (i32, i32),
        colors: &[Rgb],
        glow: u8,
    ) {
        let (left, top) = at;
        let (cols, rows) = size;
        for i in 0..cols * rows {
            let r = rect(left + i % cols * 24, top + i / cols * 24, 24, 24);
            world.0.cells.push((
                r,
                colors[usize::try_from(i).unwrap_or(0) % colors.len()],
                glow,
            ));
            world.1.push(el(UiRole::ListItem, r));
        }
    }

    const PAINT: [Rgb; 10] = [
        Rgb(0, 0, 0),
        Rgb(127, 127, 127),
        Rgb(136, 0, 21),
        Rgb(237, 28, 36),
        Rgb(255, 127, 39),
        Rgb(255, 242, 0),
        Rgb(34, 177, 76),
        Rgb(0, 162, 232),
        Rgb(63, 72, 204),
        Rgb(163, 73, 164),
    ];

    #[test]
    fn measured_paint_palette_with_glow_is_found_among_icons_and_flat_panels() {
        // Замер: 2 ряда по 10 образцов 24x24, у каждого блик до 11 единиц; рядом значки фигур
        // 22x22 (пёстрые), плоские панели 24x24 одного цвета далеко и пара образцов 36x36.
        let mut world = (Fake { cells: Vec::new() }, Vec::new());
        grid(&mut world, (1052, 223), (10, 2), &PAINT, 11);
        for i in 0..20 {
            world.1.push(el(
                UiRole::ListItem,
                rect(724 + i % 7 * 22, 224 + i / 7 * 22, 22, 22),
            ));
        }
        for x in [294, 468] {
            let r = rect(x, 239, 24, 24);
            world.0.cells.push((r, Rgb(39, 39, 39), 0));
            world.1.push(el(UiRole::Other, r));
        }
        for (i, c) in [Rgb(0, 0, 0), Rgb(255, 255, 255)].into_iter().enumerate() {
            let r = rect(1010, 222 + i32::try_from(i).unwrap_or(0) * 38, 36, 36);
            world.0.cells.push((r, c, 0));
            world.1.push(el(UiRole::RadioButton, r));
        }
        let palette = find_palette(&mut world.0, &world.1);
        assert_eq!(palette.len(), 20);
        assert!(palette.iter().any(|(c, _)| *c == Rgb(237, 28, 36)));
        // Цвет образца берётся из центра, без блика.
        assert!(palette.iter().all(|(c, _)| PAINT.contains(c)));
    }

    #[test]
    fn four_colours_are_enough_and_fewer_are_not() {
        let mut world = (Fake { cells: Vec::new() }, Vec::new());
        grid(&mut world, (100, 100), (4, 1), &PAINT[..4], 0);
        assert_eq!(find_palette(&mut world.0, &world.1).len(), 4);

        let mut world = (Fake { cells: Vec::new() }, Vec::new());
        grid(&mut world, (100, 100), (6, 1), &PAINT[..3], 0);
        assert_eq!(find_palette(&mut world.0, &world.1).len(), 0);
    }

    #[test]
    fn scaled_screen_keeps_the_palette_whole() {
        // Масштаб 125 %: стороны 29 и 30 вперемежку. Масштаб 200 %: сторона 48.
        for sides in [[29, 30], [48, 48]] {
            let mut world = (Fake { cells: Vec::new() }, Vec::new());
            let mut x = 100;
            for (color, side) in PAINT.iter().zip(sides.iter().cycle()) {
                let r = rect(x, 100, *side, *side);
                world.0.cells.push((r, *color, 0));
                world.1.push(el(UiRole::ListItem, r));
                x += side;
            }
            assert_eq!(find_palette(&mut world.0, &world.1).len(), 10, "{sides:?}");
        }
    }

    #[test]
    fn a_wall_of_equal_panels_is_not_a_palette() {
        let mut world = (Fake { cells: Vec::new() }, Vec::new());
        grid(&mut world, (100, 100), (10, 3), &[Rgb(39, 39, 39)], 0);
        assert_eq!(find_palette(&mut world.0, &world.1).len(), 0);
    }

    #[test]
    fn row_of_own_colours_under_the_palette_joins_it_but_far_panels_do_not() {
        let mut world = (Fake { cells: Vec::new() }, Vec::new());
        grid(&mut world, (1052, 223), (10, 2), &PAINT, 5);
        // Ряд своих цветов отделён просветом 30 пикселей, но выровнен по сетке.
        let own = rect(1052 + 3 * 24, 223 + 48 + 30, 24, 24);
        world.0.cells.push((own, Rgb(10, 200, 100), 5));
        world.1.push(el(UiRole::ListItem, own));
        let far = rect(300, 700, 24, 24);
        world.0.cells.push((far, Rgb(10, 20, 200), 0));
        world.1.push(el(UiRole::Other, far));
        let palette = find_palette(&mut world.0, &world.1);
        assert_eq!(palette.len(), 21);
        assert!(palette.iter().any(|(c, _)| *c == Rgb(10, 200, 100)));
    }

    #[test]
    fn nested_button_inside_the_list_item_is_one_cell() {
        let mut world = (Fake { cells: Vec::new() }, Vec::new());
        grid(&mut world, (100, 100), (5, 1), &PAINT[..5], 0);
        // Кнопка внутри каждого образца на два пикселя меньше.
        let inner: Vec<UiElement> = world
            .1
            .iter()
            .filter_map(|e| e.rect)
            .map(|r| el(UiRole::Button, rect(r.left + 1, r.top + 1, 22, 22)))
            .collect();
        world.1.extend(inner);
        let palette = find_palette(&mut world.0, &world.1);
        assert_eq!(palette.len(), 5);
        assert!(palette.iter().all(|(_, e)| e.role == UiRole::ListItem));
    }

    #[test]
    fn report_counts_reasons_and_lists_swatches() {
        let mut world = (Fake { cells: Vec::new() }, Vec::new());
        grid(&mut world, (1052, 223), (10, 2), &PAINT, 11);
        world.1.push(el(UiRole::Text, rect(1052, 100, 24, 24)));
        world.1.push(el(UiRole::ListItem, rect(5000, 5000, 24, 24)));
        let win = CanvasRect {
            left: 255,
            top: 143,
            right: 2303,
            bottom: 1295,
        };
        let text = palette_report(&mut world.0, &world.1, win);
        assert!(text.contains("однотонных образцов 20"), "{text}");
        assert!(
            text.contains("палитра найдена: 20 образцов, разных цветов 10"),
            "{text}"
        );
        assert!(text.contains("отказ вид элемента: 1"), "{text}");
        assert!(text.contains("отказ вне окна: 1"), "{text}");
    }
}
