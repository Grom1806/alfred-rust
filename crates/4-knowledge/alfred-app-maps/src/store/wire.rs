//! Двоичный формат карты: общая таблица строк (имя, клавиша, идентификатор встречаются
//! сотни раз) и узлы из чисел переменной длины. Читается с проверкой границ: испорченный файл
//! даёт `None`, а не панику.

use std::collections::HashMap;

use alfred_desktop::{UiRole, Via};
use alfred_domain::AppId;

use crate::model::{AppMap, MAX_DEPTH, MAX_NODES, MapNode};

const MAGIC: &[u8; 4] = b"ALM2";
/// Прежние карты: в них могли остаться имена недавних документов.
const OLD_MAGIC: &[u8; 4] = b"ALM1";
const ROLES: [UiRole; 14] = [
    UiRole::ComboBox,
    UiRole::RadioButton,
    UiRole::TreeItem,
    UiRole::Text,
    UiRole::Document,
    UiRole::Button,
    UiRole::Edit,
    UiRole::MenuItem,
    UiRole::ListItem,
    UiRole::Tab,
    UiRole::CheckBox,
    UiRole::Hyperlink,
    UiRole::Other,
    // В файлах лежит место в этом списке: новое только в конец.
    UiRole::Number,
];
const VIAS: [Via; 3] = [Via::Direct, Via::Expand, Via::Select];
const HAS_SHORTCUT: u8 = 1;
const HAS_AUTO_ID: u8 = 2;
const HAS_HELP: u8 = 4;

fn put(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push(u8::try_from(v & 0x7f).unwrap_or(0) | 0x80);
        v >>= 7;
    }
    out.push(u8::try_from(v).unwrap_or(0));
}

fn put_str(out: &mut Vec<u8>, s: &str) {
    put(out, s.len() as u64);
    out.extend_from_slice(s.as_bytes());
}

/// Таблица строк: каждая строка записывается один раз.
#[derive(Default)]
struct Strings<'a> {
    ids: HashMap<&'a str, u64>,
    list: Vec<&'a str>,
}

impl<'a> Strings<'a> {
    fn id(&mut self, s: &'a str) -> u64 {
        if let Some(&i) = self.ids.get(s) {
            return i;
        }
        let i = self.list.len() as u64;
        self.ids.insert(s, i);
        self.list.push(s);
        i
    }
}

pub(super) fn encode(map: &AppMap) -> Vec<u8> {
    let mut strings = Strings::default();
    let mut body = Vec::with_capacity(map.nodes.len() * 12);
    put(&mut body, map.nodes.len() as u64);
    for n in &map.nodes {
        put(&mut body, strings.id(&n.name));
        let role = ROLES
            .iter()
            .position(|r| *r == n.role)
            .unwrap_or(ROLES.len() - 1);
        let via = VIAS.iter().position(|v| *v == n.via).unwrap_or(0);
        body.push(u8::try_from(role).unwrap_or(0));
        body.push(u8::try_from(via).unwrap_or(0));
        let flags = u8::from(n.shortcut.is_some()) * HAS_SHORTCUT
            + u8::from(n.auto_id.is_some()) * HAS_AUTO_ID
            + u8::from(n.help.is_some()) * HAS_HELP;
        body.push(flags);
        put(&mut body, u64::from(n.parent.map_or(0, |p| p + 1)));
        put(&mut body, n.path.len() as u64);
        for p in &n.path {
            put(&mut body, u64::from(*p));
        }
        for s in [&n.shortcut, &n.auto_id, &n.help].into_iter().flatten() {
            put(&mut body, strings.id(s));
        }
    }
    let mut out = Vec::with_capacity(body.len() + 256);
    out.extend_from_slice(MAGIC);
    put_str(&mut out, map.app.as_str());
    put_str(&mut out, &map.version_hint);
    put(&mut out, map.built_at);
    put(&mut out, map.sections.len() as u64);
    for (k, h) in &map.sections {
        put(&mut out, u64::from(*k));
        out.extend_from_slice(&h.to_le_bytes());
    }
    put(&mut out, strings.list.len() as u64);
    for s in &strings.list {
        put_str(&mut out, s);
    }
    out.extend_from_slice(&body);
    out
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn byte(&mut self) -> Option<u8> {
        let (&b, rest) = self.0.split_first()?;
        self.0 = rest;
        Some(b)
    }

    fn num(&mut self) -> Option<u64> {
        let mut v = 0_u64;
        for shift in (0..64).step_by(7) {
            let b = self.byte()?;
            v |= u64::from(b & 0x7f) << shift;
            if b & 0x80 == 0 {
                return Some(v);
            }
        }
        None
    }

    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(head)
    }

    fn str(&mut self) -> Option<&'a str> {
        let n = usize::try_from(self.num()?).ok()?;
        std::str::from_utf8(self.take(n)?).ok()
    }
}

