//! Общий движок потоковых HTTP-провайдеров: запрос в фоновом потоке, SSE → `BrainEvent`.

use std::io::{ErrorKind as IoKind, Read, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use alfred_claude::{BrainEvent, ErrorKind, TurnStats};

use crate::error::ModelError;
use crate::http::{Conn, ResponseParser, Url, build_post};
use crate::sse::{SseEvent, SseParser};

/// Шаг чтения сокета: так часто проверяется отмена.
const READ_STEP: Duration = Duration::from_millis(250);

/// Переводчик SSE-событий конкретного API в события мозга.
pub(crate) trait Decoder: Send + 'static {
    /// Одно событие SSE; результат дописывается в `out`. После `Done` ввод игнорируется.
    fn event(&mut self, ev: &SseEvent, out: &mut Vec<BrainEvent>);
    /// Поток оборвался без завершающего события: дать итог или ошибку.
    fn eof(&mut self, out: &mut Vec<BrainEvent>);
}

/// Готовый HTTP-вызов.
pub(crate) struct HttpCall {
    pub(crate) url: Url,
    pub(crate) path: &'static str,
    pub(crate) headers: Vec<(String, String)>,
    pub(crate) body: String,
}

/// Итоговая ошибка хода как событие `Done`.
pub(crate) fn error_done(kind: ErrorKind) -> BrainEvent {
    BrainEvent::Done(TurnStats {
        is_error: true,
        error_kind: Some(kind),
        ..TurnStats::default()
    })
}

/// Вид ошибки по коду HTTP.
pub(crate) fn kind_for_status(code: u16) -> ErrorKind {
    match code {
        429 => ErrorKind::RateLimited,
        401 | 403 => ErrorKind::Auth,
        500 | 502 | 503 | 504 | 529 => ErrorKind::Overloaded,
        _ => ErrorKind::Other,
    }
}

/// Канал уже снятого хода: одно `Closed`, чтобы ждущий конца не ждал зря.
pub(crate) fn closed() -> Receiver<BrainEvent> {
    let (tx, rx) = mpsc::channel();
    let _ = tx.send(BrainEvent::Closed);
    rx
}

/// Один ход HTTP-провайдера: канал событий и флаг отмены.
#[derive(Default)]
pub(crate) struct SseHandle {
    rx: Option<Receiver<BrainEvent>>,
    cancel: Option<Arc<AtomicBool>>,
}

impl SseHandle {
    /// Запускает ход; предыдущий отменяется.
    pub(crate) fn launch<D: Decoder>(
        &mut self,
        call: HttpCall,
        decoder: D,
    ) -> Result<(), ModelError> {
        self.cancel();
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&cancel);
        thread::Builder::new()
            .name("model-http".into())
            .spawn(move || run(&call, decoder, &tx, &flag))?;
        self.rx = Some(rx);
        self.cancel = Some(cancel);
        Ok(())
    }

    pub(crate) fn next(&mut self, timeout: Duration) -> Option<BrainEvent> {
        let rx = self.rx.as_ref()?;
        match rx.recv_timeout(timeout) {
            Ok(BrainEvent::Closed) | Err(RecvTimeoutError::Disconnected) => {
                self.rx = None;
                Some(BrainEvent::Closed)
            }
            Ok(ev) => Some(ev),
            Err(RecvTimeoutError::Timeout) => None,
        }
    }

    /// Прервать ход. Ответа сервера ждать нечего: следующим событием сразу идёт `Closed`.
    pub(crate) fn interrupt(&mut self) {
        let running = self.rx.is_some();
        self.cancel();
        if running {
            self.rx = Some(closed());
        }
    }

    fn cancel(&mut self) {
        if let Some(c) = self.cancel.take() {
            c.store(true, Ordering::Relaxed);
        }
        self.rx = None;
    }
}

impl Drop for SseHandle {
    fn drop(&mut self) {
        self.cancel();
    }
}

