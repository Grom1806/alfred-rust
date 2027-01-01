//! Записанный показ: те же строки, что присылает Альфред, только без него.

use std::fmt::Write;
use std::io::{Cursor, Read, Result};
use std::time::Duration;

use serde_json::json;

/// Секунд на знак речи и на строку картины: с запасом, чтобы показ не оборвался на полуслове.
const PER_LETTER: f32 = 0.09;
const PER_LINE: f32 = 0.4;
/// Столько готовая картина ещё стоит.
const STANDS: f32 = 12.0;

/// Показ из файла, прочитанный как ввод Альфреда. Ввод кончается, когда всё сказано и показано.
#[derive(Debug)]
pub struct Reel {
    lines: Cursor<Vec<u8>>,
    lasts: Option<Duration>,
}

impl Reel {
    /// `show`: показ построчно, см. [`crate::script`].
    pub fn new(show: &str) -> Self {
        let mut lines = json!({"state": "say", "show": true}).to_string();
        let mut lasts = STANDS;
        for line in show.lines().filter(|line| !line.trim().is_empty()) {
            // Запись в строку не отказывает.
            let _ = write!(lines, "\n{}", json!({ "draw": line }));
            lasts += match line.strip_prefix("say ") {
                Some(text) => text.chars().count() as f32 * PER_LETTER,
                None => PER_LINE,
            };
        }
        let _ = writeln!(lines, "\n{}", json!({"draw": "end"}));
        Self {
            lines: Cursor::new(lines.into_bytes()),
            lasts: Some(Duration::from_secs_f32(lasts)),
        }
    }
}

impl Read for Reel {
    fn read(&mut self, into: &mut [u8]) -> Result<usize> {
        let got = self.lines.read(into)?;
        // Читает его отдельный поток, поэтому ждать конца показа можно прямо здесь.
        if got == 0
            && let Some(lasts) = self.lasts.take()
        {
            std::thread::sleep(lasts);
        }
        Ok(got)
    }
}