pub(super) fn decode(bytes: &[u8]) -> Option<AppMap> {
    if let Some(old) = bytes.strip_prefix(OLD_MAGIC) {
        let mut map = decode_body(old)?;
        crate::learn::forget_documents(&mut map);
        return Some(map);
    }
    decode_body(bytes.strip_prefix(MAGIC)?)
}

fn decode_body(bytes: &[u8]) -> Option<AppMap> {
    let mut r = Reader(bytes);
    let app = AppId::new(r.str()?)?;
    let version_hint: Box<str> = r.str()?.into();
    let built_at = r.num()?;
    let n_sections = usize::try_from(r.num()?).ok()?;
    let mut sections = Vec::with_capacity(n_sections.min(4096));
    for _ in 0..n_sections {
        let k = u32::try_from(r.num()?).ok()?;
        let h = u64::from_le_bytes(r.take(8)?.try_into().ok()?);
        sections.push((k, h));
    }
    let n_strings = usize::try_from(r.num()?).ok()?;
    // Строк не больше, чем байтов: так лживое число не выделит память зря.
    let mut strings: Vec<&str> = Vec::with_capacity(n_strings.min(r.0.len()));
    for _ in 0..n_strings {
        strings.push(r.str()?);
    }
    let get = |r: &mut Reader<'_>| -> Option<Box<str>> {
        let i = usize::try_from(r.num()?).ok()?;
        strings.get(i).map(|s| (*s).into())
    };
    let n_nodes = usize::try_from(r.num()?).ok()?;
    if n_nodes > MAX_NODES {
        return None;
    }
    let mut nodes: Vec<MapNode> = Vec::with_capacity(n_nodes);
    for i in 0..n_nodes {
        let name = get(&mut r)?;
        let role = *ROLES.get(usize::from(r.byte()?))?;
        let via = *VIAS.get(usize::from(r.byte()?))?;
        let flags = r.byte()?;
        let parent = match u32::try_from(r.num()?).ok()? {
            0 => None,
            p => Some(p - 1),
        };
        // Предок всегда раньше потомка.
        if parent.is_some_and(|p| p as usize >= i) {
            return None;
        }
        let len = usize::try_from(r.num()?).ok()?;
        if len > MAX_DEPTH {
            return None;
        }
        let mut path = Vec::with_capacity(len);
        for _ in 0..len {
            path.push(u16::try_from(r.num()?).ok()?);
        }
        let mut opt = |bit: u8| -> Option<Option<Box<str>>> {
            if flags & bit == 0 {
                return Some(None);
            }
            get(&mut r).map(Some)
        };
        let shortcut = opt(HAS_SHORTCUT)?;
        let auto_id = opt(HAS_AUTO_ID)?;
        let help = opt(HAS_HELP)?;
        nodes.push(MapNode {
            name,
            role,
            path: path.into_boxed_slice(),
            shortcut,
            parent,
            auto_id,
            help,
            via,
        });
    }
    Some(AppMap {
        app,
        version_hint,
        nodes,
        built_at,
        sections,
    })
}
