//! Строки плана по снимку окна: `look image`, `click x y`, `click #N` и свободная мышь.
//!
//! Мозг видит картинку окна впереди и называет точку в тысячных долях окна, 0..=1000 по каждой
//! оси. Слово `click` с двумя числами не путается со `click <текст>` (ссылка на странице):
//! текст из двух чисел ссылкой не бывает. `click #17` это номер с ярлыка на снимке; что на нём
//! написано, мозг читает вместе со снимком, поэтому в общей подсказке этой строки нет.
//!
//! За точкой мозг пишет, что там: `click 412 300 fill tool`. По этим словам судится риск, поэтому
//! такая строка годится и там, где у места нет имени: значок, холст, фигура, дорожка. Без слов
//! остаётся прежний `click x y`, он жмёт только названное самой программой.

use alfred_domain::{ActionKind, DRAG_POINTS, Held, MouseAct, MouseDo, SheetPoint, Target};

use crate::PlanLine;

/// Фрагмент подсказки модели: как смотреть на окно и работать в нём мышью.
pub const PICTURE_PROTOCOL: &str = "\
look image - take a picture of the window in front; it is shown to you with the next step, and again after every step by the mouse\n\
click <x> <y> <what is there> - press this point of the picture, x and y in thousandths of it (0 left/top, 1000 right/bottom); a yellow number beside it is surer: `click #17 fill tool`; \
also double, right, hover; for anything that has no name in the list: an icon, a canvas, a shape, a track, a menu drawn by the program itself; \
`right #12`, `hover #12` - the same on a listed element, no picture needed\n\
drag <x> <y> > <x> <y> [> ...] <what> - press there, lead and let go: draw, move, resize, select an area, a slider, an edge\n\
wheel <x> <y> <up|down|left|right> [1-20]; hold keys with any of these: `shift+drag ...`, `ctrl+click ...`\n\
Several mouse lines in one reply are fine while the place they need is already on the picture; after a step that opens or moves something write `look image`. Say honestly what is there: send, delete and pay are asked from the owner\n";

/// Строка плана по снимку или `None`, если строка не про снимок.
pub(crate) fn picture_line(word: &str, rest: &str) -> Option<PlanLine> {
    if word.eq_ignore_ascii_case("look") && rest.eq_ignore_ascii_case("image") {
        return Some(PlanLine::Act(ActionKind::LookImage));
    }
    if let Some(line) = mouse_line(word, rest) {
        return Some(line);
    }
    if !word.eq_ignore_ascii_case("click") {
        return None;
    }
    if let Some(n) = rest.strip_prefix('#') {
        let digits = (1..=4).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit());
        let n = n.parse().ok().filter(|n| digits && *n > 0)?;
        return Some(PlanLine::Act(ActionKind::ClickNumber { n }));
    }
    let mut it = rest.split_whitespace();
    let (x, y) = (it.next()?, it.next()?);
    // Ровно два числа: «click 2 3 4» и «click 5 минут» остаются текстом.
    if it.next().is_some() {
        return None;
    }
    let (x, y) = (thousandths(x)?, thousandths(y)?);
    Some(PlanLine::Act(ActionKind::ClickPoint { x, y }))
}

/// Начинается ли строка мышью по снимку: такая строка дальше не переписывается.
pub(crate) fn is_mouse(line: &str) -> bool {
    let (word, rest) = crate::line::split_word(line.trim());
    mouse_line(word, rest).is_some()
}

/// Команда мыши и клавиши перед ней: `shift+drag`, `ctrl+shift+click`.
fn mouse_word(word: &str) -> Option<(&'static str, Held)> {
    let word = word.to_ascii_lowercase().replace('-', "_");
    let mut parts = word.split('+').rev();
    let name = match parts.next()? {
        "click" => "click",
        "double" | "double_click" | "doubleclick" | "dblclick" => "double",
        "right" | "right_click" | "rightclick" => "right",
        "hover" => "hover",
        "drag" => "drag",
        "wheel" => "wheel",
        _ => return None,
    };
    let mut held = Held::default();
    for key in parts {
        match key {
            "ctrl" => held.ctrl = true,
            "shift" => held.shift = true,
            "alt" => held.alt = true,
            _ => return None,
        }
    }
    Some((name, held))
}

