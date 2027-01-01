//! Ожидание «выход»: пока цикл жив, вернуть пропавший микрофон и упавший сервер слуха.

use std::io::{self, BufRead};
use std::sync::mpsc::{RecvTimeoutError, SyncSender, channel};
use std::time::{Duration, Instant};

use alfred_ear::GigasttServer;
use alfred_run::AudioFrame;
use alfred_windows::{AudioError, MicConfig, MicStream};

use super::ear::start_server;
use crate::app::leave;
use crate::speech::quiet::Quiet;
use crate::speech::voice::VoiceOpts;

/// Пауза между попытками поднять упавший сервер слуха.
const SERVER_RETRY: Duration = Duration::from_secs(10);

/// Как часто главный поток проверяет, жив ли цикл.
const WATCH: Duration = Duration::from_millis(500);

/// Как часто пробовать открыть пропавший микрофон.
const MIC_RETRY: Duration = Duration::from_secs(2);

/// Микрофона нет дольше этого: пора сказать вслух (смена гарнитуры укладывается раньше).
const MIC_TELL: Duration = Duration::from_secs(10);

/// Открыть микрофон. Ошибка: строка для хозяина, что сделать; пробовать дальше можно без него.
pub(super) fn open_mic(tx: &SyncSender<AudioFrame>) -> Result<MicStream, String> {
    MicStream::start(tx.clone(), MicConfig::default()).map_err(|e| match e {
        AudioError::NoDevice => "Микрофона нет. Подключите его, я жду.".to_owned(),
        AudioError::Denied => "Windows не пускает меня к микрофону. Откройте Параметры, \
             «Конфиденциальность и защита», «Микрофон» и разрешите его классическим приложениям. Я жду."
            .to_owned(),
        other => format!("Микрофон не открылся ({other}). Пробую снова."),
    })
}

/// Ждать строку «выход» (или конец ввода), пока цикл жив. Пропавший микрофон (сняли
/// гарнитуру) открывается заново, упавший сервер слуха запускается заново.
pub(super) fn wait_for_quit<T>(
    mic: &mut Option<MicStream>,
    mic_tx: &SyncSender<AudioFrame>,
    worker: &std::thread::JoinHandle<T>,
    server: &mut GigasttServer,
    opts: &VoiceOpts,
    tell: &dyn Fn(&str),
) {
    let (quit_tx, quit_rx) = channel::<()>();
    let closed = quit_tx.clone();
    alfred_windows::on_close(move || {
        leave::begin(leave::GRACE);
        let _ = closed.send(());
    });
    // Поток ввода остаётся блокированным на чтении; процесс завершится и без него.
    std::thread::spawn(move || {
        for line in io::stdin().lock().lines().map_while(Result::ok) {
            if crate::is_exit(&line) {
                break;
            }
        }
        // Срок идёт с этого слова: главный поток может поднимать сейчас сервер слуха.
        leave::begin(leave::GRACE);
        let _ = quit_tx.send(());
    });
    let mut lost = mic.is_none();
    let mut deaf: Option<Instant> = None;
    // Микрофона нет с какого мига и сказано ли об этом: его ждут молча недолго.
    let mut mic_lost = Instant::now();
    let mut mic_told = false;
    let mut quiet = Quiet::new(Instant::now());
    loop {
        let pause = if lost { MIC_RETRY } else { WATCH };
        match quit_rx.recv_timeout(pause) {
            Ok(()) | Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {}
        }
        if worker.is_finished() {
            eprintln!("цикл голоса остановился");
            return;
        }
        // Хозяин играет или спит: модель слуха уступает место его программам. Первая фраза после
        // этого не медленнее (замер на его ПК: rust/tools/weigh/weigh-hearing.ps1).
        if quiet.is_due(Instant::now(), || alfred_windows::cpu_spent(server.pid())) {
            alfred_windows::give_back_memory(server.pid());
        }
        // Между попытками пауза: сервер, падающий на старте, не должен греть процессор.
        if !server.is_alive() && deaf.is_none_or(|t| t.elapsed() >= SERVER_RETRY) {
            if deaf.is_none() {
                eprintln!("сервер слуха упал, запускаю заново");
            }
            if let Ok((new, _)) = start_server(opts) {
                *server = new;
                deaf = None;
                eprintln!("снова слышу");
                tell("Слух падал, теперь я снова слышу. Если вы что-то говорили, повторите.");
            } else {
                if deaf.is_none() {
                    tell("Я вас не слышу: программа слуха упала. Пробую поднять её снова.");
                }
                deaf = Some(Instant::now());
            }
        }
        if mic.as_ref().is_some_and(MicStream::is_running) {
            continue;
        }
        if !lost {
            eprintln!("микрофон пропал, жду его");
            lost = true;
            mic_told = false;
            mic_lost = Instant::now();
        }
        match open_mic(mic_tx) {
            Ok(new) => {
                *mic = Some(new);
                lost = false;
                eprintln!("микрофон снова слышу");
                if mic_told {
                    tell("Микрофон на месте, я снова слышу.");
                }
            }
            Err(why) if !mic_told && mic_lost.elapsed() >= MIC_TELL => {
                tell(&why);
                mic_told = true;
            }
            Err(_) => {}
        }
    }
}
