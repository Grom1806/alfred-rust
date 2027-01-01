//! Клавиши, которые план может нажать внутри окна.
//!
//! Два круга. Общие ([`KEYS`]) ходят, выделяют и правят текст: они значат одно и то же везде и
//! ничего не отправляют. Остальные у каждой программы свои: `F12` в Writer включает нумерацию, `B`
//! в Photoshop берёт кисть. Мозг знает их на память, а разрешены были только общие, и строка
//! `key ctrl+e` пропадала вместе с набором за ней. Свои сочетания ([`PlanKey::is_own`]) исполнитель
//! пускает только в рабочую программу, которая ни о чём не спрашивает.
//!
//! Закрытие, выход, удаление мимо Корзины, `Alt` с буквой (нажимает кнопку, не называя её), `Win`,
//! клавиши самой Windows и видеокарты не входят никуда и типом не выражаются. Сохранить,
//! копировать и вставить умеет `cmd`: у него своя проверка.

use std::sync::LazyLock;

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Общие клавиши в том виде, в каком это понимают руки.
const KEYS: &[&str] = &[
    "enter",
    "tab",
    "shift+tab",
    "escape",
    "up",
    "down",
    "left",
    "right",
    "home",
    "ctrl+home",
    "end",
    "ctrl+end",
    "pageup",
    "pagedown",
    "ctrl+up",
    "ctrl+down",
    "ctrl+left",
    "ctrl+right",
    "ctrl+z",
    "ctrl+y",
    "ctrl+f",
    "shift+up",
    "shift+down",
    "shift+left",
    "shift+right",
    "shift+home",
    "shift+end",
    "shift+pageup",
    "shift+pagedown",
    "ctrl+shift+up",
    "ctrl+shift+down",
    "ctrl+shift+left",
    "ctrl+shift+right",
    "ctrl+shift+home",
    "ctrl+shift+end",
    "ctrl+a",
    "ctrl+b",
    "ctrl+i",
    "ctrl+u",
    "f2",
    // Показ слайдов и окно печати: сами ничего не меняют и не печатают.
    "f5",
    "shift+f5",
    "ctrl+p",
];

/// Одиночные клавиши, из которых складываются свои сочетания программ, кроме букв, цифр и F1..F12.
const NAMED: &[&str] = &[
    "enter",
    "tab",
    "escape",
    "space",
    "backspace",
    "delete",
    "up",
    "down",
    "left",
    "right",
    "home",
    "end",
    "pageup",
    "pagedown",
    "minus",
    "equal",
    "comma",
    "period",
    "slash",
    "backslash",
    "semicolon",
    "quote",
    "backtick",
    "bracketleft",
    "bracketright",
];

/// Как ещё зовут те же клавиши.
const SAME: &[(&str, &str)] = &[
    ("esc", "escape"),
    ("return", "enter"),
    ("del", "delete"),
    ("bksp", "backspace"),
    ("spacebar", "space"),
    ("pgup", "pageup"),
    ("pgdn", "pagedown"),
    ("pgdown", "pagedown"),
    ("control", "ctrl"),
    ("strg", "ctrl"),
    ("-", "minus"),
    ("=", "equal"),
    ("plus", "equal"),
    (",", "comma"),
    (".", "period"),
    ("/", "slash"),
    ("\\", "backslash"),
    (";", "semicolon"),
    ("'", "quote"),
    ("`", "backtick"),
    ("[", "bracketleft"),
    ("]", "bracketright"),
];

/// Чего не нажимает никто: закрытие окна и выход, удаление насовсем, клавиши самой Windows, кнопка
/// диалога по букве, правка через буфер (она у `cmd`) и поворот экрана.
///
/// Есть клавиши, которые ловит не программа впереди, а вся система: оверлей NVIDIA (`Alt+F9` начинает
/// запись, `Alt+F8` эфир, `Alt+F1` снимок) и `Ctrl+Alt+буква`, на которую вешают ярлыки и вызов
/// самого Альфреда; на немецкой раскладке это ещё и `AltGr`, то есть знак.
fn never(ctrl: bool, alt: bool, shift: bool, key: &str) -> bool {
    let one = key.len() == 1;
    let arrow = matches!(key, "up" | "down" | "left" | "right");
    let closes = matches!(key, "f4" | "w" | "q") && (ctrl || (alt && !one));
    let forever = key == "delete" && (shift || (ctrl && alt));
    let system = (alt && matches!(key, "tab" | "escape" | "space")) || (ctrl && key == "escape");
    let unseen = alt && !ctrl && one;
    let clipboard = ctrl && !alt && (matches!(key, "c" | "x" | "v") || (key == "s" && !shift));
    let overlay = alt
        && !ctrl
        && !shift
        && matches!(key, "f1" | "f2" | "f3" | "f7" | "f8" | "f9" | "f10" | "f12");
    // Заголовки и сноска Word: в остальных программах их закрывает `alfred_app_maps::key_closed`.
    let word = ctrl && alt && !shift && matches!(key, "1" | "2" | "3" | "f");
    let shortcut = ctrl && alt && (one || arrow) && !word;
    closes || forever || system || unseen || clipboard || overlay || shortcut
}