/// Две доли в начале текста и остаток. Через пробел или через запятую без пробела.
fn point(text: &str) -> Option<(SheetPoint, &str)> {
    let text = text.trim_start();
    let end = |t: &str| t.find(|c: char| !c.is_ascii_digit()).unwrap_or(t.len());
    let (x, rest) = text.split_at(end(text));
    let rest = rest.strip_prefix(',').unwrap_or(rest).trim_start();
    let (y, rest) = rest.split_at(end(rest));
    // «click 5 минут», «click 2 3-й пункт»: за числами обязан стоять пробел, знак пути или конец.
    let clean = rest.is_empty() || rest.starts_with(|c: char| c.is_whitespace() || c == '>');
    let (x, y) = (thousandths(x)?, thousandths(y)?);
    clean.then_some((SheetPoint { x, y }, rest.trim()))
}

/// `#17 fill tool`: номер с ярлыка и остаток.
fn marked(rest: &str) -> Option<(u16, &str)> {
    let rest = rest.trim_start().strip_prefix('#')?;
    let (n, after) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
    let number = !n.is_empty() && n.len() <= 4 && n.bytes().all(|b| b.is_ascii_digit());
    let n = number
        .then(|| n.parse().ok())
        .flatten()
        .filter(|n| *n > 0)?;
    Some((n, after.trim()))
}

/// Что стоит за точками: слова, а не ещё одно число.
fn words(text: &str) -> Option<Target> {
    let text = text.trim_start_matches(['=', ':', '-', '(']).trim();
    let text = text.trim_end_matches([')', ';']).trim_end();
    text.contains(char::is_alphabetic)
        .then(|| Target::new(text))
}

/// Проценты листа через запятую (`drag 10,20 > 40,60 @ paint`): прежний `drag`, мазок по листу,
/// который нашёл сам Альфред. Чуть за сотню это тоже проценты, только с ошибкой: в тысячных такая
/// строка увела бы мышь в угол окна.
fn of_sheet(rest: &str) -> bool {
    let share = |v: &str| {
        let v = v.trim().trim_end_matches('%');
        v.parse::<f32>().is_ok_and(|v| (0.0..=110.0).contains(&v))
    };
    let path = rest.split(" @ ").next().unwrap_or(rest);
    path.split('>')
        .all(|p| p.split_once(',').is_some_and(|(x, y)| share(x) && share(y)))
}

fn mouse_line(word: &str, rest: &str) -> Option<PlanLine> {
    let (name, held) = mouse_word(word)?;
    let free = held != Held::default();
    if name == "drag" && !free && of_sheet(rest) {
        return None;
    }
    if let Some((mark, after)) = marked(rest).filter(|_| !rest.contains(" @ ")) {
        let act = match name {
            "click" => MouseDo::Click,
            "double" => MouseDo::Double,
            "right" => MouseDo::Right,
            "hover" => MouseDo::Hover,
            _ => return None,
        };
        let what = words(after);
        // `click #17` без слов жмёт только то, что назвала сама программа.
        if what.is_none() && act == MouseDo::Click && !free {
            return None;
        }
        let act = MouseAct {
            act,
            held,
            path: [].into(),
            mark: Some(mark),
            what: what.unwrap_or_else(|| Target::new("")),
        };
        return Some(PlanLine::Act(ActionKind::Mouse { act: Box::new(act) }));
    }
    let Some((first, after)) = point(rest) else {
        return named(word, name, held, rest);
    };
    let (act, path, what) = match name {
        "drag" => {
            let (path, what) = way(first, after)?;
            (MouseDo::Drag, path, what)
        }
        "wheel" => {
            let mut it = after.split_whitespace();
            let to = it.next()?.to_ascii_lowercase();
            let n: i8 = it.next().map_or(Some(3), |n| n.parse().ok())?;
            let n = n.clamp(1, 20);
            let act = match to.as_str() {
                "up" => MouseDo::Wheel(n),
                "down" => MouseDo::Wheel(-n),
                "right" => MouseDo::Sideways(n),
                "left" => MouseDo::Sideways(-n),
                _ => return None,
            };
            (act, [first].into(), None)
        }
        "hover" => (MouseDo::Hover, [first].into(), words(after)),
        _ => {
            let act = match name {
                "double" => MouseDo::Double,
                "right" => MouseDo::Right,
                _ => MouseDo::Click,
            };
            let what = words(after);
            // Без слов это прежний `click x y`: он жмёт только то, что программа назвала сама.
            if what.is_none() && act == MouseDo::Click && !free {
                return None;
            }
            (act, [first].into(), what)
        }
    };
    let what = what.unwrap_or_else(|| Target::new(""));
    let act = MouseAct {
        act,
        held,
        path,
        mark: None,
        what,
    };
    Some(PlanLine::Act(ActionKind::Mouse { act: Box::new(act) }))
}

