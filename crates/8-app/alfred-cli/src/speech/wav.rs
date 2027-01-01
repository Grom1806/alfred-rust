//! Чтение WAV и приведение к PCM 16 бит, моно, 16 кГц.

use std::path::Path;

/// Самая длинная запись для замера: 30 с (длиннее — не команда).
const MAX_SECONDS: usize = 30;

/// Размер файла WAV, который мы согласны читать.
const MAX_WAV_BYTES: u64 = 64 * 1024 * 1024;

/// Прочитать WAV для замера в PCM 16 бит, моно, 16 кГц.
pub(crate) fn read_wav(path: &Path) -> Result<Vec<i16>, String> {
    let meta = std::fs::metadata(path).map_err(|e| e.kind().to_string())?;
    if meta.len() > MAX_WAV_BYTES {
        return Err("файл слишком большой".into());
    }
    let bytes = std::fs::read(path).map_err(|e| e.kind().to_string())?;
    let pcm = decode_wav(&bytes)?;
    if pcm.len() > MAX_SECONDS * 16_000 {
        return Err("запись длиннее 30 с".into());
    }
    Ok(pcm)
}

fn le16(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*b.get(at)?, *b.get(at + 1)?]))
}

fn le32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes([
        *b.get(at)?,
        *b.get(at + 1)?,
        *b.get(at + 2)?,
        *b.get(at + 3)?,
    ]))
}

/// Звук файла WAV в PCM 16 бит, моно, 16 кГц.
pub(crate) fn decode_wav(b: &[u8]) -> Result<Vec<i16>, String> {
    if b.get(..4) != Some(b"RIFF") || b.get(8..12) != Some(b"WAVE") {
        return Err("это не WAV".into());
    }
    let (mut fmt, mut data) = (None, None);
    let mut at = 12;
    while let (Some(id), Some(len)) = (b.get(at..at + 4), le32(b, at + 4)) {
        let body = at + 8;
        let end = body.saturating_add(len as usize).min(b.len());
        match id {
            b"fmt " => fmt = b.get(body..end),
            b"data" => {
                data = b.get(body..end);
                break;
            }
            _ => {}
        }
        // Куски выровнены по два байта.
        at = end.saturating_add(len as usize & 1);
    }
    let (fmt, data) = fmt.zip(data).ok_or("нет блоков fmt и data")?;
    let (tag, channels, rate, bits) = (
        le16(fmt, 0).ok_or("fmt")?,
        usize::from(le16(fmt, 2).ok_or("fmt")?),
        le32(fmt, 4).ok_or("fmt")? as usize,
        le16(fmt, 14).ok_or("fmt")?,
    );
    // 1 — PCM, 0xFFFE — расширенный заголовок с тем же PCM.
    if !(tag == 1 || tag == 0xFFFE) || bits != 16 {
        return Err("нужен WAV PCM 16 бит".into());
    }
    if !(1..=2).contains(&channels) || !(8000..=192_000).contains(&rate) {
        return Err("нужен моно или стерео, 8-192 кГц".into());
    }
    let mono: Vec<i16> = data
        .chunks_exact(2 * channels)
        .map(|f| {
            let sum: i32 = (0..channels)
                .map(|c| i32::from(i16::from_le_bytes([f[2 * c], f[2 * c + 1]])))
                .sum();
            // Среднее по каналам влезает в i16.
            i16::try_from(sum / i32::try_from(channels).unwrap_or(1)).unwrap_or(0)
        })
        .collect();
    Ok(resample(&mono, rate))
}

/// Привести к 16 кГц: вниз средним по окну, вверх линейно (целыми числами), 16 кГц как есть.
fn resample(input: &[i16], rate: usize) -> Vec<i16> {
    if rate == 16_000 || input.is_empty() {
        return input.to_vec();
    }
    let last = input.len() - 1;
    (0..input.len() * 16_000 / rate)
        .map(|i| {
            let from = (i * rate / 16_000).min(last);
            if rate > 16_000 {
                let to = (((i + 1) * rate) / 16_000).clamp(from + 1, input.len());
                let window = &input[from..to];
                let sum: i64 = window.iter().map(|v| i64::from(*v)).sum();
                i16::try_from(sum / i64::try_from(window.len()).unwrap_or(1)).unwrap_or(0)
            } else {
                let (s0, s1) = (
                    i64::from(input[from]),
                    i64::from(input[(from + 1).min(last)]),
                );
                // Доля шага в шестнадцатитысячных.
                let frac = i64::try_from(i * rate % 16_000).unwrap_or(0);
                i16::try_from(s0 + (s1 - s0) * frac / 16_000).unwrap_or(0)
            }
        })
        .collect()
}
