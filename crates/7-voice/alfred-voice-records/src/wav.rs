//! WAV вручную: PCM 16 бит, моно, 16 кГц. Заголовок в 44 байта, зависимостей нет.

use std::io::{self, Write};

/// Длина заголовка.
pub const HEADER_LEN: usize = 44;
/// Отсчётов в секунде.
const RATE: u32 = 16_000;
/// Сколько отсчётов пишем за один `write_all` (буфер на стеке, без выделений).
const CHUNK: usize = 2048;

fn header(samples: usize) -> [u8; HEADER_LEN] {
    let data = u32::try_from(samples.saturating_mul(2)).unwrap_or(u32::MAX - 36);
    let mut h = [0_u8; HEADER_LEN];
    h[0..4].copy_from_slice(b"RIFF");
    h[4..8].copy_from_slice(&data.saturating_add(36).to_le_bytes());
    h[8..16].copy_from_slice(b"WAVEfmt ");
    h[16..20].copy_from_slice(&16_u32.to_le_bytes());
    h[20..22].copy_from_slice(&1_u16.to_le_bytes()); // PCM
    h[22..24].copy_from_slice(&1_u16.to_le_bytes()); // моно
    h[24..28].copy_from_slice(&RATE.to_le_bytes());
    h[28..32].copy_from_slice(&(RATE * 2).to_le_bytes()); // байт в секунду
    h[32..34].copy_from_slice(&2_u16.to_le_bytes()); // выравнивание
    h[34..36].copy_from_slice(&16_u16.to_le_bytes());
    h[36..40].copy_from_slice(b"data");
    h[40..44].copy_from_slice(&data.to_le_bytes());
    h
}

/// Записать WAV в приёмник потоком: целый WAV в памяти не собирается.
pub fn write_to<W: Write>(w: &mut W, pcm: &[i16]) -> io::Result<()> {
    w.write_all(&header(pcm.len()))?;
    let mut buf = [0_u8; CHUNK * 2];
    for part in pcm.chunks(CHUNK) {
        for (i, s) in part.iter().enumerate() {
            buf[i * 2..i * 2 + 2].copy_from_slice(&s.to_le_bytes());
        }
        w.write_all(&buf[..part.len() * 2])?;
    }
    Ok(())
}

/// WAV целиком в памяти (для проверок и мелких отрезков).
#[must_use]
pub fn encode(pcm: &[i16]) -> Vec<u8> {
    let mut v = Vec::with_capacity(HEADER_LEN + pcm.len() * 2);
    // Запись в `Vec` не падает.
    let _ = write_to(&mut v, pcm);
    v
}

/// Длительность звука в миллисекундах по числу отсчётов.
#[must_use]
pub fn duration_ms(samples: usize) -> u32 {
    u32::try_from(samples / 16).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_and_samples_are_exact() {
        let w = encode(&[1, -2, 300]);
        assert_eq!(w.len(), HEADER_LEN + 6);
        assert_eq!(&w[0..4], b"RIFF");
        assert_eq!(u32::from_le_bytes([w[4], w[5], w[6], w[7]]), 36 + 6);
        assert_eq!(&w[8..16], b"WAVEfmt ");
        assert_eq!(u32::from_le_bytes([w[24], w[25], w[26], w[27]]), 16_000);
        assert_eq!(u32::from_le_bytes([w[40], w[41], w[42], w[43]]), 6);
        assert_eq!(i16::from_le_bytes([w[46], w[47]]), -2);
    }

    #[test]
    fn long_audio_streams_across_chunks() {
        let pcm: Vec<i16> = (0..5000).map(|i| (i % 100) as i16).collect();
        let w = encode(&pcm);
        assert_eq!(w.len(), HEADER_LEN + 10_000);
        let last = &w[w.len() - 2..];
        assert_eq!(i16::from_le_bytes([last[0], last[1]]), (4999 % 100) as i16);
    }

    #[test]
    fn duration_is_in_milliseconds() {
        assert_eq!(duration_ms(16_000), 1000);
        assert_eq!(duration_ms(8_000), 500);
    }
}