/// `right_click Файл`, `hover Правка`: место назвала сама программа. Одно `right` ещё не команда
/// («right answer»), а двойной щелчок по имени это обычное нажатие.
fn named(word: &str, name: &str, held: Held, rest: &str) -> Option<PlanLine> {
    let act = match name {
        "right" if word.to_ascii_lowercase().contains("click") => MouseDo::Right,
        "hover" => MouseDo::Hover,
        _ => return None,
    };
    let rest = rest.trim();
    // Номер, который не подставился, имени не значит.
    let what = (!rest.starts_with(['#', '@']) && !rest.contains(" @ ")).then(|| words(rest))??;
    let act = MouseAct {
        act,
        held,
        path: [].into(),
        mark: None,
        what,
    };
    Some(PlanLine::Act(ActionKind::Mouse { act: Box::new(act) }))
}

/// Путь `x y > x y [> x y ...] [что]`.
fn way(first: SheetPoint, mut after: &str) -> Option<(Box<[SheetPoint]>, Option<Target>)> {
    let mut path = vec![first];
    while let Some(next) = after.strip_prefix('>') {
        let (p, rest) = point(next)?;
        path.push(p);
        after = rest;
    }
    ((2..=DRAG_POINTS).contains(&path.len())).then(|| (path.into(), words(after)))
}

/// Целое 0..=1000 без знака и без лишнего: «+5», «5.5», «1001» не точки.
fn thousandths(s: &str) -> Option<u16> {
    if s.is_empty() || s.len() > 4 || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok().filter(|n| *n <= 1000)
}

#[cfg(test)]
mod tests {
    use alfred_domain::{ActionKind, Held, MouseAct, MouseDo, SheetPoint};

    use super::{PICTURE_PROTOCOL, picture_line};
    use crate::PlanLine;

    #[test]
    fn point_is_two_integers_in_range() {
        assert_eq!(
            picture_line("click", "412 300"),
            Some(PlanLine::Act(ActionKind::ClickPoint { x: 412, y: 300 }))
        );
        assert_eq!(
            picture_line("CLICK", "0 1000"),
            Some(PlanLine::Act(ActionKind::ClickPoint { x: 0, y: 1000 }))
        );
        // Не точки: уходят в разбор ссылки по тексту.
        for rest in [
            "1001 5", "5", "5 6 7", "+5 6", "5.5 6", "Log in", "-1 4", "",
        ] {
            assert_eq!(picture_line("click", rest), None, "{rest}");
        }
    }

    fn mouse(line: &str) -> Option<MouseAct> {
        let (word, rest) = crate::line::split_word(line);
        match picture_line(word, rest)? {
            PlanLine::Act(ActionKind::Mouse { act }) => Some(*act),
            _ => None,
        }
    }

    /// Мышь пишут так, как пишется само: клавиши впереди, слова за точкой, скобки и дефисы.
    #[test]
    fn the_mouse_takes_a_point_and_words() {
        let at = |x, y| SheetPoint { x, y };
        for (line, act, path, what) in [
            (
                "click 412 300 fill tool",
                MouseDo::Click,
                vec![at(412, 300)],
                "fill tool",
            ),
            (
                "click 412,300 (значок заливки)",
                MouseDo::Click,
                vec![at(412, 300)],
                "значок заливки",
            ),
            (
                "double 500 500 the blue shape",
                MouseDo::Double,
                vec![at(500, 500)],
                "the blue shape",
            ),
            (
                "double-click 500 500",
                MouseDo::Double,
                vec![at(500, 500)],
                "",
            ),
            (
                "right_click 10 990 - 3-й пункт",
                MouseDo::Right,
                vec![at(10, 990)],
                "3-й пункт",
            ),
            (
                "hover 5 5 menu File",
                MouseDo::Hover,
                vec![at(5, 5)],
                "menu File",
            ),
            (
                "wheel 500 500 down",
                MouseDo::Wheel(-3),
                vec![at(500, 500)],
                "",
            ),
            (
                "wheel 500 500 up 40",
                MouseDo::Wheel(20),
                vec![at(500, 500)],
                "",
            ),
            (
                "wheel 1 2 left 2",
                MouseDo::Sideways(-2),
                vec![at(1, 2)],
                "",
            ),
            (
                "drag 100 200 > 300 400 roof",
                MouseDo::Drag,
                vec![at(100, 200), at(300, 400)],
                "roof",
            ),
            (
                "drag 100,200 > 300,400 > 500,200",
                MouseDo::Drag,
                vec![at(100, 200), at(300, 400), at(500, 200)],
                "",
            ),
        ] {
            let got = mouse(line).unwrap_or_else(|| unreachable!("{line}"));
            assert_eq!(
                (got.act, &*got.path, got.what.as_str()),
                (act, &*path, what),
                "{line}"
            );
            assert_eq!(got.held, Held::default(), "{line}");
        }
        let held = mouse("ctrl+shift+drag 1 2 > 3 4 square").map(|m| m.held);
        assert_eq!(
            held,
            Some(Held {
                ctrl: true,
                shift: true,
                alt: false
            })
        );
        assert!(mouse("ctrl+click 100 100").is_some_and(|m| m.held.ctrl));
    }

