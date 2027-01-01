//! Поток сокета: пишет команды, читает звук, отдаёт его приёмнику. Отказал голос, не издав ни
//! звука, ту же реплику говорит следующий, последним сам компьютер.

use std::io::ErrorKind;
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Error as WsError, Message, WebSocket};

use super::config::{Service, VoiceConfig};
use super::local::LocalVoice;
use super::moments::{Moments, letters};
use super::sink::{AudioSink, Line, length};
use super::soon::Soon;
use super::voices::Voices;
use super::wire;
use crate::{MAX_ENTRY, PhraseCache, Sounds, VoiceError};

/// Шаг опроса команд. Работает только во время реплики; в покое потока нет.
const TICK: Duration = Duration::from_millis(5);
/// Предел соединения, один на все голоса.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const WRITE_TIMEOUT: Duration = Duration::from_millis(200);
/// Сколько ждать очередной ответ после конца ввода. Сеть может пропасть, не закрыв сокет:
/// без предела реплика числилась бы звучащей вечно, а следующая ждала бы её.
const LAST_WORD_TIMEOUT: Duration = if cfg!(test) {
    Duration::from_millis(400)
} else {
    Duration::from_secs(10)
};

/// Сколько сервис может думать над первым текстом, если скажет и сам компьютер. Обычно звук приходит
/// за доли секунды.
const SILENT_AFTER: Duration = if cfg!(test) {
    Duration::from_millis(300)
} else {
    Duration::from_secs(4)
};

type Ws = WebSocket<MaybeTlsStream<TcpStream>>;

/// Команда потоку сокета.
pub(super) enum Cmd {
    /// Текст и кому сказать, когда он зазвучит.
    Text(String, Option<Sounds>),
    End,
}

/// Звук стандартной фразы, который копится по пути в кэш. Только собственные фразы Альфреда.
#[derive(Debug)]
pub(super) struct Tee {
    pub(super) cache: PhraseCache,
    pub(super) key: String,
    pub(super) pcm: Vec<u8>,
}

/// Общее состояние для замеров и ошибок.
#[derive(Debug, Default)]
pub(super) struct Shared {
    pub(super) first_text: Mutex<Option<Instant>>,
    pub(super) first_audio: Mutex<Option<Duration>>,
    error: Mutex<Option<VoiceError>>,
    /// Копилка звука для кэша: есть только пока вся реплика — одна стандартная фраза.
    tee: Mutex<Option<Tee>>,
    /// Соединение продолжает уже начатую реплику.
    resumed: bool,
}

impl Shared {
    pub(super) fn new(resumed: bool) -> Self {
        Self {
            resumed,
            ..Self::default()
        }
    }
    pub(super) fn take_error(&self) -> Option<VoiceError> {
        self.error
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }
    pub(super) fn failed(&self) -> bool {
        self.error
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
    }
    fn has_sounded(&self) -> bool {
        self.first_audio
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
    }
    /// Текст принят, а звука не было ни одного кадра.
    fn never_sounded(&self) -> bool {
        let has_text = self
            .first_text
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some();
        has_text && !self.has_sounded()
    }
    /// Звук пришёл. `true`: первый в реплике.
    fn sounds(&self) -> bool {
        let mut first = self
            .first_audio
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if first.is_some() {
            return false;
        }
        let begun = *self
            .first_text
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        *first = Some(begun.map_or(Duration::ZERO, |t| t.elapsed()));
        true
    }
    pub(super) fn set_tee(&self, tee: Option<Tee>) {
        *self.tee.lock().unwrap_or_else(PoisonError::into_inner) = tee;
    }
    /// Порция звука в копилку; слишком длинное для стандартной фразы бросает копилку.
    fn tee_push(&self, pcm: &[u8]) {
        let mut g = self.tee.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(t) = g.as_mut() {
            if t.pcm.len() + pcm.len() > MAX_ENTRY {
                *g = None;
            } else {
                t.pcm.extend_from_slice(pcm);
            }
        }
    }
    /// Реплика дозвучала до конца без отмены: звук уходит в кэш.
    fn tee_commit(&self, stopped: bool) {
        let tee = self
            .tee
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let (false, Some(t)) = (stopped, tee) {
            let _ = t.cache.put(&t.key, &t.pcm);
        }
    }
    fn fail(&self, e: VoiceError) {
        self.error
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_or_insert(e);
    }
}

fn transport(e: &impl std::fmt::Display) -> VoiceError {
    VoiceError::Transport(e.to_string().into())
}