/// Свои сочетания программ, `ctrl+alt+shift+клавиша` в этом порядке. Нужны редко, поэтому
/// складываются при первом обращении.
static OWN: LazyLock<Vec<String>> = LazyLock::new(|| {
    let letters = ('a'..='z').chain('0'..='9').map(String::from);
    let numbered = (1..=12).map(|n| format!("f{n}"));
    let keys: Vec<String> = letters
        .chain(numbered)
        .chain(NAMED.iter().map(|k| (*k).to_owned()))
        .collect();
    let mut out = Vec::new();
    for mods in 0..8u8 {
        let (ctrl, alt, shift) = (mods & 4 != 0, mods & 2 != 0, mods & 1 != 0);
        for key in keys.iter().filter(|k| !never(ctrl, alt, shift, k)) {
            let part = |on: bool, name: &'static str| if on { name } else { "" };
            let name = [
                part(ctrl, "ctrl+"),
                part(alt, "alt+"),
                part(shift, "shift+"),
                key,
            ]
            .concat();
            if !KEYS.contains(&name.as_str()) {
                out.push(name);
            }
        }
    }
    out
});

/// Сочетание в едином виде: порядок частей и другие имена (`Strg`, `Esc`) приводятся к одному.
/// `None`: хоть одна часть не клавиша.
fn combo(text: &str) -> Option<String> {
    const MODS: [&str; 3] = ["ctrl", "alt", "shift"];
    // Пробелы бывают вокруг «+» и в «page up»: «f1 2» это не F12.
    let low = text.to_lowercase();
    let mut low = low.split('+').map(str::trim).collect::<Vec<_>>().join("+");
    low = low
        .replace("page up", "pageup")
        .replace("page down", "pagedown");
    // «ctrl++»: последний плюс это сама клавиша.
    if let Some(mods) = low.strip_suffix("++") {
        low = format!("{mods}+equal");
    }
    let same = |part: &str| {
        let known = SAME.iter().find(|(said, _)| *said == part);
        known.map_or_else(|| part.to_owned(), |(_, name)| (*name).to_owned())
    };
    let mut parts: Vec<String> = low.split('+').map(same).collect();
    let key = parts.pop()?;
    let plain = key.len() == 1 && key.bytes().all(|b| b.is_ascii_alphanumeric());
    let numbered = key
        .strip_prefix('f')
        .and_then(|n| n.parse::<u8>().ok())
        .is_some_and(|n| (1..=12).contains(&n) && key == format!("f{n}"));
    if !plain && !numbered && !NAMED.contains(&key.as_str()) {
        return None;
    }
    if parts.iter().any(|m| !MODS.contains(&m.as_str())) {
        return None;
    }
    let count = parts.len();
    parts.sort_by_key(|m| MODS.iter().position(|n| n == m));
    parts.dedup();
    if parts.len() != count {
        return None;
    }
    parts.push(key);
    Some(parts.join("+"))
}

/// Разрешённая клавиша или сочетание.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PlanKey(&'static str);

impl PlanKey {
    /// Клавиша по названию, без учёта регистра, пробелов и порядка `Ctrl`, `Alt` и `Shift`.
    /// `None`: такой в списке нет.
    #[must_use]
    pub fn new(text: &str) -> Option<Self> {
        let name = combo(text)?;
        let own = || OWN.iter().find(|k| **k == name).map(String::as_str);
        KEYS.iter()
            .copied()
            .find(|k| *k == name)
            .or_else(own)
            .map(Self)
    }

