#![allow(clippy::cast_possible_truncation)]
#![allow(clippy::assert_is_empty)]
//! Разбор на собранных вручную ресурсах.

use super::*;

fn wide(s: &str) -> Vec<u8> {
    s.encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect()
}

fn v0_item(flags: u16, id: Option<u16>, text: &str) -> Vec<u8> {
    let mut b = flags.to_le_bytes().to_vec();
    if let Some(id) = id {
        b.extend(id.to_le_bytes());
    }
    b.extend(wide(text));
    b
}

fn old_menu() -> Vec<u8> {
    // Файл > (Создать\tCtrl+N, Выход); Правка > Отменить\tCtrl+Z (последний).
    let mut b = vec![0, 0, 0, 0];
    b.extend(v0_item(0x10, None, "&Файл"));
    b.extend(v0_item(0, Some(100), "&Создать\tCtrl+N"));
    b.extend(v0_item(0x80, Some(101), "В&ыход"));
    b.extend(v0_item(0x10 | 0x80, None, "&Правка"));
    b.extend(v0_item(0x80, Some(200), "&Отменить\tCtrl+Z"));
    b
}

#[test]
fn old_menu_yields_paths_ids_and_shown_keys() {
    let leaves = parse_menu(&old_menu());
    let got: Vec<(&str, u32, Option<&str>)> = leaves
        .iter()
        .map(|l| (&*l.path, l.id, l.shown.as_deref()))
        .collect();
    assert_eq!(
        got,
        [
            ("Файл > Создать", 100, Some("Ctrl+N")),
            ("Файл > Выход", 101, None),
            ("Правка > Отменить", 200, Some("Ctrl+Z"))
        ]
    );
}

#[test]
fn extended_menu_is_aligned_and_nested() {
    let mut b = vec![1, 0, 4, 0, 0, 0, 0, 0];
    let item = |id: u32, info: u16, text: &str| {
        let mut v = Vec::new();
        v.extend(0_u32.to_le_bytes());
        v.extend(0_u32.to_le_bytes());
        v.extend(id.to_le_bytes());
        v.extend(info.to_le_bytes());
        v.extend(wide(text));
        while v.len() % 4 != 0 {
            v.push(0);
        }
        v
    };
    b.extend(item(0, 0x01 | 0x80, "View"));
    b.extend(0_u32.to_le_bytes());
    b.extend(item(300, 0x80, "Zoom\tCtrl+Plus"));
    let leaves = parse_menu(&b);
    assert_eq!(leaves.len(), 1);
    assert_eq!(
        (leaves[0].path.as_str(), leaves[0].id),
        ("View > Zoom", 300)
    );
}

#[test]
fn accelerators_get_names_and_join_to_menu_with_keys_only_extras() {
    let entry = |flags: u16, key: u16, id: u16| {
        let mut e = Vec::new();
        for w in [flags, key, id, 0] {
            e.extend(w.to_le_bytes());
        }
        e
    };
    let mut table = entry(0x01 | 0x08, 0x4E, 100); // Ctrl+N
    table.extend(entry(0x01 | 0x08 | 0x04, 0x53, 900)); // Ctrl+Shift+S: пункта нет
    table.extend(entry(0x01 | 0x80, 0x7A, 901)); // F11: пункта нет
    let accels = parse_accel(&table);
    assert_eq!(accels[0].chord, "ctrl+n");
    assert_eq!(accels[1].chord, "ctrl+shift+s");
    assert_eq!(accels[2].chord, "f11");
    let raw = Raw {
        menus: parse_menu(&old_menu()),
        accels,
    };
    let commands = join(&raw);
    assert_eq!(commands[0].chords, ["ctrl+n"]);
    let only: Vec<u32> = commands
        .iter()
        .filter(|c| c.keys_only())
        .map(|c| c.id)
        .collect();
    assert_eq!(only, [900, 901]);
}

#[test]
fn broken_or_hostile_resources_do_not_panic() {
    assert!(parse_menu(&[]).is_empty());
    assert!(parse_menu(&[0, 0, 0, 0, 0x10]).is_empty());
    // Вложенность без конца: останавливается на пределе глубины.
    let mut deep = vec![0, 0, 0, 0];
    for _ in 0..40 {
        deep.extend(v0_item(0x10, None, "a"));
    }
    let _ = parse_menu(&deep);
    assert!(parse_accel(&[1, 2, 3]).is_empty());
    assert_eq!(read_bytes(b"not a pe file"), Raw::default());
}