/// Соединиться с пределом времени: без него пропавшая сеть держит весь цикл голоса десятки секунд.
fn dial(host: &str, port: u16, until: Instant) -> Result<TcpStream, VoiceError> {
    let mut last = None;
    for addr in (host, port).to_socket_addrs().map_err(|e| transport(&e))? {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        match TcpStream::connect_timeout(&addr, left) {
            Ok(tcp) => return Ok(tcp),
            Err(e) => last = Some(e),
        }
    }
    Err(last.map_or_else(
        || VoiceError::Transport("сервер голоса не отвечает".into()),
        |e| transport(&e),
    ))
}

/// Как говорить: одинаково для любого голоса.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct How {
    /// Скорость речи в процентах от обычной.
    pub(super) pace: u8,
    /// Со звуком нужны времена букв.
    pub(super) timed: bool,
}

/// Открытое соединение и чей это голос.
pub(super) struct Socket {
    ws: Ws,
    pub(super) voice: usize,
}

impl Socket {
    /// Ждёт ли сервис текста: молчащее соединение он мог закрыть, и это не отказ голоса.
    pub(super) fn waits(&mut self, voices: &Voices) -> bool {
        let Some(voice) = voices.get(self.voice) else {
            return false;
        };
        match self.ws.read() {
            Ok(message) => {
                !matches!(message, Message::Close(_))
                    && wire::read(voice.service, &message, &mut Vec::new())
                        .is_ok_and(|heard| !heard.is_last)
            }
            Err(e) => is_idle(&e),
        }
    }
}

/// Открыть сокет, пройти рукопожатие и отправить первое сообщение.
fn open(voice: &VoiceConfig, how: How, until: Instant) -> Result<Ws, VoiceError> {
    let req = wire::request(voice, how.timed)?;
    let hello = wire::hello(voice, how.pace)?;
    let uri = req.uri();
    let host = uri
        .host()
        .ok_or_else(|| VoiceError::Rejected("в адресе нет хоста".into()))?;
    let port = uri
        .port_u16()
        .unwrap_or(if uri.scheme_str() == Some("wss") {
            443
        } else {
            80
        });
    let tcp = dial(host, port, until)?;
    let left = until
        .saturating_duration_since(Instant::now())
        .max(WRITE_TIMEOUT);
    let _ = tcp.set_nodelay(true);
    let _ = tcp.set_read_timeout(Some(left));
    let _ = tcp.set_write_timeout(Some(left));
    let (mut ws, _) = tungstenite::client_tls(req, tcp).map_err(|e| match e {
        tungstenite::HandshakeError::Failure(WsError::Http(r)) => {
            VoiceError::Status(r.status().as_u16())
        }
        other => transport(&other),
    })?;
    ws.send(hello).map_err(|e| transport(&e))?;
    let tcp = match ws.get_mut() {
        MaybeTlsStream::Plain(s) => Some(&*s),
        MaybeTlsStream::NativeTls(s) => Some(s.get_ref()),
        _ => None,
    };
    if let Some(tcp) = tcp {
        let _ = tcp.set_read_timeout(Some(TICK));
        let _ = tcp.set_write_timeout(Some(WRITE_TIMEOUT));
    }
    Ok(ws)
}

/// Соединение с первым голосом, который впустил. Голоса из `tried` не спрашиваются.
pub(super) fn connect(voices: &Voices, tried: &[usize], how: How) -> Result<Socket, VoiceError> {
    let until = Instant::now() + CONNECT_TIMEOUT;
    let mut last = VoiceError::Transport("сервер голоса не отвечает".into());
    let mut left: Vec<_> = voices.order();
    left.retain(|i| !tried.contains(i));
    while !left.is_empty() {
        let index = left.remove(0);
        let Some(voice) = voices.get(index) else {
            continue;
        };
        let is_same = |i: &usize| voices.get(*i).is_some_and(|v| v.service == voice.service);
        // Молчащий сервис не съедает время другого: пока есть кому сменить, ему половина.
        let rest = until.saturating_duration_since(Instant::now());
        let share = if left.iter().all(is_same) {
            rest
        } else {
            rest / 2
        };
        match open(voice, how, Instant::now() + share) {
            Ok(ws) => return Ok(Socket { ws, voice: index }),
            Err(e) => {
                voices.failed(index, &e);
                if matches!(e, VoiceError::Transport(_)) {
                    // Нет связи с сервисом: другая его модель на том же адресе не ответит тоже.
                    for same in left.extract_if(.., |i| is_same(i)) {
                        voices.failed(same, &e);
                    }
                }
                last = e;
            }
        }
    }
    Err(last)
}

