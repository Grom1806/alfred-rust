//! Сочетание клавиш из карты программы («Ctrl+Shift+S») в коды виртуальных клавиш.
//!
//! Чистый разбор без Win32, поэтому проверяется на любой ОС. Разбирается только то, что
//! однозначно и безопасно отправить одним нажатием: модификаторы `Ctrl`, `Shift`, `Alt` и
//! одна клавиша (буква, цифра, F1..F24 или служебная). Клавиша без модификатора допустима
//! только из рядов F1..F24: голая буква ушла бы в поле ввода текстом. `Alt+F4` не разбирается:
//! закрытие окна идёт отдельным действием, а не нажатием кнопки. Всё остальное (цепочки
//! «Alt+F, S», «Win+…», незнакомые названия) — `None`, и нажатие идёт через UI Automation.

/// Виртуальный код `Ctrl`.
const VK_CONTROL: u16 = 0x11;
/// Виртуальный код `Shift`.
const VK_SHIFT: u16 = 0x10;
/// Виртуальный код `Alt` (`VK_MENU`).
const VK_MENU: u16 = 0x12;
/// Виртуальный код `F4`.
const VK_F4: u16 = 0x73;

/// Разобранное сочетание: до трёх модификаторов и одна клавиша.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Chord {
    mods: [u16; 3],
    mods_len: usize,
    key: u16,
}

impl Chord {
    /// Коды модификаторов в порядке нажатия.
    pub(crate) fn mods(&self) -> &[u16] {
        &self.mods[..self.mods_len]
    }

    /// Код основной клавиши.
    pub(crate) const fn key(&self) -> u16 {
        self.key
    }

    /// Стрелка, Home, End или листание, одни или с `Shift`: только водит курсором. С `Alt` стрелка
    /// в браузере это «назад», с `Ctrl` листание меняет вкладку.
    #[cfg(any(windows, test))]
    pub(crate) fn walks(&self) -> bool {
        (0x21..=0x28).contains(&self.key) && self.mods().iter().all(|&m| m == VK_SHIFT)
    }
}

/// Код модификатора по названию.
fn modifier(name: &str) -> Option<u16> {
    [
        ("ctrl", VK_CONTROL),
        ("control", VK_CONTROL),
        ("shift", VK_SHIFT),
        ("alt", VK_MENU),
    ]
    .into_iter()
    .find(|(n, _)| name.eq_ignore_ascii_case(n))
    .map(|(_, vk)| vk)
}

/// Код основной клавиши по названию.
fn key_code(name: &str) -> Option<u16> {
    let b = name.as_bytes();
    if let [c] = b {
        return match c.to_ascii_uppercase() {
            c @ (b'A'..=b'Z' | b'0'..=b'9') => Some(u16::from(c)),
            _ => None,
        };
    }
    // F1..F24: коды 0x70..=0x87.
    if let Some(n) = name
        .strip_prefix(['F', 'f'])
        .and_then(|n| n.parse::<u16>().ok())
        .filter(|n| (1..=24).contains(n))
    {
        return Some(0x6F + n);
    }
    [
        ("enter", 0x0D),
        ("return", 0x0D),
        ("esc", 0x1B),
        ("escape", 0x1B),
        ("tab", 0x09),
        ("space", 0x20),
        ("backspace", 0x08),
        ("delete", 0x2E),
        ("del", 0x2E),
        ("insert", 0x2D),
        ("home", 0x24),
        ("end", 0x23),
        ("pageup", 0x21),
        ("pagedown", 0x22),
        ("left", 0x25),
        ("up", 0x26),
        ("right", 0x27),
        ("down", 0x28),
        // Знаки: по коду клавиши, не по символу, поэтому раскладка (русская тоже) не мешает.
        ("backtick", 0xC0),
        ("slash", 0xBF),
        ("backslash", 0xDC),
        ("period", 0xBE),
        ("comma", 0xBC),
        ("minus", 0xBD),
        ("equal", 0xBB),
        ("bracketleft", 0xDB),
        ("bracketright", 0xDD),
        ("semicolon", 0xBA),
        ("quote", 0xDE),
    ]
    .into_iter()
    .find(|(n, _)| name.eq_ignore_ascii_case(n))
    .map(|(_, vk)| vk)
}

/// Разобрать сочетание. `None` — отправлять нельзя.
pub(crate) fn parse_chord(text: &str) -> Option<Chord> {
    parse_one(text, false)
}

/// Сколько сочетаний допускается в одной цепочке пакета.
const MAX_SEQUENCE: usize = 4;

