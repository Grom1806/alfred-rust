//! Поля, которым UIA не назвала вида: панель без имени с классом окна `ComboBox` или `Edit`.
//! Правило общее для любой программы; здесь только разбор прочитанного, без вызовов системы.

use std::cell::Cell;

use alfred_desktop::{Patterns, UiRect, UiRole};

/// Данные элемента из снимка окна.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) struct Item {
    pub(crate) name: Box<str>,
    pub(crate) role: UiRole,
    pub(crate) enabled: bool,
    pub(crate) automation_id: Box<str>,
    pub(crate) rect: Option<UiRect>,
    /// Образцы спрашиваются только у найденных элементов; `None` — ещё не спрашивали.
    pub(crate) patterns: Cell<Option<Patterns>>,
    /// Вид взят из класса окна (см. [`class_role`]).
    pub(crate) by_class: bool,
    /// Прочитан из меню или диалога поверх окна.
    pub(crate) over: bool,
}

/// Каким полем считать безымянную панель с этим классом окна.
pub(crate) fn class_role(class: &str) -> Option<UiRole> {
    match class {
        "ComboBox" => Some(UiRole::ComboBox),
        "Edit" => Some(UiRole::Edit),
        _ => None,
    }
}

/// Готовый редактор текста, который программы встраивают целиком. Для чужого класса это же
/// сообщение вернуло бы заголовок окна вместо текста, поэтому классы названы.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn text_component(class: &str) -> bool {
    let class = class.to_ascii_lowercase();
    class == "scintilla" || class.starts_with("richedit")
}

/// Годится ли `AutomationId` безымянного элемента под запрос. Две буквы есть почти в любом
/// идентификаторе, поэтому короткий запрос годится только полю по классу и только целиком.
pub(crate) fn id_fits(query: &str, id: &str, by_class: bool, part: impl FnOnce() -> bool) -> bool {
    if query.chars().count() > 2 {
        part()
    } else {
        by_class && query == id
    }
}

/// Слово запроса `query` (он в нормальной форме), по которому программа ищет сама: самое длинное. Весь
/// запрос не годится: `&`, «…» и двойных пробелов в нём уже нет, а в имени они есть. Слово короче трёх
/// букв нашлось бы в половине окна.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn key_word(query: &str) -> Option<&str> {
    let letters = |w: &&str| w.chars().count();
    query
        .split(' ')
        .max_by_key(letters)
        .filter(|w| letters(w) >= 3)
}

/// Внутреннее поле ввода составного списка это тот же список, а не второе поле; поле без
/// имени называется подписью слева от него.
pub(crate) fn settle(items: &mut [Item]) {
    let lists: Vec<UiRect> = items
        .iter()
        .filter(|i| i.by_class && i.role == UiRole::ComboBox)
        .filter_map(|i| i.rect)
        .collect();
    for i in 0..items.len() {
        let (true, Some(r)) = (items[i].by_class, items[i].rect) else {
            continue;
        };
        if items[i].role == UiRole::Edit && lists.iter().any(|l| inside(r, *l)) {
            items[i].role = UiRole::Other;
            items[i].by_class = false;
            continue;
        }
        let label = items
            .iter()
            .filter(|t| t.role == UiRole::Text && !t.name.is_empty())
            .filter_map(|t| Some((t.rect?, &t.name)))
            .filter(|(t, _)| {
                let middle = i32::midpoint(t.top, t.bottom);
                let gap = r.left - t.right;
                (r.top..r.bottom).contains(&middle) && (-2..=2 * (r.bottom - r.top)).contains(&gap)
            })
            .max_by_key(|(t, _)| t.right)
            .map(|(_, name)| name.clone());
        if let Some(label) = label {
            items[i].name = label;
        }
    }
}

/// Кнопка со стрелкой (`arrows` её места в списке) часто содержит обычную кнопку с тем же именем:
/// «Вставить» и внутри «Вставить». Это одно и то же дважды, и остаётся внутренняя: иначе по имени
/// не выбрать ни одну.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn whole_with_part(items: &mut [Item], arrows: &[usize]) {
    /// Части идут в обходе сразу за целым.
    const PARTS: usize = 4;
    for &i in arrows {
        let Some((whole, after)) = items.get(i..).and_then(<[Item]>::split_first) else {
            continue;
        };
        let part = |p: &Item| {
            p.role == whole.role
                && p.name == whole.name
                && p.rect
                    .zip(whole.rect)
                    .is_some_and(|(p, whole)| inside(p, whole))
        };
        if after.iter().take(PARTS).any(part) {
            items[i].role = UiRole::Other;
        }
    }
}

/// Молчит ли окно о том, что внутри `area`: ничего, что можно нажать или заполнить. Панель или
/// документ на всё окно, даже с именем, о кнопках не говорят. Рамка окна со своими «Свернуть» и
/// «Закрыть» лежит снаружи и не в счёт.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn silent_inside(items: &[Item], area: UiRect) -> bool {
    area.right > area.left
        && !items
            .iter()
            .any(|i| i.role.is_control() && i.rect.is_some_and(|r| middle_in(r, area)))
}

/// Лежит ли середина `r` внутри `area`.
pub(crate) fn middle_in(r: UiRect, area: UiRect) -> bool {
    let (x, y) = (
        i32::midpoint(r.left, r.right),
        i32::midpoint(r.top, r.bottom),
    );
    (area.left..area.right).contains(&x) && (area.top..area.bottom).contains(&y)
}

