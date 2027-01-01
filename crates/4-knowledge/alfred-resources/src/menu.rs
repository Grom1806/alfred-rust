//! Меню `RT_MENU`: старый формат и расширенный (`MENUEX`). Читаются только пункты-листья.

/// Пункт меню без вложенных.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Leaf {
    /// Путь «Файл > Создать»: без `&` и без подписи клавиши.
    pub path: String,
    /// Номер команды; у разделителя 0.
    pub id: u32,
    /// Клавиша из текста пункта после табуляции.
    pub shown: Option<String>,
}

/// Ограничения от испорченных и враждебных файлов.
const MAX_DEPTH: usize = 12;
const MAX_NAME: usize = 128;
const MAX_PATH: usize = 512;

struct Cur<'a> {
    b: &'a [u8],
    at: usize,
}

impl Cur<'_> {
    fn u16(&mut self) -> Option<u16> {
        let v = self.b.get(self.at..self.at + 2)?;
        self.at += 2;
        Some(u16::from_le_bytes([v[0], v[1]]))
    }
    fn u32(&mut self) -> Option<u32> {
        let v = self.b.get(self.at..self.at + 4)?;
        self.at += 4;
        Some(u32::from_le_bytes([v[0], v[1], v[2], v[3]]))
    }
    fn text(&mut self) -> Option<String> {
        let mut units = Vec::new();
        loop {
            let u = self.u16()?;
            if u == 0 {
                break;
            }
            units.push(u);
            if units.len() > 512 {
                return None;
            }
        }
        Some(String::from_utf16_lossy(&units))
    }
    fn align4(&mut self) {
        self.at = (self.at + 3) & !3;
    }
}

/// Текст пункта: имя без `&` и клавиша после табуляции.
/// Чужой текст: один `&` убирается (подчёркнутая буква), `&&` это знак `&`, управляющие знаки
/// и всё после 128 знаков отбрасываются.
fn clean(t: &str) -> String {
    let mut out = String::new();
    let mut chars = t.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '&' {
            if chars.peek() == Some(&'&') {
                chars.next();
                out.push('&');
            }
        } else if !c.is_control() {
            out.push(c);
        }
    }
    out.trim().chars().take(MAX_NAME).collect()
}

/// Общие пределы разбора на программу вместе с её языковыми файлами.
#[derive(Debug, Clone, Copy)]
pub struct Budget {
    /// Сколько пунктов и клавиш ещё можно взять.
    pub items: usize,
    /// Сколько знаков текста ещё можно взять.
    pub text: usize,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            items: 20_000,
            text: 2 * 1024 * 1024,
        }
    }
}

fn split_text(raw: &str) -> (String, Option<String>) {
    let (name, key) = raw
        .split_once('\t')
        .map_or((raw, None), |(n, k)| (n, Some(k)));
    (clean(name), key.map(clean).filter(|k| !k.is_empty()))
}

fn push(
    out: &mut Vec<Leaf>,
    bud: &mut Budget,
    trail: &[String],
    name: &str,
    id: u32,
    key: Option<String>,
) {
    if bud.items == 0 || name.is_empty() {
        return;
    }
    let mut path = trail.join(" > ");
    if !path.is_empty() {
        path.push_str(" > ");
    }
    path.push_str(name);
    let path: String = path.chars().take(MAX_PATH).collect();
    if path.len() > bud.text {
        bud.items = 0;
        return;
    }
    bud.items -= 1;
    bud.text -= path.len();
    out.push(Leaf {
        path,
        id,
        shown: key,
    });
}

/// Старый формат: флаги, номер (у не-подменю), текст.
fn list_v0(
    c: &mut Cur,
    bud: &mut Budget,
    trail: &mut Vec<String>,
    out: &mut Vec<Leaf>,
) -> Option<()> {
    const POPUP: u16 = 0x10;
    const END: u16 = 0x80;
    if trail.len() > MAX_DEPTH {
        return None;
    }
    loop {
        let flags = c.u16()?;
        if flags & POPUP != 0 {
            let (name, _) = split_text(&c.text()?);
            trail.push(name);
            list_v0(c, bud, trail, out)?;
            trail.pop();
        } else {
            let id = u32::from(c.u16()?);
            let (name, key) = split_text(&c.text()?);
            if id != 0 {
                push(out, bud, trail, &name, id, key);
            }
        }
        if bud.items == 0 {
            return None;
        }
        if flags & END != 0 {
            return Some(());
        }
    }
}

/// Расширенный формат: тип, состояние, номер, признаки, текст с выравниванием.
fn list_v1(
    c: &mut Cur,
    bud: &mut Budget,
    trail: &mut Vec<String>,
    out: &mut Vec<Leaf>,
) -> Option<()> {
    if trail.len() > MAX_DEPTH {
        return None;
    }
    loop {
        c.align4();
        let (_kind, _state, id) = (c.u32()?, c.u32()?, c.u32()?);
        let info = c.u16()?;
        let (name, key) = split_text(&c.text()?);
        c.align4();
        if info & 0x01 != 0 {
            let _help = c.u32()?;
            trail.push(name);
            list_v1(c, bud, trail, out)?;
            trail.pop();
        } else if id != 0 {
            push(out, bud, trail, &name, id, key);
        }
        if bud.items == 0 {
            return None;
        }
        if info & 0x80 != 0 {
            return Some(());
        }
    }
}

/// Пункты меню из ресурса. Испорченный ресурс даёт то, что успело прочитаться.
#[must_use]
pub fn parse_menu(bytes: &[u8]) -> Vec<Leaf> {
    parse_menu_in(bytes, &mut Budget::default())
}

/// То же с общим пределом на программу.
#[must_use]
pub fn parse_menu_in(bytes: &[u8], bud: &mut Budget) -> Vec<Leaf> {
    let mut c = Cur { b: bytes, at: 0 };
    let (Some(version), Some(offset)) = (c.u16(), c.u16()) else {
        return Vec::new();
    };
    c.at = 4 + usize::from(offset);
    let mut out = Vec::new();
    let _ = match version {
        0 => list_v0(&mut c, bud, &mut Vec::new(), &mut out),
        1 => list_v1(&mut c, bud, &mut Vec::new(), &mut out),
        _ => None,
    };
    out
}