/// Цепочка сочетаний пакета программы через пробел: `ctrl+k s`, `ctrl+g`, `c`. В отличие от
/// [`parse_chord`] допускает голую клавишу (`space`, `c`, `down`): пакет применяется только
/// к окну впереди с известной программой (видеоредактор, редактор кода), где такая клавиша
/// и есть команда. `None` — хоть одно сочетание не разобралось: тогда не отправляется ничего.
pub(crate) fn parse_sequence(text: &str) -> Option<Vec<Chord>> {
    let chords: Vec<Chord> = text
        .split_whitespace()
        .map(|c| parse_one(c, true))
        .collect::<Option<_>>()?;
    (!chords.is_empty() && chords.len() <= MAX_SEQUENCE).then_some(chords)
}

fn parse_one(text: &str, allow_bare: bool) -> Option<Chord> {
    let mut parts = text.split('+').map(str::trim);
    let mut chord = Chord {
        mods: [0; 3],
        mods_len: 0,
        key: 0,
    };
    let mut last = None;
    for part in parts.by_ref() {
        if part.is_empty() {
            return None;
        }
        if let Some(prev) = last.replace(part) {
            let vk = modifier(prev)?;
            if chord.mods().contains(&vk) {
                return None;
            }
            *chord.mods.get_mut(chord.mods_len)? = vk;
            chord.mods_len += 1;
        }
    }
    chord.key = key_code(last?)?;
    let is_function = (0x70..=0x87).contains(&chord.key);
    if chord.mods_len == 0 && !is_function && !allow_bare {
        return None;
    }
    if chord.key == VK_F4 && chord.mods() == [VK_MENU] {
        return None;
    }
    Some(chord)
}

/// Голые клавиши прокрутки и подтверждения, которые руки шлют сами, когда у элемента нет образцов
/// UI Automation: `Enter` после фокуса на кнопку, `PageDown` для прокрутки окна. Только окну впереди.
const NAV_KEYS: [&str; 7] = ["enter", "tab", "space", "pageup", "pagedown", "home", "end"];

/// Как [`parse_chord`], но разрешает ещё и голые клавиши из [`NAV_KEYS`].
pub(crate) fn parse_any(text: &str) -> Option<Chord> {
    if let Some(c) = parse_chord(text) {
        return Some(c);
    }
    let name = text.trim();
    if !NAV_KEYS.iter().any(|k| name.eq_ignore_ascii_case(k)) {
        return None;
    }
    Some(Chord {
        mods: [0; 3],
        mods_len: 0,
        key: key_code(name)?,
    })
}

