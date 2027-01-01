//! Тесты на поддельном сервере, повторяющем подтверждённый протокол gigastt.

use std::net::{SocketAddr, TcpListener};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use tungstenite_plain::{Message, accept};

use super::*;

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Normal,
    /// Оборвать соединение после первого кадра звука.
    DropAfterFirst,
    /// Не слать финал на `stop`.
    NoFinal,
}

#[derive(Default)]
struct Log {
    configs: Vec<String>,
    frames: Vec<Vec<u8>>,
    stops: usize,
    conns: usize,
}

fn fake(mode: Mode) -> (SocketAddr, Arc<Mutex<Log>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let log = Arc::new(Mutex::new(Log::default()));
    let l = Arc::clone(&log);
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let log = Arc::clone(&l);
            log.lock().unwrap().conns += 1;
            thread::spawn(move || {
                let Ok(mut ws) = accept(stream) else { return };
                ws.send(Message::text(
                    r#"{"type":"ready","model":"m","sample_rate":48000,"version":"1.3"}"#,
                ))
                .unwrap();
                let mut n = 0;
                while let Ok(msg) = ws.read() {
                    match msg {
                        Message::Text(t) if t.as_str().contains("configure") => {
                            log.lock().unwrap().configs.push(t.as_str().to_owned());
                        }
                        Message::Text(t) if t.as_str().contains("stop") => {
                            log.lock().unwrap().stops += 1;
                            if mode != Mode::NoFinal {
                                let fin = format!(
                                    r#"{{"type":"final","text":"итог {n}","committed":"","tentative":"","timestamp":1.0}}"#
                                );
                                ws.send(Message::text(fin)).unwrap();
                            }
                            if mode != Mode::NoFinal {
                                let _ = ws.close(None);
                                let _ = ws.flush();
                            }
                        }
                        Message::Binary(b) => {
                            log.lock().unwrap().frames.push(b.to_vec());
                            n += 1;
                            if mode == Mode::DropAfterFirst {
                                return;
                            }
                            let p = format!(
                                r#"{{"type":"partial","text":"слово \u0441 {n}","committed":"","tentative":"x","timestamp":1.0}}"#
                            );
                            ws.send(Message::text(p)).unwrap();
                        }
                        _ => {}
                    }
                }
            });
        }
    });
    (addr, log)
}

fn wait_partial(r: &mut GigasttRecognizer, want: &str) {
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(2) {
        if r.partial() == Some(want) {
            return;
        }
        thread::sleep(Duration::from_millis(2));
    }
    panic!("partial не стал {want:?}, сейчас {:?}", r.partial());
}

fn rec(addr: SocketAddr) -> GigasttRecognizer {
    GigasttRecognizer::connect(GigasttConfig::new(addr)).unwrap()
}

