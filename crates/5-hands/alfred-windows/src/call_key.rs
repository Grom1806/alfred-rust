//! Клавиша вызова: разбор названия и отказ от сочетаний, которые отняли бы обычные клавиши.

/// Почему клавиша не занята.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallKeyError {
    /// Название не разобралось или сочетание слишком простое.
    Unfit,
    /// Её уже держит другая программа.
    Busy,
    /// Система отказала (или это не Windows).
    Refused,
}

/// Модификаторы `RegisterHotKey` и код клавиши. Клавиша отнимается у всех программ сразу,
/// поэтому нужны два модификатора («Ctrl+C» осталась бы без копирования) или ряд F13..F24: F2 и F5 нужны программам.
#[cfg(any(windows, test))]
fn parse(name: &str) -> Option<(u32, u16)> {
    let chord = crate::chord::parse_chord(name)?;
    let mods = chord.mods().iter().fold(0, |all, vk| {
        // MOD_ALT, MOD_SHIFT, MOD_CONTROL.
        all | match vk {
            0x12 => 1,
            0x10 => 4,
            _ => 2,
        }
    });
    let spare = (0x7c..=0x87).contains(&chord.key());
    (spare || chord.mods().len() >= 2).then_some((mods, chord.key()))
}

/// Занять клавишу `name` («Ctrl+Alt+A») на всю систему. `pressed` зовётся на каждое нажатие в
/// отдельном потоке; ложь в ответе освобождает клавишу. Другие нажатия хозяина не читаются.
pub fn listen_call_key(
    name: &str,
    pressed: impl Fn() -> bool + Send + 'static,
) -> Result<(), CallKeyError> {
    #[cfg(windows)]
    {
        let (mods, key) = parse(name).ok_or(CallKeyError::Unfit)?;
        crate::sys::listen_call_key(mods, key, pressed)
    }
    #[cfg(not(windows))]
    {
        let _ = (name, pressed);
        Err(CallKeyError::Refused)
    }
}

#[cfg(test)]
mod tests {
    use super::parse;

    #[test]
    fn everyday_keys_are_never_taken_from_the_owner() {
        assert_eq!(parse("Ctrl+Alt+A"), Some((3, 0x41)));
        assert_eq!(parse("f13"), Some((0, 0x7c)));
        for bad in [
            "f9", "Ctrl+C", "Shift+A", "A", "Alt+Tab", "Alt+F4", "Win+A", "",
        ] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }
}
