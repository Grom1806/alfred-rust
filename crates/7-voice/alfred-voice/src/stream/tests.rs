#![allow(clippy::expect_used)]

use std::net::{TcpListener, TcpStream};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tungstenite::{Message, accept_hdr};

use super::config::ELEVEN_MODEL;
use super::*;

struct Report {
    key: Option<String>,
    path: String,
    msgs: Vec<String>,
    closed_after_stop: Option<Instant>,
}

/// Локальный сервер: `frames` кадров после первого текста; если `hold`, ждёт обрыва.
fn server(hold: bool) -> (u16, thread::JoinHandle<Report>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let h = thread::spawn(move || {
        let (s, _) = l.accept().unwrap();
        let mut key = None;
        let mut path = String::new();
        let mut ws = accept_hdr(s, |req: &Request, resp: Response| {
            key = req
                .headers()
                .get("xi-api-key")
                .map(|v| v.to_str().unwrap().to_owned());
            path = req.uri().to_string();
            Ok(resp)
        })
        .unwrap();
        let mut msgs = Vec::new();
        let mut closed_after_stop = None;
        loop {
            match ws.read() {
                Ok(Message::Text(t)) => {
                    msgs.push(t.to_string());
                    if msgs.len() == 2 {
                        // 0x01 0x02 0x03 | 0x04 0x05 0x06
                        ws.send(Message::text(r#"{"audio":"AQID"}"#)).unwrap();
                        ws.send(Message::text(r#"{"audio":"BAUG","isFinal":null}"#))
                            .unwrap();
                    }
                    if t.as_str() == r#"{"text":""}"# {
                        ws.send(Message::text(r#"{"isFinal":true}"#)).unwrap();
                        break;
                    }
                }
                Ok(_) => {}
                Err(_) => {
                    closed_after_stop = Some(Instant::now());
                    break;
                }
            }
            if hold && msgs.len() > 100 {
                break;
            }
        }
        Report {
            key,
            path,
            msgs,
            closed_after_stop,
        }
    });
    (port, h)
}

fn at(port: u16, voice: VoiceConfig) -> VoiceConfig {
    VoiceConfig {
        base: format!("ws://127.0.0.1:{port}").into(),
        ..voice
    }
}

fn eleven(port: u16) -> VoiceConfig {
    at(port, VoiceConfig::eleven("voice1", Secret::new("test-key")))
}

fn speaker<S: AudioSink + 'static>(port: u16, sink: S) -> StreamTts<S> {
    StreamTts::new(vec![eleven(port)], Manner::default(), sink)
}

fn wait(mut f: impl FnMut() -> bool) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(5), "ожидание вышло");
        thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn full_turn_delivers_decoded_audio_in_order() {
    let (port, srv) = server(false);
    let sink = VecSink::default();
    let mut tts = speaker(port, sink.clone());
    tts.begin().unwrap();
    // Приёмник не знает, доиграл ли он: известно только, что идёт синтез.
    let sounding = tts.sound_probe().unwrap();
    assert_eq!(
        sounding(),
        None,
        "открытое молчащее соединение ещё не голос"
    );
    tts.speak_chunk("Привет.").unwrap();
    assert_eq!(sounding(), Some(true));
    tts.end().unwrap();
    wait(|| sink.frames() == 2);
    wait(|| sounding().is_none());
    assert_eq!(sink.data(), [1, 2, 3, 4, 5, 6]);
    assert!(tts.first_audio_after().is_some());
    let r = srv.join().unwrap();
    assert_eq!(r.key.as_deref(), Some("test-key"));
    assert!(r.path.contains("/v1/text-to-speech/voice1/stream-input?"));
    assert!(r.path.contains("auto_mode=true") && r.path.contains("output_format=pcm_16000"));
    assert!(r.msgs[0].contains(r#""text":" ""#) && r.msgs[0].contains("voice_settings"));
    assert!(r.msgs[1].contains("Привет.") && r.msgs[1].contains(r#""flush":true"#));
    assert_eq!(r.msgs[2], r#"{"text":""}"#);
}

#[test]
fn stop_mid_stream_closes_promptly_and_is_idempotent() {
    let (port, srv) = server(true);
    let sink = VecSink::default();
    let mut tts = speaker(port, sink.clone());
    tts.begin().unwrap();
    tts.speak_chunk("Длинный ответ").unwrap();
    wait(|| sink.frames() == 2);
    let t = Instant::now();
    tts.stop();
    assert!(t.elapsed() < Duration::from_millis(200));
    tts.stop();
    assert_eq!(sink.stops(), 2);
    let r = srv.join().unwrap();
    let closed = r.closed_after_stop.expect("сервер увидел обрыв");
    assert!(closed.duration_since(t) < Duration::from_millis(200));
    assert!(tts.speak_chunk("ещё").is_err());
}

/// «Стоп» с другого потока, пока синтезатор занят ходом: звук молчит сразу.
#[test]
fn silencer_from_another_thread_cuts_the_running_reply() {
    let (port, srv) = server(true);
    let sink = VecSink::default();
    let mut tts = speaker(port, sink.clone());
    // Заглушка взята до открытия реплики, а действует на неё.
    let silence = tts.silencer().unwrap();
    tts.begin().unwrap();
    tts.speak_chunk("Длинный ответ").unwrap();
    wait(|| sink.frames() == 2);
    thread::spawn(silence).join().unwrap();
    assert_eq!(sink.stops(), 1);
    assert!(srv.join().unwrap().closed_after_stop.is_some());
    tts.stop();
}

#[test]
fn speak_without_begin_is_error() {
    let mut tts = speaker(1, NullSink);
    assert!(tts.speak_chunk("x").is_err());
    assert!(tts.end().is_ok());
}

#[test]
fn begin_reuses_warm_connection() {
    let (port, srv) = server(false);
    let mut tts = speaker(port, VecSink::default());
    tts.begin().unwrap();
    tts.begin().unwrap(); // второй accept не случится: сервер один
    tts.speak_chunk("a").unwrap();
    tts.end().unwrap();
    let r = srv.join().unwrap();
    assert_eq!(r.msgs.len(), 3);
}

#[test]
fn connect_refused_is_transport_error() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    drop(l);
    let mut tts = speaker(port, NullSink);
    assert!(matches!(tts.begin(), Err(VoiceError::Transport(_))));
    let _ = mpsc::channel::<()>();
}

fn cache_dir(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("alfred-voice-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

#[test]
fn stock_phrase_is_cached_after_first_say_and_then_plays_without_network() {
    let dir = cache_dir("stock");
    let (port, srv) = server(false);
    let sink = VecSink::default();
    let mut tts = speaker(port, sink.clone()).with_cache(Some(PhraseCache::new(&dir)));
    tts.set_stock(Some("Готово."));
    tts.begin_for("Готово.").unwrap();
    tts.speak_chunk("Готово.").unwrap();
    tts.end().unwrap();
    wait(|| sink.frames() == 2);
    srv.join().unwrap();
    let key = PhraseCache::key("Готово.", "voice1", ELEVEN_MODEL);
    wait(|| PhraseCache::new(&dir).get(&key).is_some());

    // Порт больше никто не слушает: второй раз звук обязан прийти из кэша.
    let sink2 = VecSink::default();
    let mut tts2 = speaker(1, sink2.clone()).with_cache(Some(PhraseCache::new(&dir)));
    tts2.set_stock(Some("Готово."));
    tts2.begin_for("Готово.").unwrap();
    tts2.speak_chunk("Готово.").unwrap();
    tts2.end().unwrap();
    assert_eq!(sink2.data(), [1, 2, 3, 4, 5, 6]);
    assert!(tts2.first_audio_after().is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn unmarked_or_owner_like_text_is_never_cached() {
    let dir = cache_dir("owner");
    for (mark, text) in [
        (None, "Готово."),
        (Some("Нажал «Сохранить»."), "Нажал «Сохранить»."),
    ] {
        let (port, srv) = server(false);
        let sink = VecSink::default();
        let mut tts = speaker(port, sink.clone()).with_cache(Some(PhraseCache::new(&dir)));
        tts.set_stock(mark);
        tts.begin_for(text).unwrap();
        tts.speak_chunk(text).unwrap();
        tts.end().unwrap();
        wait(|| sink.frames() == 2);
        srv.join().unwrap();
    }
    thread::sleep(Duration::from_millis(100));
    let files = std::fs::read_dir(&dir).map_or(0, Iterator::count);
    assert_eq!(files, 0);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Соединение открыто заранее, а вторая реплика (напоминание) не обрывает договаривающую первую.
#[test]
fn prepared_socket_is_used_and_the_next_reply_waits_for_the_ending_one() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let srv = thread::spawn(move || {
        let serve = |audio: &'static str, delay: u64| {
            let (s, _) = l.accept().unwrap();
            thread::spawn(move || {
                let mut ws = tungstenite::accept(s).unwrap();
                while let Ok(m) = ws.read() {
                    if m.to_text().is_ok_and(|t| t == r#"{"text":""}"#) {
                        thread::sleep(Duration::from_millis(delay));
                        let _ = ws.send(Message::text(format!(
                            r#"{{"audio":"{audio}","isFinal":true}}"#
                        )));
                        return;
                    }
                }
            })
        };
        let first = serve("AQIDBA==", 150);
        let second = serve("BQYHCA==", 0);
        first.join().unwrap();
        second.join().unwrap();
    });
    let sink = VecSink::default();
    let mut tts = speaker(port, sink.clone());
    tts.prepare();
    for text in ["Готово.", "Пора."] {
        tts.begin().unwrap();
        tts.speak_chunk(text).unwrap();
        tts.end().unwrap();
    }
    wait(|| sink.frames() == 2);
    assert_eq!(sink.data(), [1, 2, 3, 4, 5, 6, 7, 8]);
    srv.join().unwrap();
}

/// Соединение, открытое заранее, сервис успел закрыть. Это не отказ голоса: фраза идёт по новому.
#[test]
fn a_prepared_socket_the_service_closed_is_not_a_refusal() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let (closed, wait_closed) = mpsc::channel();
    let srv = thread::spawn(move || {
        let mut idle = tungstenite::accept(l.accept().unwrap().0).unwrap();
        let _hello = idle.read().unwrap();
        idle.close(None).unwrap();
        closed.send(()).unwrap();
        let mut ws = tungstenite::accept(l.accept().unwrap().0).unwrap();
        while ws.read().unwrap().to_text().unwrap() != r#"{"text":""}"# {}
        ws.send(Message::text(r#"{"audio":"AQIDBA==","isFinal":true}"#))
            .unwrap();
    });
    let sink = VecSink::default();
    let mut tts = speaker(port, sink.clone());
    tts.prepare();
    wait_closed.recv().unwrap();
    tts.begin().unwrap();
    tts.speak_chunk("Готово.").unwrap();
    tts.end().unwrap();
    wait(|| sink.frames() == 1);
    assert!(!tts.failed());
    srv.join().unwrap();
}

/// Хозяин говорит долго: соединение обновляется. Начатой реплике второе не нужно.
#[test]
fn an_old_prepared_socket_is_renewed_and_a_begun_reply_needs_none() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let (tx, opened) = mpsc::channel();
    thread::spawn(move || {
        while let Ok((s, _)) = l.accept() {
            let ws = tungstenite::accept(s).unwrap();
            if tx.send(ws).is_err() {
                return;
            }
        }
    });
    let next = |wait: u64| opened.recv_timeout(Duration::from_millis(wait)).ok();
    let mut tts = speaker(port, VecSink::default());
    tts.prepare();
    tts.prepare();
    let first = next(5000);
    assert!(first.is_some() && next(50).is_none());
    thread::sleep(SOON_FRESH);
    tts.prepare();
    let second = next(5000);
    assert!(second.is_some());
    tts.begin().unwrap();
    tts.speak_chunk("Смотрю.").unwrap();
    tts.prepare();
    assert!(next(50).is_none());
}

/// Между фразами одной реплики шло долгое действие, и сервис закрыл соединение: конец ответа
/// всё равно звучит.
#[test]
fn reply_goes_on_after_the_service_dropped_a_silent_connection() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let srv = thread::spawn(move || {
        for audio in ["AQID", "BAUG"] {
            let (s, _) = l.accept().unwrap();
            let mut ws = tungstenite::accept(s).unwrap();
            let _ = (ws.read().unwrap(), ws.read().unwrap());
            ws.send(Message::text(format!(r#"{{"audio":"{audio}"}}"#)))
                .unwrap();
            let _ = ws.close(None);
            while ws.read().is_ok() {}
        }
    });
    let sink = VecSink::default();
    let mut tts = speaker(port, sink.clone());
    tts.begin().unwrap();
    tts.speak_chunk("Делаю.").unwrap();
    wait(|| tts.dropped());
    tts.speak_chunk("Готово.").unwrap();
    wait(|| sink.frames() == 2);
    assert_eq!(sink.data(), [1, 2, 3, 4, 5, 6]);
    srv.join().unwrap();
}

/// Сеть пропала, не закрыв сокет: реплика не числится звучащей вечно.
#[test]
fn a_silent_server_does_not_keep_the_reply_sounding() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let (done, wait_done) = mpsc::channel::<()>();
    let srv = thread::spawn(move || {
        let _ws = tungstenite::accept(l.accept().unwrap().0).unwrap();
        let _ = wait_done.recv();
    });
    let mut tts = speaker(port, VecSink::default());
    let sounding = tts.sound_probe().unwrap();
    tts.begin().unwrap();
    tts.speak_chunk("Привет.").unwrap();
    tts.end().unwrap();
    assert_eq!(sounding(), Some(true));
    wait(|| sounding().is_none());
    drop(done);
    srv.join().unwrap();
}

/// Кадр Fish Audio, как его видит сервис.
#[derive(Deserialize)]
struct Frame {
    event: String,
    text: Option<String>,
    request: Option<Start>,
}

#[derive(Deserialize)]
struct Start {
    format: String,
    sample_rate: u32,
    reference_id: Option<String>,
}

/// Ответ Fish Audio: звук, конец или отказ.
#[derive(Serialize)]
struct Answer {
    event: &'static str,
    #[serde(skip_serializing_if = "<[u8]>::is_empty", serialize_with = "as_bytes")]
    audio: &'static [u8],
}

fn as_bytes<S: serde::Serializer>(audio: &&'static [u8], to: S) -> Result<S::Ok, S::Error> {
    to.serialize_bytes(audio)
}

fn answer(event: &'static str, audio: &'static [u8]) -> Message {
    Message::binary(rmp_serde::to_vec_named(&Answer { event, audio }).unwrap())
}

fn frame(message: &Message) -> Frame {
    rmp_serde::from_slice(&message.clone().into_data()).unwrap()
}

#[test]
fn fish_speaks_in_its_own_frames() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let srv = thread::spawn(move || {
        let mut ws = tungstenite::accept(l.accept().unwrap().0).unwrap();
        let mut got = Vec::new();
        loop {
            let f = frame(&ws.read().unwrap());
            let event = f.event.clone();
            got.push(f);
            match event.as_str() {
                "flush" => ws.send(answer("audio", &[1, 2, 3, 4])).unwrap(),
                "stop" => {
                    ws.send(answer("finish", &[])).unwrap();
                    return got;
                }
                _ => {}
            }
        }
    });
    let sink = VecSink::default();
    let voice = VoiceConfig::fish("0a1b", Secret::new("k"));
    let mut tts = StreamTts::new(vec![at(port, voice)], Manner::default(), sink.clone());
    let sounding = tts.sound_probe().unwrap();
    tts.begin().unwrap();
    tts.speak_chunk("Привет [шёпотом].").unwrap();
    tts.end().unwrap();
    wait(|| sounding().is_none());
    assert_eq!(sink.data(), [1, 2, 3, 4]);
    assert!(!tts.failed());
    let got = srv.join().unwrap();
    let events: Vec<_> = got.iter().map(|f| f.event.as_str()).collect();
    assert_eq!(events, ["start", "text", "flush", "stop"]);
    let start = got[0].request.as_ref().unwrap();
    assert_eq!((start.format.as_str(), start.sample_rate), ("pcm", 16_000));
    assert_eq!(start.reference_id.as_deref(), Some("0a1b"));
    // Скобки для модели указание, а не слова.
    assert_eq!(got[1].text.as_deref(), Some("Привет  шёпотом . "));
}

/// На счету пусто: сервис не впускает.
fn unpaid(s: TcpStream) {
    let deny = |_: &Request, _: Response| -> Result<Response, ErrorResponse> {
        let mut no = ErrorResponse::new(None);
        *no.status_mut() = tungstenite::http::StatusCode::PAYMENT_REQUIRED;
        Err(no)
    };
    assert!(accept_hdr(s, deny).is_err());
}

/// Первый голос отказал посреди реплики, второй не впустил: ту же фразу говорит третий, а
/// следующую он говорит сразу.
#[test]
fn a_refused_reply_is_said_by_the_next_voice() {
    let bind = || {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        (l, port)
    };
    let ((one, first), (two, second), (three, third)) = (bind(), bind(), bind());
    let refused = thread::spawn(move || {
        let mut ws = tungstenite::accept(one.accept().unwrap().0).unwrap();
        while frame(&ws.read().unwrap()).event != "text" {}
        ws.send(answer("error", &[])).unwrap();
        while ws.read().is_ok() {}
        one
    });
    let poor = thread::spawn(move || {
        unpaid(two.accept().unwrap().0);
        two
    });
    let speaks = thread::spawn(move || {
        [0, 1].map(|_| {
            let mut ws = tungstenite::accept(three.accept().unwrap().0).unwrap();
            let mut texts = Vec::new();
            loop {
                let text = ws.read().unwrap().to_string();
                let is_last = text == r#"{"text":""}"#;
                texts.push(text);
                if is_last {
                    ws.send(Message::text(r#"{"audio":"AQIDBA==","isFinal":true}"#))
                        .unwrap();
                    return texts;
                }
            }
        })
    });
    let sink = VecSink::default();
    let fish = |port| at(port, VoiceConfig::fish("", Secret::new("k")));
    let voices = vec![fish(first), fish(second), eleven(third)];
    let mut tts = StreamTts::new(voices, Manner::default(), sink.clone());
    let sounding = tts.sound_probe().unwrap();
    for text in ["Раз.", "Два."] {
        tts.begin().unwrap();
        tts.speak_chunk(text).unwrap();
        tts.end().unwrap();
        wait(|| sounding().is_none());
        assert!(!tts.failed());
    }
    assert_eq!(sink.data(), [1, 2, 3, 4, 1, 2, 3, 4]);
    let said = speaks.join().unwrap();
    assert!(said[0][1].contains("Раз.") && said[1][1].contains("Два."));
    for asked in [refused.join().unwrap(), poor.join().unwrap()] {
        asked.set_nonblocking(true).unwrap();
        assert!(asked.accept().is_err(), "отказавший голос спросили снова");
    }
}

#[test]
fn a_silent_service_leaves_time_for_another() {
    // Первый сервис принимает соединение и молчит.
    let hung = TcpListener::bind("127.0.0.1:0").unwrap();
    let silent = hung.local_addr().unwrap().port();
    let (port, srv) = server(false);
    let fish = || at(silent, VoiceConfig::fish("", Secret::new("k")));
    let voices = vec![fish(), fish(), eleven(port)];
    let sink = VecSink::default();
    let mut tts = StreamTts::new(voices, Manner::default(), sink.clone());
    tts.begin().unwrap();
    tts.speak_chunk("Готово.").unwrap();
    tts.end().unwrap();
    wait(|| sink.frames() == 2);
    srv.join().unwrap();
}

/// Голос компьютера: вместо звука сами буквы, по два байта.
#[derive(Debug)]
struct Computer {
    is_here: bool,
    thinks: Duration,
}

impl LocalVoice for Computer {
    fn exists(&self) -> bool {
        self.is_here
    }

    fn pcm(&self, text: &str, _pace: u8) -> Option<Vec<u8>> {
        thread::sleep(self.thinks);
        Some(text.encode_utf16().flat_map(u16::to_le_bytes).collect())
    }
}

fn computer(voices: Vec<VoiceConfig>, sink: &VecSink, computer: Computer) -> StreamTts<VecSink> {
    StreamTts::new(voices, Manner::default(), sink.clone()).with_local(Some(Arc::new(computer)))
}

/// Ключей нет, счёт пуст, сервис молчит над текстом или не отвечает вовсе: ту же реплику целиком
/// говорит компьютер, и ждать его недолго.
#[test]
fn the_computer_speaks_when_no_service_does() {
    let speechless = |s: TcpStream| {
        let mut ws = tungstenite::accept(s).unwrap();
        while ws.read().is_ok() {}
    };
    let hung = |s: TcpStream| {
        thread::sleep(Duration::from_secs(5));
        drop(s);
    };
    let services: [Option<fn(TcpStream)>; 4] = [None, Some(unpaid), Some(speechless), Some(hung)];
    for (case, serve) in services.into_iter().enumerate() {
        let voices = serve.map(|serve| {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = l.local_addr().unwrap().port();
            thread::spawn(move || l.incoming().flatten().for_each(serve));
            eleven(port)
        });
        let sink = VecSink::default();
        let (is_here, thinks) = (true, Duration::ZERO);
        let voices = voices.into_iter().collect();
        let mut tts = computer(voices, &sink, Computer { is_here, thinks });
        assert!(tts.has_voices());
        let sounding = tts.sound_probe().unwrap();
        let began = Instant::now();
        tts.prepare();
        for text in ["Раз.", "Два."] {
            let (told, heard) = mpsc::channel();
            tts.begin().unwrap();
            tts.speak_chunk("…").unwrap();
            let sounds: Sounds = Box::new(move |_| told.send(()).unwrap());
            tts.speak_timed(text, sounds).unwrap();
            tts.end().unwrap();
            wait(|| sounding().is_none());
            assert!(!tts.failed() && heard.try_recv().is_ok(), "{case}");
        }
        let data = sink.data();
        let letters = data.as_chunks::<2>().0.iter();
        let said: Vec<u16> = letters.map(|b| u16::from_le_bytes(*b)).collect();
        assert_eq!(String::from_utf16(&said).unwrap(), "Раз. Два. ");
        assert!(began.elapsed() < Duration::from_secs(1), "{case}");
    }
}

/// Голос получает числа словами языка фразы. Кусок без букв читается на языке прошлого, а новая реплика
/// начинается с русского.
#[test]
fn numbers_reach_the_voice_in_words_of_the_phrase() {
    let (sink, thinks) = (VecSink::default(), Duration::ZERO);
    let is_here = true;
    let mut tts = computer(Vec::new(), &sink, Computer { is_here, thinks });
    let sounding = tts.sound_probe().unwrap();
    for chunks in [&["Der Termin ist um 14:30 Uhr.", "9:00"][..], &["9:00"]] {
        tts.begin().unwrap();
        for chunk in chunks {
            tts.speak_chunk(chunk).unwrap();
        }
        tts.end().unwrap();
        wait(|| sounding().is_none());
    }
    let data = sink.data();
    let letters = data.as_chunks::<2>().0.iter();
    let said: Vec<u16> = letters.map(|b| u16::from_le_bytes(*b)).collect();
    assert_eq!(
        String::from_utf16(&said).unwrap(),
        "Der Termin ist um vierzehn Uhr dreißig. neun Uhr девять часов "
    );
}

/// «Стоп» не ждёт, пока компьютер приготовит звук, и готовое потом не звучит. Нет русского голоса:
/// говорить некому, как и раньше.
#[test]
fn stop_does_not_wait_for_the_computer() {
    let (sink, thinks) = (VecSink::default(), Duration::from_millis(400));
    let is_here = true;
    let mut tts = computer(Vec::new(), &sink, Computer { is_here, thinks });
    tts.begin().unwrap();
    tts.speak_chunk("Длинный ответ").unwrap();
    thread::sleep(thinks / 4);
    let t = Instant::now();
    tts.stop();
    assert!(t.elapsed() < Duration::from_millis(200));
    thread::sleep(thinks);
    assert_eq!(sink.frames(), 0);
    let is_here = false;
    let mut none = computer(Vec::new(), &sink, Computer { is_here, thinks });
    assert!(!none.has_voices() && none.begin().is_err());
}

/// Проба голоса звука не теряет, а отказ называет, чтобы не спрашивать его снова.
#[test]
fn a_voice_is_measured_without_a_speaker() {
    let (port, srv) = server(false);
    let ahead = Duration::from_millis(50);
    let speed = measure(eleven(port), "Готово.", ahead).unwrap();
    assert!(speed.first <= speed.whole && speed.whole < Duration::from_secs(5));
    assert_eq!(speed.sound, sink::length(6));
    srv.join().unwrap();
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let poor = thread::spawn(move || unpaid(l.accept().unwrap().0));
    let refused = measure(eleven(port), "Готово.", Duration::ZERO);
    assert_eq!(refused.unwrap_err(), VoiceError::Status(402));
    poor.join().unwrap();
}