#[test]
fn configures_16k_and_sends_pcm_le_frames() {
    let (addr, log) = fake(Mode::Normal);
    let mut r = rec(addr);
    r.accept(&[1, -2, 0x0102]).unwrap();
    wait_partial(&mut r, "слово с 1");
    let log = log.lock().unwrap();
    assert!(log.configs[0].contains(r#""sample_rate":16000"#));
    assert_eq!(log.frames, vec![vec![1, 0, 0xFE, 0xFF, 0x02, 0x01]]);
}

/// Длинная фраза, начатая заново, подаётся вся сразу, а сообщение больше полумегабайта сервер не берёт.
#[test]
fn a_long_phrase_goes_in_parts_the_server_takes() {
    let (addr, log) = fake(Mode::Normal);
    let mut r = rec(addr);
    let said: Vec<i16> = (0..16_000 * 18).map(|n| (n % 251) as i16).collect();
    r.accept(&said).unwrap();
    assert!(r.finalize().unwrap().is_some());
    let log = log.lock().unwrap();
    assert!(log.frames.iter().all(|part| part.len() < 512 * 1024));
    let whole: Vec<u8> = said.iter().flat_map(|s| s.to_le_bytes()).collect();
    assert_eq!(log.frames.concat(), whole);
}

#[test]
fn partial_updates_are_surfaced() {
    let (addr, _) = fake(Mode::Normal);
    let mut r = rec(addr);
    assert_eq!(r.partial(), None);
    r.accept(&[0; 320]).unwrap();
    wait_partial(&mut r, "слово с 1");
    r.accept(&[0; 320]).unwrap();
    wait_partial(&mut r, "слово с 2");
}

#[test]
fn finalize_returns_final_and_next_phrase_reconnects() {
    let (addr, log) = fake(Mode::Normal);
    let mut r = rec(addr);
    r.accept(&[5; 160]).unwrap();
    assert_eq!(r.finalize().unwrap().as_deref(), Some("итог 1"));
    assert_eq!(r.partial(), None);
    // Новая фраза: свежее соединение, счёт кадров с нуля.
    r.accept(&[5; 160]).unwrap();
    assert_eq!(r.finalize().unwrap().as_deref(), Some("итог 1"));
    let log = log.lock().unwrap();
    assert_eq!(log.stops, 2);
    assert_eq!(
        log.conns, 2,
        "прогретое соединение ушло на 1-ю фразу, для 2-й открыто новое"
    );
}

/// Дочитать фразу раньше её конца: `stop` уходит один раз, и финал виден сразу.
#[test]
fn a_phrase_read_up_in_a_pause_is_not_stopped_twice() {
    let (addr, log) = fake(Mode::Normal);
    let mut r = rec(addr);
    assert_eq!(r.read_up(), None, "читать ещё нечего");
    r.accept(&[5; 160]).unwrap();
    let t = Instant::now();
    while r.read_up() != Some(true) {
        assert!(t.elapsed() < Duration::from_secs(2), "финала нет");
        thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(r.partial(), Some("итог 1"));
    assert_eq!(r.finalize().unwrap().as_deref(), Some("итог 1"));
    assert_eq!(log.lock().unwrap().stops, 1);
    // Следующая фраза начинается с чистого листа.
    r.accept(&[5; 160]).unwrap();
    assert_eq!(r.finalize().unwrap().as_deref(), Some("итог 1"));
    assert_eq!(log.lock().unwrap().stops, 2);
}

#[test]
fn finalize_without_audio_is_none() {
    let (addr, log) = fake(Mode::Normal);
    let mut r = rec(addr);
    assert_eq!(r.finalize().unwrap(), None);
    assert_eq!(log.lock().unwrap().stops, 0);
}

#[test]
fn reset_drops_phrase_and_starts_fresh() {
    let (addr, log) = fake(Mode::Normal);
    let mut r = rec(addr);
    r.accept(&[1; 160]).unwrap();
    wait_partial(&mut r, "слово с 1");
    r.reset();
    assert_eq!(r.partial(), None);
    r.accept(&[1; 160]).unwrap();
    wait_partial(&mut r, "слово с 1");
    assert_eq!(log.lock().unwrap().conns, 2);
}

#[test]
fn missing_final_falls_back_to_last_partial() {
    let (addr, _) = fake(Mode::NoFinal);
    let mut cfg = GigasttConfig::new(addr);
    cfg.final_timeout = Duration::from_millis(100);
    let mut r = GigasttRecognizer::connect(cfg).unwrap();
    r.accept(&[1; 160]).unwrap();
    wait_partial(&mut r, "слово с 1");
    assert_eq!(r.finalize().unwrap().as_deref(), Some("слово с 1"));
}

#[test]
fn server_gone_is_error_not_panic() {
    let (addr, _) = fake(Mode::DropAfterFirst);
    let mut r = rec(addr);
    r.accept(&[1; 160]).unwrap();
    let t = Instant::now();
    let err = loop {
        match r.accept(&[1; 160]) {
            Err(e) => break e,
            Ok(()) => assert!(t.elapsed() < Duration::from_secs(2), "обрыв не замечен"),
        }
        thread::sleep(Duration::from_millis(5));
    };
    assert!(matches!(err, EarError::Backend(_)));
    assert!(r.accept(&[1; 160]).is_err());
    assert!(r.finalize().is_err());
    // После финала с ошибкой состояние чистое: можно соединиться заново.
    assert!(r.accept(&[1; 160]).is_ok());
}

#[test]
fn nothing_listening_is_error() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    drop(l);
    assert!(GigasttRecognizer::connect(GigasttConfig::new(addr)).is_err());
}

/// Вторая копия распознавателя стоила ≈230 МБ и ничего не делала. Потоки заданы явно: иначе
/// единственная копия займёт все ядра.
#[test]
fn server_keeps_one_copy_and_leaves_half_the_cores() {
    let args = serve_args("models".into(), None, GigaVersion::V3);
    let after = |flag: &str| {
        let at = args.iter().position(|a| a == flag).unwrap();
        args[at + 1].to_str().unwrap().to_owned()
    };
    assert_eq!(after("--pool-size"), "1");
    let cores = thread::available_parallelism().unwrap().get();
    assert_eq!(
        after("--encoder-intra-threads"),
        (cores / 2).max(1).to_string()
    );
}

#[cfg(unix)]
fn http_ready_server(status: &'static str) -> SocketAddr {
    use std::io::{Read, Write};
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    thread::spawn(move || {
        for mut s in l.incoming().flatten() {
            let mut buf = [0u8; 64];
            let _ = s.read(&mut buf);
            let _ = s.write_all(format!("HTTP/1.1 {status}\r\n\r\n").as_bytes());
        }
    });
    addr
}

#[cfg(unix)]
#[test]
fn server_spawns_waits_ready_and_kills_on_drop() {
    let addr = http_ready_server("200 OK");
    let mut cfg = GigasttServerConfig::new("sleep", addr);
    cfg.args = vec!["30".into()];
    let server = GigasttServer::spawn(&cfg).unwrap();
    let proc = format!("/proc/{}", server.pid());
    assert!(std::path::Path::new(&proc).exists());
    drop(server);
    assert!(!std::path::Path::new(&proc).exists());
}

#[cfg(unix)]
#[test]
fn server_not_ready_times_out() {
    let addr = http_ready_server("503 Service Unavailable");
    let mut cfg = GigasttServerConfig::new("sleep", addr);
    cfg.args = vec!["30".into()];
    cfg.ready_timeout = Duration::from_millis(200);
    assert_eq!(GigasttServer::spawn(&cfg).unwrap_err(), EarError::NotReady);
}

#[cfg(unix)]
#[test]
fn server_exiting_early_and_missing_exe_are_errors() {
    let addr: SocketAddr = "127.0.0.1:9".parse().unwrap();
    let mut cfg = GigasttServerConfig::new("true", addr);
    cfg.args = Vec::new();
    assert!(matches!(
        GigasttServer::spawn(&cfg),
        Err(EarError::Backend(_))
    ));
    let cfg = GigasttServerConfig::new("/нет/такого/gigastt", addr);
    assert!(matches!(
        GigasttServer::spawn(&cfg),
        Err(EarError::Backend(_))
    ));
}
