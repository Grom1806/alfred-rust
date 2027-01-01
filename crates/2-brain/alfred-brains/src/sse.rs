//! Разбор Server-Sent Events: байты приходят кусками как угодно, строки могут рваться посередине.

/// Одно событие SSE.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SseEvent {
    /// Поле `event:` (если было).
    pub event: Option<String>,
    /// Поле `data:`; несколько строк склеены через `\n`.
    pub data: String,
}

/// Инкрементальный разборщик SSE.
#[derive(Debug, Default)]
pub struct SseParser {
    line: Vec<u8>,
    event: Option<String>,
    data: String,
    has_data: bool,
    /// Предыдущий кусок кончился на `\r`: следующий `\n` в нём уже учтён.
    skip_lf: bool,
}

/// Предел строки: сломанный сервер не должен раздувать память.
const MAX_LINE: usize = 1 << 20;

impl SseParser {
    /// Новый разборщик.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Принимает очередной кусок байт; готовые события дописываются в `out`.
    pub fn feed(&mut self, bytes: &[u8], out: &mut Vec<SseEvent>) {
        for &b in bytes {
            if self.skip_lf {
                self.skip_lf = false;
                if b == b'\n' {
                    continue;
                }
            }
            match b {
                b'\n' => self.end_line(out),
                b'\r' => {
                    self.skip_lf = true;
                    self.end_line(out);
                }
                _ if self.line.len() < MAX_LINE => self.line.push(b),
                _ => {}
            }
        }
    }

    fn end_line(&mut self, out: &mut Vec<SseEvent>) {
        if self.line.is_empty() {
            if self.has_data {
                out.push(SseEvent {
                    event: self.event.take(),
                    data: std::mem::take(&mut self.data),
                });
            }
            self.event = None;
            self.has_data = false;
            return;
        }
        let line = String::from_utf8_lossy(&self.line).into_owned();
        self.line.clear();
        if line.starts_with(':') {
            return;
        }
        let (field, value) = line.split_once(':').unwrap_or((&line, ""));
        let value = value.strip_prefix(' ').unwrap_or(value);
        match field {
            "data" => {
                if self.has_data {
                    self.data.push('\n');
                }
                self.data.push_str(value);
                self.has_data = true;
            }
            "event" => self.event = Some(value.to_owned()),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(chunks: &[&[u8]]) -> Vec<SseEvent> {
        let mut p = SseParser::new();
        let mut out = Vec::new();
        for c in chunks {
            p.feed(c, &mut out);
        }
        out
    }

    #[test]
    fn splits_mid_line_and_mid_field() {
        let ev = run(&[
            b"da",
            b"ta: {\"a\":",
            b"1}\n",
            b"\nevent: x\nda",
            b"ta: 2\n\n",
        ]);
        assert_eq!(ev.len(), 2);
        assert_eq!(ev[0].data, "{\"a\":1}");
        assert_eq!(ev[1].event.as_deref(), Some("x"));
        assert_eq!(ev[1].data, "2");
    }

    #[test]
    fn done_marker_and_crlf_split_between_chunks() {
        let ev = run(&[b"data: hi\r", b"\n\r", b"\ndata: [DONE]\r\n\r\n"]);
        assert_eq!(ev.len(), 2);
        assert_eq!(ev[0].data, "hi");
        assert_eq!(ev[1].data, "[DONE]");
    }

    #[test]
    fn multiline_data_comments_and_unknown_fields() {
        let ev = run(&[b": ping\nid: 7\ndata: a\ndata: b\n\n\n\n"]);
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0].data, "a\nb");
    }

    #[test]
    fn event_without_data_is_dropped() {
        assert_eq!(run(&[b"event: ping\n\n"]), Vec::new());
    }
}
