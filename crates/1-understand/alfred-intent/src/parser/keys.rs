//! Клавиша, названная вслух: «нажми пробел», «нажми энтер», «нажми стрелку вниз», «нажми эф пять».
//!
//! Только одиночные клавиши, которые так зовут все. Сочетания («контрол бэ») решает мозг: буквы на
//! слух путаются, а нажатие не отменить.

use alfred_domain::PlanKey;

use crate::normalize::{eq_fold, trim_edges};
use crate::sums::numbers_said;

/// Как клавишу зовут и как её называют руки.
const NAMES: &[(&str, &[&str])] = &[
    ("enter", &["энтер", "ентер", "интер", "enter", "ввод"]),
    ("space", &["пробел", "спейс", "space"]),
    ("escape", &["эскейп", "искейп", "эск", "escape", "esc"]),
    ("tab", &["таб", "табуляция", "табуляцию", "tab"]),
    ("delete", &["делит", "делете", "delete", "del"]),
    (
        "backspace",
        &["бэкспейс", "бекспейс", "бакспейс", "backspace"],
    ),
    ("home", &["хоум", "home"]),
    ("end", &["энд", "end"]),
    (
        "pageup",
        &["пейдж ап", "пэйдж ап", "page up", "страница вверх"],
    ),
    (
        "pagedown",
        &["пейдж даун", "пэйдж даун", "page down", "страница вниз"],
    ),
    ("up", &["стрелка вверх", "стрелку вверх", "вверх стрелку"]),
    ("down", &["стрелка вниз", "стрелку вниз", "вниз стрелку"]),
    ("left", &["стрелка влево", "стрелку влево"]),
    ("right", &["стрелка вправо", "стрелку вправо"]),
];
/// Буква F у клавиш с номером.
const F: &[&str] = &["f", "ф", "эф"];

/// Клавиша по словам хозяина, без слова «клавиша».
pub(super) fn spoken_key(said: &str) -> Option<PlanKey> {
    let words: Vec<&str> = said
        .split_whitespace()
        .map(trim_edges)
        .filter(|w| !w.is_empty() && !["клавишу", "клавиша"].iter().any(|k| eq_fold(w, k)))
        .collect();
    let said = words.join(" ");
    if let Some((key, _)) = NAMES
        .iter()
        .find(|(_, names)| names.iter().any(|n| eq_fold(&said, n)))
    {
        return PlanKey::new(key);
    }
    // «F5», «ф 5», «эф пять»: после буквы одно число, иначе это «файл 5».
    let low = said.to_lowercase();
    let number = F
        .iter()
        .find_map(|f| low.strip_prefix(f))
        .filter(|n| n.starts_with(|c: char| c == ' ' || c == '-' || c.is_ascii_digit()))?
        .trim_start_matches([' ', '-']);
    if number.contains(' ') {
        return None;
    }
    let n: u8 = match &numbers_said(number)[..] {
        [n] => n.parse().ok()?,
        _ => return None,
    };
    PlanKey::new(&format!("f{n}")).filter(|_| (1..=12).contains(&n))
}