/// Минимальный PE: одна секция с каталогом ресурсов, три уровня, `n` записей на одни данные.
fn tiny_pe(odd: bool, n: usize, data: &[u8]) -> Vec<u8> {
    let raw = if odd { 0x201 } else { 0x200 };
    let mut b = vec![0_u8; raw];
    b[0..2].copy_from_slice(b"MZ");
    b[0x3C..0x40].copy_from_slice(&0x40_u32.to_le_bytes());
    b[0x40..0x44].copy_from_slice(b"PE\0\0");
    b[0x46..0x48].copy_from_slice(&1_u16.to_le_bytes());
    b[0x54..0x56].copy_from_slice(&0xF0_u16.to_le_bytes());
    b[0x58..0x5A].copy_from_slice(&0x20B_u16.to_le_bytes());
    let dirs = 0x58 + 112;
    b[dirs + 16..dirs + 20].copy_from_slice(&0x1000_u32.to_le_bytes());
    let sec = 0x58 + 0xF0;
    for (at, v) in [
        (8, 0x10000_u32),
        (12, 0x1000),
        (16, 0x10000),
        (20, u32::try_from(raw).unwrap_or(0)),
    ] {
        b[sec + at..sec + at + 4].copy_from_slice(&v.to_le_bytes());
    }
    b.resize(raw, 0);
    let dir = |count: u16, entries: &[(u32, u32)]| {
        let mut d = vec![0_u8; 12];
        d.extend(count.to_le_bytes());
        d.extend(0_u16.to_le_bytes());
        for (a, c) in entries {
            d.extend(a.to_le_bytes());
            d.extend(c.to_le_bytes());
        }
        d
    };
    // Корень: тип 9; уровень 2: имя 1; уровень 3: n языков; затем запись данных.
    let l3_at = 16 + 8 + 16 + 8;
    let data_at = l3_at + 16 + 8 * n;
    let mut res = dir(1, &[(9, 0x8000_0000 | 0x18)]);
    res.extend(dir(1, &[(1, 0x8000_0000 | 0x30)]));
    let langs: Vec<(u32, u32)> = (0..n).map(|i| (i as u32, data_at as u32)).collect();
    res.extend(dir(u16::try_from(n).unwrap_or(0), &langs));
    res.extend(0x1000_u32.wrapping_add(data_at as u32 + 16).to_le_bytes());
    res.extend((data.len() as u32).to_le_bytes());
    res.extend([0; 8]);
    res.extend(data);
    b.extend(res);
    b
}

#[test]
fn odd_sections_and_shared_data_are_safe_and_read_once() {
    let accel = [0x81, 0, 0x4E, 0, 100, 0, 0, 0];
    assert_eq!(read_bytes(&tiny_pe(false, 1, &accel)).accels.len(), 1);
    // Нечётное смещение секции и тысяча записей на одни данные: без падения, данные один раз.
    let raw = read_bytes(&tiny_pe(true, 1000, &accel));
    assert_eq!(raw.accels.len(), 1);
}

#[test]
fn control_codes_and_ampersands_are_cleaned_and_text_is_bounded() {
    let key = |flags: u16, code: u16| {
        let mut e = Vec::new();
        for w in [flags | 0x80, code, 5, 0] {
            e.extend(w.to_le_bytes());
        }
        parse_accel(&e)[0].chord.clone()
    };
    assert_eq!(key(0, 1), "ctrl+a");
    let mut b = vec![0, 0, 0, 0];
    b.extend(v0_item(0x80, Some(7), "R&&D\u{1b}[2J&x"));
    assert_eq!(parse_menu(&b)[0].path, "R&D[2Jx");
    // Длинные пути не раздувают память: предел текста на программу.
    let mut b = vec![0, 0, 0, 0];
    let long = "я".repeat(300);
    for _ in 0..5000 {
        b.extend(v0_item(0x10, None, &long));
    }
    b.extend(v0_item(0x80, Some(1), "x"));
    let mut bud = Budget {
        items: 100,
        text: 4096,
    };
    let _ = parse_menu_in(&b, &mut bud);
    assert!(bud.text <= 4096);
}
#[test]
fn many_entries_pointing_at_one_directory_stay_cheap() {
    let accel = [0x81, 0, 0x4E, 0, 100, 0, 0, 0];
    let began = std::time::Instant::now();
    let raw = read_bytes(&tiny_pe(false, 1024, &accel));
    assert_eq!(raw.accels.len(), 1);
    assert!(began.elapsed().as_secs() < 2);
}