/// Всё, чем живёт одна реплика в потоке сокета.
pub(super) struct Reply<S> {
    pub(super) voices: Arc<Voices>,
    pub(super) how: How,
    pub(super) rx: Receiver<Cmd>,
    pub(super) shared: Arc<Shared>,
    pub(super) sink: Arc<Mutex<Line<S>>>,
    pub(super) stop: Arc<AtomicBool>,
    /// Счёт потоков, которые открывают запасной голос или ждут звука от компьютера: их конца долго
    /// ждать.
    pub(super) switching: Arc<AtomicUsize>,
}

pub(super) fn spawn<S: AudioSink + 'static>(
    socket: Option<Socket>,
    reply: Reply<S>,
    before: Option<super::Conn>,
    talk: super::TalkEnd,
) -> Result<JoinHandle<()>, VoiceError> {
    thread::Builder::new()
        .name("alfred-voice".into())
        .spawn(move || {
            let _talk = talk;
            // Прошлая реплика договаривает первой: её звук не обрывается и не мешается с новым.
            if let Some(prev) = before {
                let _ = prev.handle.join();
            }
            if !reply.shared.resumed {
                let mut line = reply.sink.lock().unwrap_or_else(PoisonError::into_inner);
                line.fresh();
            }
            reply.run(socket);
        })
        .map_err(|e| transport(&e))
}

/// Что уже сказано сервису: запасному голосу это повторяют.
#[derive(Default)]
struct Told {
    /// Отданный текст, пока не пришло ни звука.
    unheard: Vec<String>,
    /// Конец ввода отправлен: с какого мига сервис молчит.
    silent_since: Option<Instant>,
    moments: Moments,
}

impl<S: AudioSink> Reply<S> {
    fn is_stopped(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }

    fn run(self, mut socket: Option<Socket>) {
        let mut told = Told::default();
        let mut tried = Vec::new();
        let mut last = VoiceError::Transport("сервер голоса не отвечает".into());
        while let Some(mut open) = socket.take() {
            let Err(e) = self.talk(&mut open, &mut told) else {
                return;
            };
            last = e;
            if self.shared.has_sounded() {
                break;
            }
            self.voices.failed(open.voice, &last);
            tried.push(open.voice);
            // Звук другого голоса под именем этого в кэш не ложится.
            self.shared.set_tee(None);
            socket = self.other_voice(&tried);
        }
        let computer = (!self.is_stopped() && !self.shared.has_sounded())
            .then(|| self.voices.local())
            .flatten();
        let said = computer.map_or(Err(last), |c| self.say_locally(c, &mut told));
        if let Err(e) = said
            && !self.is_stopped()
        {
            self.shared.fail(e);
        }
    }

