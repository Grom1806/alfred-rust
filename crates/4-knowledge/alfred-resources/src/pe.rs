//! Свой безопасный обход ресурсов PE: каждое чтение через `get()`, без указателей и unsafe.

use std::collections::BTreeSet;

/// Пределы на один файл: чужой файл может быть враждебным.
pub(crate) const MAX_RESOURCES: usize = 512;
/// Просмотренных записей каталога на файл.
pub(crate) const MAX_STEPS: usize = 10_000;
pub(crate) const MAX_BYTES: usize = 8 * 1024 * 1024;

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    let v = b.get(at..at.checked_add(2)?)?;
    Some(u16::from_le_bytes([v[0], v[1]]))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    let v = b.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes([v[0], v[1], v[2], v[3]]))
}

/// Адрес в памяти (RVA) в смещение файла через таблицу секций.
fn rva_to_offset(b: &[u8], sections: usize, count: usize, rva: u32) -> Option<usize> {
    for i in 0..count {
        let s = sections.checked_add(i.checked_mul(40)?)?;
        let virt = u32_at(b, s + 12)?;
        let vsize = u32_at(b, s + 8)?.max(u32_at(b, s + 16)?);
        let raw = u32_at(b, s + 20)?;
        if rva >= virt && rva - virt < vsize {
            return usize::try_from(raw.checked_add(rva - virt)?).ok();
        }
    }
    None
}

/// Данные всех ресурсов заданного типа. Одни и те же данные берутся один раз.
/// Всё, что не сходится, молча пропускается.
#[must_use]
pub(crate) fn resources_of(b: &[u8], kind: u32) -> Vec<&[u8]> {
    walk(b, kind).unwrap_or_default()
}

fn walk(b: &[u8], kind: u32) -> Option<Vec<&[u8]>> {
    if b.get(..2)? != b"MZ" {
        return None;
    }
    let pe = usize::try_from(u32_at(b, 0x3C)?).ok()?;
    if b.get(pe..pe.checked_add(4)?)? != b"PE\0\0" {
        return None;
    }
    let count = usize::from(u16_at(b, pe + 6)?);
    // Загрузчик Windows принимает не больше 96 секций.
    if count > 96 {
        return None;
    }
    let opt_size = usize::from(u16_at(b, pe + 20)?);
    let opt = pe + 24;
    let dirs = match u16_at(b, opt)? {
        0x10B => opt + 96,
        0x20B => opt + 112,
        _ => return None,
    };
    if opt_size < dirs - opt + 24 {
        return None;
    }
    let res_rva = u32_at(b, dirs + 16)?;
    if res_rva == 0 {
        return Some(Vec::new());
    }
    let sections = opt + opt_size;
    let base = rva_to_offset(b, sections, count, res_rva)?;
    let rva_of = |off: u32| rva_to_offset(b, sections, count, off);

    // Каталог: 16 байт заголовка, затем записи по 8 байт (имя, смещение).
    let entries = |dir: usize| -> Option<Vec<(u32, u32)>> {
        let n = usize::from(u16_at(b, dir + 12)?) + usize::from(u16_at(b, dir + 14)?);
        (0..n.min(1024))
            .map(|i| {
                let e = dir.checked_add(16 + i * 8)?;
                Some((u32_at(b, e)?, u32_at(b, e + 4)?))
            })
            .collect()
    };
    let sub = |off: u32| base.checked_add(usize::try_from(off & 0x7FFF_FFFF).ok()?);

    let mut seen: BTreeSet<usize> = BTreeSet::new();
    let mut dirs_done: BTreeSet<usize> = BTreeSet::new();
    let mut steps = 0_usize;
    let mut out = Vec::new();
    let mut total = 0_usize;
    for (id, to) in entries(base)? {
        if id != kind || to & 0x8000_0000 == 0 {
            continue;
        }
        let Some(d2) = sub(to).filter(|d| dirs_done.insert(*d)) else {
            continue;
        };
        for (_, to2) in entries(d2).unwrap_or_default() {
            steps += 1;
            if to2 & 0x8000_0000 == 0 || steps > MAX_STEPS {
                continue;
            }
            let Some(d3) = sub(to2).filter(|d| dirs_done.insert(*d)) else {
                continue;
            };
            for (_, to3) in entries(d3).unwrap_or_default() {
                steps += 1;
                if steps > MAX_STEPS {
                    break;
                }
                let Some(data) = sub(to3).filter(|_| to3 & 0x8000_0000 == 0) else {
                    continue;
                };
                let (Some(rva), Some(size)) = (u32_at(b, data), u32_at(b, data + 4)) else {
                    continue;
                };
                let Some(start) = rva_of(rva) else { continue };
                let Some(end) = start.checked_add(usize::try_from(size).ok()?) else {
                    continue;
                };
                let Some(bytes) = b.get(start..end) else {
                    continue;
                };
                if !seen.insert(start) {
                    continue;
                }
                total = total.saturating_add(bytes.len());
                if out.len() >= MAX_RESOURCES || total > MAX_BYTES {
                    return Some(out);
                }
                out.push(bytes);
            }
        }
    }
    Some(out)
}