/// Клавиши этого ряда посылаются с признаком «расширенная» (стрелки и блок над ними).
pub(crate) const fn is_extended(vk: u16) -> bool {
    matches!(vk, 0x21..=0x28 | 0x2C..=0x2E)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> Option<(Vec<u16>, u16)> {
        parse_chord(s).map(|c| (c.mods().to_vec(), c.key()))
    }

    #[test]
    fn parses_common_shortcuts() {
        assert_eq!(
            p("Ctrl+Shift+S"),
            Some((vec![VK_CONTROL, VK_SHIFT], u16::from(b'S')))
        );
        assert_eq!(p("ctrl+s"), Some((vec![VK_CONTROL], u16::from(b'S'))));
        assert_eq!(p("Alt+F"), Some((vec![VK_MENU], u16::from(b'F'))));
        assert_eq!(p("Ctrl + 1"), Some((vec![VK_CONTROL], u16::from(b'1'))));
        assert_eq!(p("Ctrl+Alt+Delete").map(|c| c.1), Some(0x2E));
        assert_eq!(p("F5"), Some((vec![], 0x74)));
        assert_eq!(p("Ctrl+F12"), Some((vec![VK_CONTROL], 0x7B)));
        assert_eq!(p("Shift+F24"), Some((vec![VK_SHIFT], 0x87)));
        assert_eq!(p("Ctrl+PageDown"), Some((vec![VK_CONTROL], 0x22)));
    }

    #[test]
    fn refuses_anything_ambiguous_or_risky() {
        for s in [
            "",
            "S",
            "Enter",
            "Esc",
            "Ctrl",
            "Ctrl+",
            "+S",
            "Ctrl++",
            "Ctrl+Ctrl+S",
            "Alt, F, S",
            "Alt+F, S",
            "Win+E",
            "Ctrl+Shift+Alt+Win+S",
            "Ctrl+Фыва",
            "Ctrl+F25",
            "Ctrl+F0",
            "Alt+F4",
            "alt+f4",
            "Ctrl+Alt+Shift+Tab+S",
        ] {
            assert_eq!(p(s), None, "{s:?}");
        }
        // Другие сочетания с F4 разрешены: Ctrl+F4 закрывает вкладку, а не окно.
        assert!(p("Ctrl+F4").is_some());
    }

    #[test]
    fn bare_navigation_keys_are_for_the_hands_only() {
        let any = |s: &str| parse_any(s).map(|c| (c.mods().to_vec(), c.key()));
        assert_eq!(any("Enter"), Some((vec![], 0x0D)));
        assert_eq!(any("pagedown"), Some((vec![], 0x22)));
        assert_eq!(any(" Space "), Some((vec![], 0x20)));
        // Tab закрепляет значение поля и не нажимает кнопку диалога по умолчанию.
        assert_eq!(any("tab"), Some((vec![], 0x09)));
        assert_eq!(any("ctrl+home"), Some((vec![VK_CONTROL], 0x24)));
        assert_eq!(any("shift+f10"), Some((vec![VK_SHIFT], 0x79)));
        for s in ["S", "Esc", "Delete", "Alt+F4", "Win+E", ""] {
            assert_eq!(any(s), None, "{s:?}");
        }
    }

    #[test]
    fn sequences_allow_bare_keys_and_signs_but_not_alt_f4() {
        let seq = |s: &str| {
            parse_sequence(s).map(|v| {
                v.iter()
                    .map(|c| (c.mods().to_vec(), c.key()))
                    .collect::<Vec<_>>()
            })
        };
        assert_eq!(seq("space"), Some(vec![(vec![], 0x20)]));
        assert_eq!(seq("c"), Some(vec![(vec![], u16::from(b'C'))]));
        assert_eq!(
            seq("ctrl+k s"),
            Some(vec![
                (vec![VK_CONTROL], u16::from(b'K')),
                (vec![], u16::from(b'S'))
            ])
        );
        assert_eq!(seq("ctrl+backtick"), Some(vec![(vec![VK_CONTROL], 0xC0)]));
        assert_eq!(seq("ctrl+shift+backtick").map(|v| v.len()), Some(1));
        assert_eq!(seq("shift+alt+down").map(|v| v.len()), Some(1));
        for bad in [
            "",
            "alt+f4",
            "ctrl+k alt+f4",
            "win+e",
            "ctrl+фыва",
            "a b c d e",
            "ctrl+ctrl+s",
            "ctrl+",
        ] {
            assert_eq!(seq(bad), None, "{bad:?}");
        }
        // Старый разбор по-прежнему не пускает голую букву и знаки без модификатора.
        assert_eq!(parse_chord("c").map(|c| c.key()), None);
        assert_eq!(parse_chord("slash").map(|c| c.key()), None);
        assert_eq!(parse_chord("ctrl+slash").map(|c| c.key()), Some(0xBF));
    }

    #[test]
    fn every_key_step_of_every_builtin_pack_parses() {
        use alfred_app_commands::Step;
        let mut n = 0;
        for p in alfred_app_commands::builtin().packs() {
            for c in &p.commands {
                for s in &c.steps {
                    if let Step::Keys(k) = s {
                        n += 1;
                        assert!(parse_sequence(k).is_some(), "{}/{}: {k}", p.app, c.id);
                    }
                }
            }
        }
        assert!(n > 200, "{n}");
    }

    /// Всё, что план вправе нажать, руки умеют отправить, и наоборот закрытие не проходит нигде.
    #[test]
    fn every_key_a_plan_may_press_can_be_sent() {
        let letters = ('a'..='z').chain('0'..='9').map(String::from);
        let numbered = (1..=12).map(|n| format!("f{n}"));
        let named = "enter tab escape space backspace delete up down left right home end pageup \
                     pagedown minus equal comma period slash backslash semicolon quote backtick \
                     bracketleft bracketright";
        let mut sent = 0;
        for key in letters
            .chain(numbered)
            .chain(named.split_whitespace().map(str::to_owned))
        {
            for mods in [
                "",
                "ctrl+",
                "alt+",
                "shift+",
                "ctrl+alt+",
                "ctrl+shift+",
                "alt+shift+",
                "ctrl+alt+shift+",
            ] {
                let Some(k) = alfred_domain::PlanKey::new(&format!("{mods}{key}")) else {
                    continue;
                };
                sent += 1;
                assert_eq!(
                    parse_sequence(k.as_str()).map(|v| v.len()),
                    Some(1),
                    "{k:?}"
                );
            }
        }
        assert!(sent > 300, "{sent}");
    }

    #[test]
    fn extended_keys_are_the_navigation_block() {
        assert!(is_extended(0x25) && is_extended(0x2E) && is_extended(0x21));
        assert!(!is_extended(u16::from(b'S')) && !is_extended(0x0D));
    }

    #[test]
    fn only_bare_and_shifted_arrows_walk() {
        let walks = |s: &str| parse_one(s, true).map(|c| c.walks());
        for (keys, goes) in [
            ("down", true),
            ("shift+end", true),
            ("alt+left", false),
            ("ctrl+pagedown", false),
            ("enter", false),
            ("delete", false),
        ] {
            assert_eq!(walks(keys), Some(goes), "{keys}");
        }
    }
}
