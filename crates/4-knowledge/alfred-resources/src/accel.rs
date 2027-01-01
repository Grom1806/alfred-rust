//! Таблица ускорителей `RT_ACCELERATOR`: записи по 8 байт.

/// Запись таблицы: команда и клавиша.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Accel {
    /// Номер команды.
    pub id: u32,
    /// Клавиши: `ctrl+shift+s`.
    pub chord: String,
}

const FVIRTKEY: u16 = 0x01;
const FSHIFT: u16 = 0x04;
const FCONTROL: u16 = 0x08;
const FALT: u16 = 0x10;
const LAST: u16 = 0x80;

/// Имя виртуальной клавиши.
fn key_name(vk: u16) -> String {
    match vk {
        0x08 => "backspace".into(),
        0x09 => "tab".into(),
        0x0D => "enter".into(),
        0x1B => "escape".into(),
        0x20 => "space".into(),
        0x21 => "pageup".into(),
        0x22 => "pagedown".into(),
        0x23 => "end".into(),
        0x24 => "home".into(),
        0x25 => "left".into(),
        0x26 => "up".into(),
        0x27 => "right".into(),
        0x28 => "down".into(),
        0x2D => "insert".into(),
        0x2E => "delete".into(),
        0x30..=0x39 | 0x41..=0x5A => char::from(u8::try_from(vk).unwrap_or(b'?'))
            .to_ascii_lowercase()
            .to_string(),
        0x70..=0x87 => format!("f{}", vk - 0x6F),
        other => format!("vk{other:02x}"),
    }
}

/// Записи таблицы ускорителей. Обрезанный ресурс даёт то, что успело прочитаться.
#[must_use]
pub fn parse_accel(bytes: &[u8]) -> Vec<Accel> {
    let mut out = Vec::new();
    for chunk in bytes.as_chunks::<8>().0 {
        let word = |at: usize| u16::from_le_bytes([chunk[at], chunk[at + 1]]);
        let (flags, key, id) = (word(0), word(2), word(4));
        let mut chord = String::new();
        for (bit, name) in [(FCONTROL, "ctrl+"), (FSHIFT, "shift+"), (FALT, "alt+")] {
            if flags & bit != 0 {
                chord.push_str(name);
            }
        }
        if flags & FVIRTKEY != 0 {
            chord.push_str(&key_name(key));
        } else {
            match key {
                1..=26 => {
                    if flags & FCONTROL == 0 {
                        chord.push_str("ctrl+");
                    }
                    chord.push(char::from(b'a' + u8::try_from(key - 1).unwrap_or(0)));
                }
                _ => match char::from_u32(u32::from(key)).filter(|c| !c.is_control()) {
                    Some(c) => chord.extend(c.to_lowercase()),
                    None => chord.extend(["code", &key.to_string()]),
                },
            }
        }
        out.push(Accel {
            id: u32::from(id),
            chord,
        });
        if flags & LAST != 0 {
            break;
        }
    }
    out
}
