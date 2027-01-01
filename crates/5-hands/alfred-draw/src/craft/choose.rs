//! Какие кнопки можно испытать: только группа кисти и сетки готовых фигур, и только без слов,
//! которые обещают что-то кроме рисования.

use alfred_desktop::{Patterns, UiElement, UiRect, UiRole, normalize};

use crate::paint::PaintTools;
use crate::plan::CanvasRect;

/// Инструментов на пробу, не больше: опыты не должны идти бесконечно.
const MAX_TOOLS: usize = 60;
/// Просвет между кнопками одной группы, пикселей.
const GAP: i32 = 12;
/// Меньше стольких одинаковых кнопок рядом — не сетка фигур.
const GRID: usize = 6;

/// Начала слов, с которыми кнопка не рисует: меняет лист или вид, открывает цвета, входит, шлёт,
/// покупает, запускает, слушает, снимает, трогает буфер, файлы или настройки.
const FORBIDDEN: &[&str] = &[
    // Лист и вид.
    "масштаб",
    "увелич",
    "уменьш",
    "лупа",
    "поверн",
    "поворот",
    "отраз",
    "обрез",
    "размер",
    "линейк",
    "сетк",
    "слой",
    "слои",
    "экран",
    "zoom",
    "magnif",
    "rotat",
    "flip",
    "crop",
    "resiz",
    "ruler",
    "grid",
    "layer",
    "screen",
    "dreh",
    "zuschneid",
    "lupe",
    "größe",
    "spiegel",
    "lineal",
    "raster",
    "ebene",
    "bildschirm",
    // Окно цветов раздувает память программы.
    "цвет",
    "палитр",
    "color",
    "colour",
    "palette",
    "farb",
    // Вход, учётная запись, покупка.
    "войти",
    "вход",
    "учетн",
    "учётн",
    "аккаунт",
    "подпис",
    "купит",
    "куплен",
    "покуп",
    "оплат",
    "магазин",
    "премиум",
    "обнов",
    "sign",
    "log",
    "login",
    "account",
    "subscri",
    "buy",
    "purchas",
    "pay",
    "store",
    "premium",
    "upgrade",
    "update",
    "anmeld",
    "konto",
    "abo",
    "kauf",
    "bezahl",
    // Искусственный интеллект и сеть.
    "copilot",
    "cocreator",
    "ии",
    "ai",
    "ki",
    "нейро",
    "генер",
    "созда",
    "creat",
    "generat",
    "generier",
    "erstell",
    "image",
    "скача",
    "загруз",
    "онлайн",
    "сервер",
    "сайт",
    "server",
    "site",
    "облачн",
    "интернет",
    "download",
    "upload",
    "online",
    "web",
    "herunterlad",
    "hochlad",
    // Запуск, звук и камера.
    "запус",
    "выполн",
    "макрос",
    "диктов",
    "микрофон",
    "камер",
    "скан",
    "запис",
    "голос",
    "run",
    "launch",
    "start",
    "macro",
    "dictat",
    "microphone",
    "mic",
    "camera",
    "scan",
    "record",
    "voice",
    "ausführ",
    "makro",
    "diktier",
    "mikrofon",
    "kamera",
    "aufnahm",
    "aufzeich",
    // Буфер обмена и файлы.
    "встав",
    "копир",
    "вырез",
    "буфер",
    "файл",
    "откры",
    "импорт",
    "экспорт",
    "новы",
    "новая",
    "paste",
    "copy",
    "cut",
    "clipboard",
    "file",
    "open",
    "import",
    "export",
    "new",
    "einfüg",
    "kopier",
    "ausschneid",
    "zwischenablage",
    "datei",
    "öffn",
    "exportier",
    "neu",
    // Настройки, обои, справка.
    "настро",
    "параметр",
    "свойств",
    "фон",
    "обои",
    "рабоч",
    "справк",
    "отзыв",
    "setting",
    "option",
    "preferenc",
    "propert",
    "background",
    "wallpaper",
    "desktop",
    "help",
    "feedback",
    "einstell",
    "eigenschaft",
    "hintergrund",
    "hilfe",
];