    /// Ни один сервис не ответил: реплику говорит компьютер.
    fn say_locally(&self, computer: &dyn LocalVoice, told: &mut Told) -> Result<(), VoiceError> {
        for text in std::mem::take(&mut told.unheard) {
            self.sound_locally(computer, &text, told)?;
        }
        // После конца ввода текста уже не будет.
        while told.silent_since.is_none() && !self.is_stopped() {
            match self.rx.recv_timeout(TICK) {
                Ok(Cmd::Text(text, sounds)) => {
                    told.moments.text(&text, sounds);
                    self.sound_locally(computer, &text, told)?;
                }
                Ok(Cmd::End) | Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
        Ok(())
    }

    fn sound_locally(
        &self,
        computer: &dyn LocalVoice,
        text: &str,
        told: &mut Told,
    ) -> Result<(), VoiceError> {
        if letters(text) == 0 {
            return Ok(());
        }
        let pcm = self.unwaited(|| computer.pcm(text, self.how.pace));
        if self.is_stopped() {
            return Ok(());
        }
        let Some(pcm) = pcm.flatten() else {
            return Err(VoiceError::Rejected("голос компьютера промолчал".into()));
        };
        self.shared.sounds();
        self.sound(&pcm, None, told);
        Ok(())
    }

    /// Отдать звук приёмнику и сказать фразам, когда они зазвучат.
    fn sound(&self, pcm: &[u8], times: Option<&str>, told: &mut Told) {
        let begins = self
            .sink
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .play(pcm);
        told.moments.sound(times, begins, length(pcm.len()));
    }

    /// Долгая работа, конца которой «стоп» не ждёт. `None`: реплику уже остановили.
    fn unwaited<T>(&self, work: impl FnOnce() -> T) -> Option<T> {
        self.switching.fetch_add(1, Ordering::SeqCst);
        let is_stopped = self.stop.load(Ordering::SeqCst);
        let done = (!is_stopped).then(work);
        self.switching.fetch_sub(1, Ordering::SeqCst);
        done
    }

    /// Соединение с голосом, которого эта реплика ещё не пробовала.
    fn other_voice(&self, tried: &[usize]) -> Option<Socket> {
        let next = self.unwaited(|| Soon::now(&self.voices, tried, self.how).ok());
        next.flatten()
    }

    /// Вести реплику одним голосом до её конца, обрыва или отказа.
    fn talk(&self, socket: &mut Socket, told: &mut Told) -> Result<(), VoiceError> {
        let Some(service) = self.voices.get(socket.voice).map(|v| v.service) else {
            return Ok(());
        };
        let ws = &mut socket.ws;
        for text in &told.unheard {
            send(ws, wire::text(service, text)?)?;
        }
        // С какого мига сервис думает над первыми словами.
        let mut asked = (!told.unheard.is_empty()).then(Instant::now);
        if told.silent_since.is_some() {
            told.silent_since = Some(Instant::now());
            send(ws, [wire::end(service)?])?;
        }
        let mut pcm = Vec::new();
        loop {
            if told
                .silent_since
                .is_some_and(|t| t.elapsed() > LAST_WORD_TIMEOUT)
            {
                return Err(VoiceError::Transport("сервер голоса замолчал".into()));
            }
            if asked.is_some_and(|t| t.elapsed() > SILENT_AFTER)
                && !self.shared.has_sounded()
                && self.voices.local().is_some()
            {
                return Err(VoiceError::Transport("сервер голоса молчит".into()));
            }
            if self.is_stopped() {
                return Ok(()); // сокет закрывается сбросом: «стоп» не ждёт рукопожатия закрытия
            }
            loop {
                match self.rx.try_recv() {
                    Ok(Cmd::Text(text, sounds)) => {
                        told.moments.text(&text, sounds);
                        let frames = wire::text(service, &text)?;
                        let has_words = letters(&text) > 0;
                        if !self.shared.has_sounded() {
                            told.unheard.push(text);
                        }
                        send(ws, frames)?;
                        asked = asked.or_else(|| has_words.then(Instant::now));
                    }
                    Ok(Cmd::End) => {
                        told.silent_since = Some(Instant::now());
                        send(ws, [wire::end(service)?])?;
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => return Ok(()),
                }
            }
            match ws.read() {
                Ok(Message::Close(_)) | Err(WsError::ConnectionClosed | WsError::AlreadyClosed) => {
                    if self.shared.never_sounded() {
                        return Err(VoiceError::Rejected("сервер закрыл речь без звука".into()));
                    }
                    return Ok(());
                }
                Ok(message) => {
                    if self.hear(service, socket.voice, &message, &mut pcm, told)? {
                        self.shared.tee_commit(self.is_stopped());
                        let _ = ws.close(None);
                        return Ok(());
                    }
                }
                Err(e) if is_idle(&e) => {}
                Err(e) => return Err(transport(&e)),
            }
        }
    }

    /// Ответ сервиса: звук уходит в приёмник. `true`: реплика кончилась.
    fn hear(
        &self,
        service: Service,
        voice: usize,
        message: &Message,
        pcm: &mut Vec<u8>,
        told: &mut Told,
    ) -> Result<bool, VoiceError> {
        pcm.clear();
        let heard = wire::read(service, message, pcm)?;
        told.silent_since = told.silent_since.map(|_| Instant::now());
        if !pcm.is_empty() {
            if self.shared.sounds() {
                self.voices.spoke(voice);
                told.unheard = Vec::new();
            }
            self.shared.tee_push(pcm);
            if !self.is_stopped() {
                self.sound(pcm, heard.times, told);
            }
        }
        Ok(heard.is_last)
    }
}

fn send(ws: &mut Ws, frames: impl IntoIterator<Item = Message>) -> Result<(), VoiceError> {
    for frame in frames {
        if let Err(e) = ws.send(frame)
            && !is_idle(&e)
        {
            return Err(transport(&e));
        }
    }
    Ok(())
}

fn is_idle(e: &WsError) -> bool {
    matches!(e, WsError::Io(io) if matches!(io.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut))
}
