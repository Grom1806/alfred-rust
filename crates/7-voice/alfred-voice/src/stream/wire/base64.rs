//! Крошечный декодер base64 (стандартный алфавит, `=` необязателен).
//! Своя реализация вместо крейта: нужна одна функция, а зависимость весит больше.

/// Недопустимый символ или неполная группа.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Base64Error;

const fn table() -> [u8; 256] {
    let mut t = [255u8; 256];
    let mut i = 0u8;
    while i < 26 {
        t[(b'A' + i) as usize] = i;
        t[(b'a' + i) as usize] = i + 26;
        i += 1;
    }
    let mut d = 0u8;
    while d < 10 {
        t[(b'0' + d) as usize] = d + 52;
        d += 1;
    }
    t[b'+' as usize] = 62;
    t[b'/' as usize] = 63;
    t
}

static TABLE: [u8; 256] = table();

/// Дописывает декодированные байты в `out`. При ошибке `out` не меняется.
pub(super) fn decode_into(input: &str, out: &mut Vec<u8>) -> Result<(), Base64Error> {
    let data = input.trim_end_matches('=').as_bytes();
    if data.len() % 4 == 1 {
        return Err(Base64Error);
    }
    let start = out.len();
    out.reserve(data.len() / 4 * 3 + 2);
    let mut acc = 0u32;
    let mut bits = 0u32;
    for &c in data {
        let v = TABLE[usize::from(c)];
        if v == 255 {
            out.truncate(start);
            return Err(Base64Error);
        }
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            #[allow(clippy::cast_possible_truncation)]
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dec(s: &str) -> Result<Vec<u8>, Base64Error> {
        let mut v = Vec::new();
        decode_into(s, &mut v).map(|()| v)
    }

    #[test]
    fn rfc4648_vectors() {
        assert_eq!(dec("").unwrap(), b"");
        assert_eq!(dec("Zg==").unwrap(), b"f");
        assert_eq!(dec("Zm8=").unwrap(), b"fo");
        assert_eq!(dec("Zm9v").unwrap(), b"foo");
        assert_eq!(dec("Zm9vYg==").unwrap(), b"foob");
        assert_eq!(dec("Zm9vYmE=").unwrap(), b"fooba");
        assert_eq!(dec("Zm9vYmFy").unwrap(), b"foobar");
    }

    #[test]
    fn padding_optional_and_all_bytes() {
        assert_eq!(dec("Zg").unwrap(), b"f");
        assert_eq!(dec("AP+/").unwrap(), [0x00, 0xFF, 0xBF]);
    }

    #[test]
    fn rejects_garbage_and_keeps_output() {
        assert_eq!(dec("Zm9*"), Err(Base64Error));
        assert_eq!(dec("Z"), Err(Base64Error));
        let mut v = vec![1u8];
        assert!(decode_into("Zm9*", &mut v).is_err());
        assert_eq!(v, [1]);
    }
}
