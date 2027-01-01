//! Второй экземпляр. Замок на файле держит система: он снимается сам, даже если Альфред упал,
//! поэтому «забытого» замка после падения не бывает.

use std::fs::{File, OpenOptions, TryLockError};
use std::path::Path;
use std::time::{Duration, Instant};

/// Код выхода второго экземпляра: сторож его падением не считает.
pub(crate) const ALREADY_RUNNING: u8 = 3;

/// Система снимает замок упавшего не мгновенно: сразу после подъёма ждём.
const RELEASE: Duration = Duration::from_secs(3);
const STEP: Duration = Duration::from_millis(100);

/// Что вышло с замком.
pub(crate) enum Claim {
    /// Мы одни. Замок живёт, пока жив файл.
    Mine(#[allow(dead_code)] File),
    /// Такой Альфред уже работает.
    Taken,
    /// Замок не проверился (нет папки, диск полон): работать это не мешает.
    Unknown,
}

/// Занять место экземпляра `name` в папке данных.
pub(crate) fn claim(data: &Path, name: &str) -> Claim {
    claim_within(data, name, RELEASE)
}

fn claim_within(data: &Path, name: &str, wait: Duration) -> Claim {
    let path = data.join(format!("{name}.lock"));
    let opened = std::fs::create_dir_all(data).and_then(|()| {
        OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path)
    });
    let Ok(file) = opened else {
        return Claim::Unknown;
    };
    let until = Instant::now() + wait;
    loop {
        match file.try_lock() {
            Ok(()) => return Claim::Mine(file),
            Err(TryLockError::WouldBlock) if Instant::now() < until => std::thread::sleep(STEP),
            Err(TryLockError::WouldBlock) => return Claim::Taken,
            Err(TryLockError::Error(_)) => return Claim::Unknown,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_second_one_is_told_and_the_place_is_free_after_the_first() {
        let dir = std::env::temp_dir().join(format!("alf-inst-{}", std::process::id()));
        let first = claim_within(&dir, "voice", Duration::ZERO);
        assert!(matches!(first, Claim::Mine(_)));
        assert!(matches!(
            claim_within(&dir, "voice", Duration::ZERO),
            Claim::Taken
        ));
        drop(first);
        assert!(matches!(
            claim_within(&dir, "voice", Duration::ZERO),
            Claim::Mine(_)
        ));
        let _ = std::fs::remove_dir_all(dir);
    }
}
