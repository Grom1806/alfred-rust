//! Потоки-читатели: stdout превращается в события, stderr идёт в малое кольцо.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, PoisonError};

use crate::error::BrainError;
use crate::event::BrainEvent;
use crate::protocol::parse_line;
use crate::retold::Retold;

/// Сколько последних строк stderr хранится.
const RING_LINES: usize = 16;
/// Предел длины одной строки stderr, байт.
const LINE_CAP: usize = 512;

/// Ограниченное кольцо последних строк stderr.
#[derive(Default)]
pub(crate) struct StderrRing {
    lines: VecDeque<String>,
}

impl StderrRing {
    fn push(&mut self, s: String) {
        if self.lines.len() == RING_LINES {
            self.lines.pop_front();
        }
        self.lines.push_back(s);
    }

    pub(crate) fn snapshot(&self) -> Vec<String> {
        self.lines.iter().cloned().collect()
    }
}

/// Читает stdout построчно в переиспользуемый буфер и шлёт события.
pub(crate) fn pump_stdout<R: Read>(stdout: R, tx: &Sender<BrainEvent>) {
    let mut reader = BufReader::new(stdout);
    let mut line = String::new();
    let (mut events, mut news) = (Vec::new(), Vec::new());
    let mut retold = Retold::default();
    let mut line_no = 0u64;
    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        line_no += 1;
        events.clear();
        match parse_line(&line, line_no, &mut events) {
            Ok(()) => {
                for ev in events.drain(..) {
                    retold.pass(ev, &mut news);
                }
                for ev in news.drain(..) {
                    if tx.send(ev).is_err() {
                        return;
                    }
                }
            }
            Err(BrainError::Protocol { line_no }) => {
                if tx.send(BrainEvent::Malformed { line_no }).is_err() {
                    return;
                }
            }
            Err(_) => {}
        }
    }
    let _ = tx.send(BrainEvent::Closed);
}

/// Читает stderr в кольцо ограниченного размера.
pub(crate) fn pump_stderr<R: Read>(stderr: R, ring: &Mutex<StderrRing>) {
    let mut reader = BufReader::new(stderr);
    let mut buf = Vec::with_capacity(LINE_CAP);
    loop {
        buf.clear();
        match (&mut reader)
            .take(LINE_CAP as u64)
            .read_until(b'\n', &mut buf)
        {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let text = String::from_utf8_lossy(&buf).trim_end().to_owned();
        if !text.is_empty() {
            ring.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(text);
        }
    }
}

/// Общий дескриптор кольца.
pub(crate) type SharedRing = Arc<Mutex<StderrRing>>;
