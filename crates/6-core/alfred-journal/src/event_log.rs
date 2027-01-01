//! Журнал событий хода: одна строка JSON на событие.

use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::path::Path;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use alfred_domain::{TurnEvent, TurnId};
use serde::Serialize;

#[derive(Serialize)]
struct Row<'a, E> {
    ms: u64,
    /// Источник запуска (`ALFRED_RUN`); у настоящих ходов поля нет.
    #[serde(skip_serializing_if = "Option::is_none")]
    run: Option<&'static str>,
    #[serde(flatten)]
    event: &'a E,
}

/// Сколько хозяин ждал ответа на фразу голосом: мс от конца речи под постоянными именами стадий.
/// Ни слова из неё здесь быть не может.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "event", rename = "voice")]
pub struct VoiceTimes {
    /// Ход, которым фраза кончилась.
    pub turn: TurnId,
    /// Взят ли ответ, который мозг начал раньше конца фразы.
    pub ahead: bool,
    /// Стадии.
    #[serde(flatten)]
    pub times: BTreeMap<&'static str, u64>,
}

/// Журнал событий. Пишет через буфер; сброс на диск при `Finished` и при уничтожении.
pub struct EventLog {
    out: BufWriter<File>,
    buf: Vec<u8>,
    /// Unix-время открытия в мс: отсчёт, к которому прибавляется монотонное время.
    base_ms: u64,
    start: Instant,
    last_ms: u64,
    errors: u64,
}

impl EventLog {
    /// Открыть (или создать) файл событий для дописывания.
    pub fn open(path: &Path) -> io::Result<Self> {
        let file = OpenOptions::new().create(true).append(true).open(path)?;
        let base_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
        Ok(Self {
            out: BufWriter::new(file),
            buf: Vec::with_capacity(256),
            base_ms,
            start: Instant::now(),
            last_ms: base_ms,
            errors: 0,
        })
    }

    /// Дописать событие. Ошибка диска только считается, процесс не падает.
    pub fn record(&mut self, event: &TurnEvent) {
        self.write(event, matches!(event, TurnEvent::Finished { .. }));
    }

    /// Дописать замеры фразы, сказанной голосом.
    pub fn record_voice(&mut self, times: &VoiceTimes) {
        self.write(times, false);
    }

    fn write(&mut self, event: &impl Serialize, flush: bool) {
        // Время монотонно: берём `Instant`, а не часы системы, которые могут прыгнуть назад.
        let elapsed = u64::try_from(self.start.elapsed().as_millis()).unwrap_or(u64::MAX);
        let ms = self.base_ms.saturating_add(elapsed).max(self.last_ms);
        self.last_ms = ms;
        self.buf.clear();
        let mut ok = serde_json::to_writer(
            &mut self.buf,
            &Row {
                ms,
                run: crate::line::run_tag(),
                event,
            },
        )
        .is_ok();
        self.buf.push(b'\n');
        ok = ok && self.out.write_all(&self.buf).is_ok();
        if flush {
            ok = ok && self.out.flush().is_ok();
        }
        if !ok {
            self.errors = self.errors.saturating_add(1);
        }
    }

    /// Записать все события ответа по порядку.
    pub fn record_all(&mut self, events: &[TurnEvent]) {
        for e in events {
            self.record(e);
        }
    }

    /// Сколько записей не удалось.
    pub const fn errors(&self) -> u64 {
        self.errors
    }
}

impl Drop for EventLog {
    fn drop(&mut self) {
        // Ошибку сброса при уничтожении некому показать: теряем только хвост буфера.
        let _ = self.out.flush();
    }
}