fn run<D: Decoder>(call: &HttpCall, mut decoder: D, tx: &Sender<BrainEvent>, cancel: &AtomicBool) {
    let started = Instant::now();
    let send = |ev: BrainEvent| -> bool {
        let ev = match ev {
            BrainEvent::Done(mut s) => {
                s.duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
                s.num_turns = 1;
                BrainEvent::Done(s)
            }
            other => other,
        };
        tx.send(ev).is_ok()
    };
    let Ok(mut conn) = Conn::connect(&call.url, READ_STEP) else {
        send(error_done(ErrorKind::Other));
        return;
    };
    let req = build_post(
        &call.url,
        call.path,
        "text/event-stream",
        &call.headers,
        &call.body,
    );
    if conn.write_all(&req).and_then(|()| conn.flush()).is_err() {
        send(error_done(ErrorKind::Other));
        return;
    }
    let mut http = ResponseParser::new();
    let mut sse = SseParser::new();
    let (mut buf, mut body, mut events, mut out) =
        ([0u8; 4096], Vec::new(), Vec::new(), Vec::new());
    loop {
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        let n = match conn.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e)
                if matches!(
                    e.kind(),
                    IoKind::WouldBlock | IoKind::TimedOut | IoKind::Interrupted
                ) =>
            {
                continue;
            }
            Err(_) => break,
        };
        body.clear();
        if http.feed(&buf[..n], &mut body).is_err() {
            send(error_done(ErrorKind::Other));
            return;
        }
        if let Some(code) = http.status().filter(|c| *c >= 300) {
            send(error_done(kind_for_status(code)));
            return;
        }
        events.clear();
        sse.feed(&body, &mut events);
        for ev in &events {
            out.clear();
            decoder.event(ev, &mut out);
            for o in out.drain(..) {
                let done = matches!(o, BrainEvent::Done(_));
                if !send(o) || done {
                    return;
                }
            }
        }
        if http.is_end() {
            break;
        }
    }
    if cancel.load(Ordering::Relaxed) {
        return;
    }
    out.clear();
    decoder.eof(&mut out);
    for o in out {
        if !send(o) {
            return;
        }
    }
}

#[cfg(test)]
pub(crate) mod testserver {
    //! Поддельный локальный сервер для тестов HTTP-провайдеров.

    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    /// Запускает сервер на одно соединение. Возвращает адрес и канал с принятым запросом.
    /// `status_line` например `HTTP/1.1 200 OK`; `pieces` пишутся по очереди с паузами (chunked).
    pub(crate) fn serve(
        status_line: &'static str,
        pieces: Vec<Vec<u8>>,
    ) -> (String, mpsc::Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap_or_else(|_| unreachable!());
        let addr = listener.local_addr().unwrap_or_else(|_| unreachable!());
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            answer(&listener, status_line, pieces, &tx);
        });
        (format!("http://{addr}"), rx)
    }

    /// Сервер, который на каждый новый вопрос даёт следующий ответ чата.
    pub(crate) fn serve_each(replies: &[&str]) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap_or_else(|_| unreachable!());
        let addr = listener.local_addr().unwrap_or_else(|_| unreachable!());
        let replies: Vec<Vec<Vec<u8>>> = replies
            .iter()
            .map(|text| {
                let delta = serde_json::json!({"choices": [{"delta": {"content": text}}]});
                vec![
                    format!("data: {delta}\n\n").into_bytes(),
                    b"data: [DONE]\n\n".to_vec(),
                ]
            })
            .collect();
        thread::spawn(move || {
            let (tx, _rx) = mpsc::channel();
            for pieces in replies {
                answer(&listener, "HTTP/1.1 200 OK", pieces, &tx);
            }
        });
        format!("http://{addr}")
    }

    fn answer(
        listener: &TcpListener,
        status_line: &str,
        pieces: Vec<Vec<u8>>,
        tx: &mpsc::Sender<String>,
    ) {
        let Ok((mut s, _)) = listener.accept() else {
            return;
        };
        let mut req = Vec::new();
        let mut buf = [0u8; 2048];
        loop {
            let Ok(n) = s.read(&mut buf) else { return };
            if n == 0 {
                break;
            }
            req.extend_from_slice(&buf[..n]);
            let text = String::from_utf8_lossy(&req).into_owned();
            if let Some((head, body)) = text.split_once("\r\n\r\n") {
                let len = head
                    .lines()
                    .find_map(|l| l.strip_prefix("Content-Length: "))
                    .and_then(|v| v.trim().parse::<usize>().ok())
                    .unwrap_or(0);
                if body.len() >= len {
                    break;
                }
            }
        }
        let _ = tx.send(String::from_utf8_lossy(&req).into_owned());
        let _ = s.write_all(
                format!("{status_line}\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n").as_bytes(),
            );
        for p in pieces {
            let _ = s.write_all(format!("{:x}\r\n", p.len()).as_bytes());
            let _ = s.write_all(&p);
            let _ = s.write_all(b"\r\n");
            let _ = s.flush();
            thread::sleep(Duration::from_millis(15));
        }
        let _ = s.write_all(b"0\r\n\r\n");
    }
}