    /// Сочетание для рук.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        self.0
    }

    /// Не общая клавиша, а своя у каждой программы: в чужой переписке, в Проводнике и перед вопросом
    /// она сделала бы неизвестно что.
    #[must_use]
    pub fn is_own(self) -> bool {
        !KEYS.contains(&self.0)
    }

    /// Сочетание или `F1`..`F12`: так не зовут кнопку, поэтому `press ctrl+b` тоже о клавишах.
    #[must_use]
    pub fn is_shortcut(self) -> bool {
        self.0.contains('+') || (self.0.len() > 1 && self.0[1..].parse::<u8>().is_ok())
    }

    /// Пробел, хоть бы и с приставкой: нажимает кнопку под фокусом.
    #[must_use]
    pub fn is_space(self) -> bool {
        self.0 == "space" || self.0.ends_with("+space")
    }

    /// `Enter`, хоть бы и с `Ctrl` или `Shift`: может нажать кнопку или отправить сообщение.
    #[must_use]
    pub fn is_enter(self) -> bool {
        self.0 == "enter" || self.0.ends_with("+enter")
    }
}

impl Serialize for PlanKey {
    fn serialize<S: Serializer>(&self, out: S) -> Result<S::Ok, S::Error> {
        out.serialize_str(self.0)
    }
}

impl<'de> Deserialize<'de> for PlanKey {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        let text = String::deserialize(from)?;
        Self::new(&text).ok_or_else(|| D::Error::custom("клавиша не из списка"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn common_keys_mean_the_same_everywhere() {
        for (said, name) in [
            (" Shift + Home ", "shift+home"),
            ("Esc", "escape"),
            ("shift+ctrl+End", "ctrl+shift+end"),
            ("Strg+Z", "ctrl+z"),
            ("Page Down", "pagedown"),
        ] {
            let key = PlanKey::new(said).unwrap_or_else(|| unreachable!("{said}"));
            assert_eq!((key.as_str(), key.is_own()), (name, false), "{said}");
        }
    }

    /// Сочетания, которые у каждой программы свои: мозг знает их на память.
    #[test]
    fn a_program_has_keys_of_its_own() {
        for (said, name) in [
            ("ctrl+e", "ctrl+e"),
            ("F12", "f12"),
            ("Shift+F12", "shift+f12"),
            ("Delete", "delete"),
            ("backspace", "backspace"),
            ("b", "b"),
            ("shift+alt+Right", "alt+shift+right"),
            ("ctrl+/", "ctrl+slash"),
            ("ctrl++", "ctrl+equal"),
            ("ctrl+-", "ctrl+minus"),
            ("ctrl+shift+s", "ctrl+shift+s"),
            ("ctrl+Enter", "ctrl+enter"),
        ] {
            let key = PlanKey::new(said).unwrap_or_else(|| unreachable!("{said}"));
            assert_eq!((key.as_str(), key.is_own()), (name, true), "{said}");
        }
        let is = |said: &str, what: fn(PlanKey) -> bool| PlanKey::new(said).is_some_and(what);
        assert!(is("ctrl+enter", PlanKey::is_enter) && !is("ctrl+e", PlanKey::is_enter));
        assert!(is("f12", PlanKey::is_shortcut) && is("ctrl+b", PlanKey::is_shortcut));
        assert!(!is("enter", PlanKey::is_shortcut) && !is("f", PlanKey::is_shortcut));
    }

    #[test]
    fn closing_deleting_forever_and_windows_keys_do_not_exist() {
        for bad in [
            "alt+f4",
            "ctrl+f4",
            "ctrl+w",
            "ctrl+shift+w",
            "ctrl+q",
            "shift+delete",
            "ctrl+shift+delete",
            "ctrl+alt+delete",
            "alt+tab",
            "alt+space",
            "ctrl+escape",
            "ctrl+shift+escape",
            "ctrl+alt+up",
            // Всей системы: видеокарта, ярлыки и вызов самого Альфреда.
            "alt+f9",
            "alt+f10",
            "ctrl+alt+a",
            "ctrl+alt+shift+f",
            "ctrl+alt+shift+p",
            "win",
            "win+r",
            "insert",
            "shift+insert",
            // Кнопка вопроса по букве: «Да» и «Удалить» нажимались бы, не называя себя.
            "alt+y",
            "alt+shift+s",
            // Сохранить и буфер обмена: через `cmd`, там своя проверка.
            "ctrl+s",
            "ctrl+v",
            "ctrl+shift+v",
            "ctrl+c",
            "ctrl+x",
            "ctrl",
            "ctrl+",
            "ctrl+ctrl+e",
            "f1 2",
            "f13",
            "ctrl+фыва",
            "e+ctrl",
            "",
        ] {
            assert_eq!(PlanKey::new(bad), None, "{bad}");
        }
    }
}
