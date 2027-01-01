//! Установленные программы в подсказке мозга.
//!
//! Мозг писал `open` по памяти, а программа на этом ПК подписана иначе, и шаг терялся. Имена
//! ставятся в системный промпт один раз на запуск: он один на тёплый процесс и кэшируется, так что
//! список почти не стоит времени. По такому списку видно, что за человек сидит за ПК: бесплатному
//! облаку он не отдаётся совсем, а личных программ, банков и паролей в нём нет и для подписки.

use std::sync::OnceLock;

use alfred_app_maps::may_name;
use alfred_turn::AppListing;

/// Больше этого знаков список не занимает. Не поместилось: ближайшие имена мозг получит после
/// первой же строки с незнакомым.
const ROOM: usize = 1500;
/// Чем начинается список.
const NOTE: &str = "Programs installed on this PC, not all: browsers, messengers, mail and some others are missing here, call those by their usual names. After open, close, focus, minimize, maximize and after @ write the name exactly as here: ";

static NAMES: OnceLock<Box<str>> = OnceLock::new();

/// Запомнить список до первого запроса к мозгу. Второй список за запуск не берётся: системный
/// промпт не должен меняться, иначе тёплый процесс мозга перезапускается. Инструменты без ярлыка
/// в список не идут: их десятки, мозг знает их точные имена и сам.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn remember(apps: &[AppListing]) {
    let own = apps
        .iter()
        .filter(|(app, shown, _, strict)| !strict && may_name(app, shown, false));
    let line = line_of(own.map(|(_, shown, ..)| &**shown));
    if !line.is_empty() {
        let _ = NAMES.set(line.into());
    }
}

/// Строка для системного промпта; `None`: индекс ещё не пришёл.
pub(crate) fn note() -> Option<&'static str> {
    NAMES.get().map(|n| &**n)
}

fn line_of<'a>(names: impl Iterator<Item = &'a str>) -> String {
    let mut out = String::new();
    for name in names.map(str::trim).filter(|n| !n.is_empty()) {
        if NOTE.len() + out.chars().count() + name.chars().count() > ROOM {
            break;
        }
        out.push_str(if out.is_empty() { NOTE } else { "; " });
        out.push_str(name);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_lists_names_and_stays_short() {
        assert_eq!(line_of([].into_iter()), "");
        let line = line_of(["Камера", " ", "Notepad++"].into_iter());
        assert!(line.starts_with("Programs installed"), "{line}");
        assert!(line.ends_with("Камера; Notepad++"), "{line}");
        let many = line_of(std::iter::repeat_n("Очень длинное название", 1000));
        assert!(many.chars().count() <= ROOM + 2, "{}", many.chars().count());
    }
}