    /// У названного программой точка не нужна: правая кнопка и наведение по имени.
    #[test]
    fn a_name_is_a_place_too() {
        for (line, act, what) in [
            (
                "right_click Файл отчёт.docx",
                MouseDo::Right,
                "Файл отчёт.docx",
            ),
            ("right-click Далее", MouseDo::Right, "Далее"),
            ("hover Правка", MouseDo::Hover, "Правка"),
        ] {
            let got = mouse(line).unwrap_or_else(|| unreachable!("{line}"));
            assert_eq!(
                (got.act, got.what.as_str(), got.path.len()),
                (act, what, 0),
                "{line}"
            );
        }
        for line in ["right_click", "hover 5", "right_click Файл @ word"] {
            assert_eq!(mouse(line), None, "{line}");
        }
    }

    /// Номер с ярлыка точнее точки: со словами он годится и там, где программа молчит.
    #[test]
    fn a_number_with_words_is_a_place() {
        for (line, act, mark, what) in [
            ("click #17 fill tool", MouseDo::Click, 17, "fill tool"),
            ("double #5 слой 2", MouseDo::Double, 5, "слой 2"),
            ("right_click #12", MouseDo::Right, 12, ""),
            ("hover #3", MouseDo::Hover, 3, ""),
        ] {
            let got = mouse(line).unwrap_or_else(|| unreachable!("{line}"));
            assert_eq!(
                (got.act, got.mark, got.what.as_str()),
                (act, Some(mark), what),
                "{line}"
            );
            assert!(got.path.is_empty(), "{line}");
        }
        for line in [
            "click #17",
            "click #0 икс",
            "click #тег слово",
            "drag #1 > #2",
            "double #",
        ] {
            assert_eq!(mouse(line), None, "{line}");
        }
    }

    /// Прежние записи значат прежнее: проценты листа, ссылка по тексту, точка без слов.
    #[test]
    fn older_lines_keep_their_meaning() {
        for line in [
            "drag 10,20 > 40,60",
            "drag 10%,20% > 40%,60% @ paint",
            "click 412 300",
            "click 2 3 4",
            "click 5 минут",
            "click Log in",
            "click #17",
            "right answer",
            "hover",
            "win+click 1 2 x",
            "drag 100 200",
            "wheel 100 100 around",
            "click 1001 5 icon",
        ] {
            assert_eq!(mouse(line), None, "{line}");
        }
    }

    #[test]
    fn number_is_one_tag() {
        assert_eq!(
            picture_line("click", "#17"),
            Some(PlanLine::Act(ActionKind::ClickNumber { n: 17 }))
        );
        for rest in ["#", "#0", "#+5", "#12345", "#5 #6", "#хэштег"] {
            assert_eq!(picture_line("click", rest), None, "{rest}");
        }
    }

    #[test]
    fn look_image_is_exact() {
        assert_eq!(
            picture_line("look", "image"),
            Some(PlanLine::Act(ActionKind::LookImage))
        );
        assert_eq!(picture_line("look", "image now"), None);
        assert_eq!(picture_line("look", ""), None);
    }

    #[test]
    fn protocol_text_is_plain() {
        assert!(PICTURE_PROTOCOL.is_ascii());
        assert!(PICTURE_PROTOCOL.contains("look image"));
        for line in [
            "click <x> <y>",
            "drag <x> <y> > <x> <y>",
            "wheel <x> <y>",
            "shift+drag",
            "right #12",
        ] {
            assert!(PICTURE_PROTOCOL.contains(line), "{line}");
        }
    }
}