/// Окно программы под её же меню и диалогами с рамками `over`. Заперто (`shut`): его кнопок сейчас не
/// нажать. Закрытая сверху кнопка места на снимке не имеет, там видно другое окно; лист и поле
/// ввода остаются на месте, они больше любого меню.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn beneath(items: &mut [Item], over: &[UiRect], shut: bool) {
    for i in items {
        i.enabled &= !shut;
        let covered = |r: UiRect| over.iter().any(|o| middle_in(r, *o));
        if i.role.is_control() && i.role != UiRole::Edit && i.rect.is_some_and(covered) {
            i.rect = None;
        }
    }
}

/// Нет ли среди `items` того же самого: имя, вид и место.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn is_new(items: &[Item], one: &Item) -> bool {
    !items
        .iter()
        .any(|had| had.rect == one.rect && had.role == one.role && had.name == one.name)
}

fn inside(a: UiRect, b: UiRect) -> bool {
    a.left >= b.left && a.top >= b.top && a.right <= b.right && a.bottom <= b.bottom
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(name: &str, role: UiRole, by_class: bool, left: i32, right: i32) -> Item {
        Item {
            name: name.into(),
            role,
            over: false,
            enabled: true,
            automation_id: "".into(),
            rect: Some(UiRect {
                left,
                top: 10,
                right,
                bottom: 30,
            }),
            patterns: Cell::new(None),
            by_class,
        }
    }

    #[test]
    fn a_window_under_its_own_dialog_offers_nothing_to_press() {
        let menu = [UiRect {
            left: 0,
            top: 0,
            right: 50,
            bottom: 100,
        }];
        let all = || {
            [
                item("Под меню", UiRole::Button, false, 10, 30),
                item("Лист", UiRole::Document, false, 0, 60),
                item("Рядом", UiRole::Button, false, 60, 90),
            ]
        };
        let state = |items: &[Item]| -> Vec<(bool, bool)> {
            items
                .iter()
                .map(|i| (i.enabled, i.rect.is_some()))
                .collect()
        };
        let mut open = all();
        beneath(&mut open, &menu, false);
        assert_eq!(state(&open), [(true, false), (true, true), (true, true)]);
        let mut shut = all();
        beneath(&mut shut, &[], true);
        assert_eq!(state(&shut), [(false, true); 3]);
    }

    #[test]
    fn only_a_window_silent_inside_is_asked_the_old_way() {
        let area = UiRect {
            left: 0,
            top: 0,
            right: 800,
            bottom: 600,
        };
        let mut frame = item("Закрыть", UiRole::Button, false, 700, 740);
        frame.rect = frame.rect.map(|r| UiRect {
            top: -30,
            bottom: 0,
            ..r
        });
        // Панель и документ на всё окно, даже с именем, о кнопках ничего не говорят.
        let mut items = vec![
            frame,
            item("Без имени 1", UiRole::Other, false, 0, 800),
            item("Без имени 1", UiRole::Document, false, 0, 800),
        ];
        assert!(silent_inside(&items, area));
        let bold = item("Жирный", UiRole::Button, false, 100, 130);
        assert!(is_new(&items, &bold));
        items.push(bold);
        assert!(!silent_inside(&items, area));
        assert!(!is_new(
            &items,
            &item("Жирный", UiRole::Button, false, 100, 130)
        ));
        assert!(is_new(
            &items,
            &item("Жирный", UiRole::Button, false, 200, 230)
        ));
        // Свёрнутое окно места не занимает: спрашивать нечего.
        assert!(!silent_inside(&[], UiRect { right: 0, ..area }));
    }

    #[test]
    fn a_program_is_asked_for_the_longest_word() {
        let word = |name: &str| key_word(&alfred_desktop::normalize(name)).map(str::to_owned);
        assert_eq!(word("Новости &  События…").as_deref(), Some("события"));
        assert_eq!(word("Q&A"), None);
        assert_eq!(word("Ок да"), None);
        assert_eq!(word(""), None);
    }

    #[test]
    fn a_short_id_is_found_only_whole() {
        assert!(id_fits("13", "13", true, || true));
        assert!(!id_fits("3", "13", true, || true));
        assert!(!id_fits("13", "13", false, || true));
    }

    #[test]
    fn a_nameless_list_takes_the_label_and_hides_its_inner_edit() {
        assert_eq!(class_role("ComboBox"), Some(UiRole::ComboBox));
        assert_eq!(class_role("XLDESK"), None);
        let mut items = [
            item("Адрес", UiRole::Text, false, 0, 50),
            item("", UiRole::ComboBox, true, 55, 200),
            item("", UiRole::Edit, true, 57, 180),
        ];
        settle(&mut items);
        assert_eq!(&*items[1].name, "Адрес");
        assert_eq!(items[2].role, UiRole::Other);
    }

    /// Office держит внутри кнопки со стрелкой обычную с тем же именем: по имени не выбиралась ни
    /// одна, и «Вставить» мозг не видел.
    #[test]
    fn a_button_with_an_arrow_is_not_shown_twice() {
        let mut items = [
            item("Вставить", UiRole::Button, false, 0, 60),
            item("Вставить", UiRole::Button, false, 0, 40),
            item("Кисти", UiRole::Button, false, 60, 120),
            item("Фигуры", UiRole::Button, false, 120, 180),
        ];
        whole_with_part(&mut items, &[0, 2, 9]);
        assert_eq!(items[0].role, UiRole::Other);
        assert!(items[1..].iter().all(|i| i.role == UiRole::Button));
    }
}
