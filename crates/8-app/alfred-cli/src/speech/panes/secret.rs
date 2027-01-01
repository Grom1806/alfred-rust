//! То, что видит только хозяин: код входа и его данные. Лежит это в одном буфере, и буфер после
//! себя затирается.

use std::io::{self, Write};
use std::{fmt, hint, mem, str};

/// Скрытая запись. `Debug` её не печатает, а память под ней затирается, и та, из которой она
/// выросла, тоже. Копии у неё нет: лишняя пережила бы саму запись.
#[derive(Default, PartialEq, Eq)]
pub(crate) struct Secret(Vec<u8>);

impl Secret {
    pub(crate) fn new(text: &str) -> Self {
        Self(text.as_bytes().to_vec())
    }

    /// Прочитать, чтобы отдать в хранилище хозяина.
    pub(crate) fn text(&self) -> &str {
        str::from_utf8(&self.0).unwrap_or_default()
    }

    pub(super) fn bytes(&self) -> &[u8] {
        &self.0
    }
}

impl From<String> for Secret {
    fn from(text: String) -> Self {
        Self(text.into_bytes())
    }
}

impl Write for Secret {
    fn write(&mut self, more: &[u8]) -> io::Result<usize> {
        let len = self.0.len() + more.len();
        if len > self.0.capacity() {
            // Сам вектор при росте бросил бы прежнюю память как есть.
            let mut room = Vec::with_capacity(len.next_power_of_two().max(256));
            room.extend_from_slice(&self.0);
            wipe(&mut mem::replace(&mut self.0, room));
        }
        self.0.extend_from_slice(more);
        Ok(more.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        wipe(&mut self.0);
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("•••")
    }
}

/// Затереть. `black_box` не даёт компилятору выбросить запись в память, которую больше не читают.
pub(super) fn wipe(bytes: &mut [u8]) {
    bytes.fill(0);
    hint::black_box(bytes);
}