/// Начала подписей заливки: «залить цветом» рисует, хотя слово «цвет» под запретом.
const FILLS: &[&str] = &["залив", "залит", "fill", "füll"];

/// Слова о цвете, которые у заливки разрешены. Остальные запреты действуют и на неё.
const PAINT: &[&str] = &["цвет", "color", "colour", "farb"];

/// Называет ли подпись заливку.
pub(super) fn fills(name: &str) -> bool {
    let low = name.to_lowercase();
    FILLS.iter().any(|f| low.starts_with(f))
}

/// Обещает ли подпись только рисование.
fn draws(name: &str) -> bool {
    let low = name.to_lowercase();
    let fill = fills(name);
    !low.trim().is_empty()
        && !low
            .split(|c: char| !c.is_alphanumeric())
            // Короткие слова сравниваются целиком: «ai» есть и в «air».
            .any(|w| {
                let paint = fill && PAINT.iter().any(|p| w.starts_with(p));
                !paint
                    && FORBIDDEN.iter().any(|f| {
                        if f.chars().count() <= 3 {
                            w == *f
                        } else {
                            w.starts_with(f)
                        }
                    })
            })
}

/// Стоят ли кнопки рядом и одного ли они размера: это одна группа.
fn together(a: &UiRect, b: &UiRect) -> bool {
    let size = |r: &UiRect| (r.right - r.left, r.bottom - r.top);
    let ((aw, ah), (bw, bh)) = (size(a), size(b));
    let gap_x = a.left.max(b.left) - a.right.min(b.right);
    let gap_y = a.top.max(b.top) - a.bottom.min(b.bottom);
    (aw - bw).abs() <= 2
        && (ah - bh).abs() <= 2
        && ((gap_x <= GAP && gap_y <= -(ah / 2)) || (gap_y <= GAP && gap_x <= -(aw / 2)))
}

/// Все кнопки группы, в которой стоит `from`, по цепочке соседей.
fn group(items: &[(&UiElement, UiRect)], from: usize) -> Vec<usize> {
    let mut found = vec![from];
    let mut at = 0;
    while at < found.len() {
        let (e, r) = &items[found[at]];
        for (i, (other, rect)) in items.iter().enumerate() {
            if other.role == e.role && !found.contains(&i) && together(r, rect) {
                found.push(i);
            }
        }
        at += 1;
    }
    found
}

/// Кнопки, которые можно испытать: кисть, её соседи по группе и сетки выбираемых фигур. Кисть
/// первая. `allowed` — общий запрет на опасные подписи. `ask` узнаёт образцы кнопки: широкий поиск
/// по окну их не спрашивает и отвечает «все».
pub(super) fn candidates<D>(
    all: &[UiElement],
    tools: &PaintTools<'_, D>,
    sheet: CanvasRect,
    allowed: &dyn Fn(&str) -> bool,
    ask: &dyn Fn(&UiElement) -> Patterns,
) -> Vec<UiElement> {
    let Some(pick) = &tools.dabs else {
        return Vec::new();
    };
    let swatches: Vec<_> = tools.palette.iter().map(|(_, e)| e.rect).collect();
    let fine = |e: &UiElement| {
        e.rect != pick.pipette.rect && !swatches.contains(&e.rect) && allowed(&e.name)
    };
    choose(all, &pick.pencil, sheet, &fine, ask)
}

