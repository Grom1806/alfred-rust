//! Соединение с сервисом голоса, которое открывается в своём потоке, обычно заранее.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::thread;
use std::time::{Duration, Instant};

use super::voices::Voices;
use super::worker::{How, Socket, connect};
use crate::VoiceError;

/// Дольше этого открытое заранее соединение не держим: ElevenLabs закрывает молчащее через 20 с.
pub(super) const SOON_TTL: Duration = Duration::from_secs(12);
/// Старше этого его меняют, как только речь понадобилась снова: иначе к ней оно отжило бы своё.
pub(super) const SOON_FRESH: Duration = if cfg!(test) {
    Duration::from_millis(300)
} else {
    Duration::from_secs(6)
};
/// Столько ждут связи, считая от её начала, когда сказать может и сам компьютер: без сети один
/// поиск адреса длится дольше десяти секунд.
const SPARE_AFTER: Duration = if cfg!(test) {
    Duration::from_millis(300)
} else {
    Duration::from_secs(2)
};

pub(super) struct Soon {
    pub(super) how: How,
    /// Когда его начали открывать.
    pub(super) since: Instant,
    /// Само соединение и когда оно открылось.
    socket: Receiver<Result<(Socket, Instant), VoiceError>>,
}

impl Soon {
    /// `None`: потока не дали.
    pub(super) fn start(voices: &Arc<Voices>, tried: &[usize], how: How) -> Option<Self> {
        let (voices, tried) = (Arc::clone(voices), tried.to_vec());
        let (tx, socket) = channel();
        let open = move || {
            let opened = connect(&voices, &tried, how).map(|socket| (socket, Instant::now()));
            // Его уже не ждут: соединение закроется здесь же.
            let _ = tx.send(opened);
        };
        let thread = thread::Builder::new().name("alfred-voice-soon".into());
        thread.spawn(open).ok()?;
        Some(Self {
            how,
            since: Instant::now(),
            socket,
        })
    }

    /// Дождаться соединения и узнать, когда оно открылось. Скажет и сам компьютер: ждут недолго.
    pub(super) fn wait(self, voices: &Voices) -> Result<(Socket, Instant), VoiceError> {
        let left = SPARE_AFTER.saturating_sub(self.since.elapsed());
        let opened = match self.socket.recv_timeout(left) {
            Err(RecvTimeoutError::Timeout) if voices.local().is_some() => {
                voices.all_down();
                None
            }
            Err(RecvTimeoutError::Timeout) => self.socket.recv().ok(),
            opened => opened.ok(),
        };
        opened.unwrap_or_else(|| Err(VoiceError::Transport("сервер голоса не отвечает".into())))
    }

    /// Соединиться сейчас.
    pub(super) fn now(
        voices: &Arc<Voices>,
        tried: &[usize],
        how: How,
    ) -> Result<Socket, VoiceError> {
        match Self::start(voices, tried, how) {
            Some(soon) => soon.wait(voices).map(|(socket, _)| socket),
            None => connect(voices, tried, how),
        }
    }
}