fn choose(
    all: &[UiElement],
    pencil: &UiElement,
    sheet: CanvasRect,
    allowed: &dyn Fn(&UiElement) -> bool,
    ask: &dyn Fn(&UiElement) -> Patterns,
) -> Vec<UiElement> {
    let items: Vec<(&UiElement, UiRect)> = all
        .iter()
        .filter(|e| {
            matches!(
                e.role,
                UiRole::Button | UiRole::ListItem | UiRole::RadioButton
            )
        })
        .filter_map(|e| e.rect.map(|r| (e, r)))
        .filter(|(_, r)| {
            r.right <= sheet.left
                || r.left >= sheet.right
                || r.bottom <= sheet.top
                || r.top >= sheet.bottom
        })
        .collect();
    let beside: Vec<usize> = items
        .iter()
        .position(|(e, _)| e.rect == pencil.rect)
        .map_or_else(Vec::new, |at| group(&items, at));
    let mut chosen = beside.clone();
    let mut seen = beside.clone();
    for i in 0..items.len() {
        if seen.contains(&i) || !items[i].0.patterns.contains(Patterns::SELECT) {
            continue;
        }
        let grid = group(&items, i);
        seen.extend(&grid);
        if grid.len() >= GRID {
            chosen.extend(grid);
        }
    }
    let mut out = vec![pencil.clone()];
    for i in chosen {
        let e = items[i].0;
        // Одно имя у двух кнопок: берём первую.
        let known = out.iter().any(|o| normalize(&o.name) == normalize(&e.name));
        if !known && out.len() < MAX_TOOLS && e.enabled && draws(&e.name) && allowed(e) {
            let patterns = match e.patterns {
                Patterns::ALL => ask(e),
                known => known,
            };
            // Соседи кисти нажимаются так же, как она; из сетки фигуру выбирают.
            let alike = if beside.contains(&i) {
                patterns == pencil.patterns
            } else {
                patterns.contains(Patterns::SELECT)
            };
            if alike && !patterns.contains(Patterns::EXPAND) {
                out.push(UiElement {
                    patterns,
                    ..e.clone()
                });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn button(name: &str, role: UiRole, patterns: Patterns, x: i32, y: i32) -> UiElement {
        UiElement {
            name: name.into(),
            role,
            enabled: true,
            automation_id: "".into(),
            rect: Some(UiRect {
                left: x,
                top: y,
                right: x + 32,
                bottom: y + 32,
            }),
            patterns,
            over: false,
            runtime_id: Box::new([x, y]),
        }
    }

    /// Берутся соседи кисти и сетка фигур; отдельный переключатель и опасные слова — нет.
    #[test]
    fn only_the_brush_group_and_shape_grids_are_tried() {
        let tool = |n, x, y| button(n, UiRole::Button, Patterns::TOGGLE, x, y);
        let pencil = tool("Карандаш", 300, 80);
        let mut all = vec![
            pencil.clone(),
            tool("Заливка", 334, 80),
            tool("Текст", 368, 80),
            tool("Масштаб", 368, 114),
            tool("Copilot", 334, 114),
            tool("Ластик", 300, 114),
            tool("Боковая панель", 900, 80),
        ];
        for (i, n) in [
            "Линия",
            "Овал",
            "Звезда",
            "Сердце",
            "Вставить",
            "Ромб",
            "Стрелка",
        ]
        .into_iter()
        .enumerate()
        {
            let x = 500 + 34 * i32::try_from(i).unwrap_or(0);
            all.push(button(n, UiRole::ListItem, Patterns::SELECT, x, 80));
        }
        let sheet = CanvasRect {
            left: 100,
            top: 200,
            right: 1200,
            bottom: 800,
        };
        // Широкий поиск образцов не знает: они узнаются по одной кнопке.
        let truth = all.clone();
        let ask = |e: &UiElement| {
            let same = truth.iter().find(|t| t.runtime_id == e.runtime_id);
            same.map_or(Patterns::ALL, |t| t.patterns)
        };
        for e in &mut all {
            e.patterns = Patterns::ALL;
        }
        let names: Vec<String> = choose(&all, &pencil, sheet, &|_| true, &ask)
            .iter()
            .map(|e| e.name.to_string())
            .collect();
        assert_eq!(
            names,
            [
                "Карандаш",
                "Заливка",
                "Ластик",
                "Текст",
                "Линия",
                "Овал",
                "Звезда",
                "Сердце",
                "Ромб",
                "Стрелка"
            ]
        );
        for bad in [
            "Войти",
            "Set as desktop background",
            "Image Creator",
            "Диктовать",
            "Экспорт",
            "Залить файл",
            "Залить на сервер",
            "Fill from clipboard",
            "Изменить цвета",
        ] {
            assert!(!draws(bad), "{bad}");
        }
        for good in [
            "Скругленный прямоугольник",
            "Five-point star",
            "Залить цветом",
            "Fill with color",
            "Выноска-облако",
        ] {
            assert!(draws(good), "{good}");
        }
    }
}
