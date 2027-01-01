//! Слух голосового режима: сервер `GigaAM`, чистка звука, второе мнение и конец фразы.

use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use alfred_ear::{
    CleanConfig, Cleaner, Ear, GigaVersion, GigasttRecognizer, GigasttServer, GigasttServerConfig,
    SpareEar, SpareFiles, WhisperHttp, serve_args,
};

use super::env_nonempty;
use crate::speech::hearing::{HOME, SECOND};
use crate::speech::voice::VoiceOpts;

/// Обычный порт сервера слуха.
const GIGASTT_PORT: u16 = 9876;

/// Модель грузится секунды, а не доли секунды: ждём щедро.
const SERVER_READY: Duration = Duration::from_secs(60);

/// Подсказка whisper: слова, которые он должен писать как надо.
const WHISPER_PROMPT: &str =
    "Альфред. Открой, закрой, сверни, разверни. Блокнот, Хром, Телеграм, ютуб, калькулятор.";

/// Слух на этом ПК: чистка звука (выключается `ALFRED_NO_AGC`) и конец фразы.
pub(super) fn build_ear(rec: GigasttRecognizer) -> Ear<GigasttRecognizer> {
    let mut ear = Ear::new(rec);
    if env_nonempty("ALFRED_NO_AGC").is_none() {
        ear = ear.with_cleaner(Cleaner::new(CleanConfig::default()));
    }
    #[cfg(feature = "smart-turn")]
    {
        ear = attach_smart_turn(ear);
    }
    ear
}

/// Второе мнение для фраз, которых код не понял: своя модель из папки `hearing\second`
/// (`ALFRED_SECOND_EAR=0` выключает). Названный `ALFRED_WHISPER_URL` сильнее: тогда звук фраз
/// уходит на этот адрес. Адрес печатать нельзя: печатается только факт подключения.
pub(super) fn with_second_ear(
    mut ear: Ear<GigasttRecognizer>,
    data: Option<&Path>,
) -> Ear<GigasttRecognizer> {
    if let Some(url) = env_nonempty("ALFRED_WHISPER_URL") {
        match WhisperHttp::from_url(&url) {
            Some(w) => {
                let prompt = env_nonempty("ALFRED_WHISPER_PROMPT")
                    .unwrap_or_else(|| WHISPER_PROMPT.to_owned());
                let lang = env_nonempty("ALFRED_WHISPER_LANG").unwrap_or_else(|| "ru".into());
                ear = ear.with_second(Box::new(w.with_prompt(&prompt).with_language(&lang)));
                eprintln!("второй слух: whisper подключён");
            }
            None => eprintln!(
                "ALFRED_WHISPER_URL не разобран (нужен http://хост:порт): второго слуха нет"
            ),
        }
    } else if let Some(spare) = spare_ear(data) {
        ear = ear.with_second(Box::new(spare));
    }
    ear
}

/// Своя вторая модель. Грузится сама, когда код не понял фразу: до того памяти не занимает.
fn spare_ear(data: Option<&Path>) -> Option<SpareEar> {
    if env_nonempty("ALFRED_SECOND_EAR").is_some_and(|v| v == "0") {
        return None;
    }
    let dir = data?.join(HOME).join(SECOND);
    let files = SpareFiles::in_dir(&dir)?;
    // Половина ядер и не больше четырёх: игре и основному слуху остаётся своё.
    let threads = std::thread::available_parallelism().map_or(2, |n| (n.get() / 2).clamp(1, 4));
    eprintln!("второй слух: есть, включится на непонятой фразе");
    Some(SpareEar::new(files, threads, |ready| match ready {
        Ok(()) => eprintln!("второй слух: готов"),
        Err(e) => eprintln!("второго слуха нет ({e})"),
    }))
}

/// Конец фразы по смыслу: включается, только если заданы `ALFRED_SMART_TURN` (файл модели) и
/// `ALFRED_ORT_DLL` (`onnxruntime.dll`). Не вышло загрузить: прежняя пауза, слух работает.
#[cfg(feature = "smart-turn")]
fn attach_smart_turn(ear: Ear<GigasttRecognizer>) -> Ear<GigasttRecognizer> {
    let (Some(model), Some(dll)) = (
        env_nonempty("ALFRED_SMART_TURN"),
        env_nonempty("ALFRED_ORT_DLL"),
    ) else {
        return ear;
    };
    match alfred_ear::SmartTurn::load(std::path::Path::new(&dll), std::path::Path::new(&model)) {
        Ok(judge) => {
            eprintln!("конец фразы по смыслу: Smart Turn подключён");
            ear.with_turn_judge(Box::new(judge), alfred_ear::TurnPolicy::default())
        }
        Err(e) => {
            eprintln!("Smart Turn не загрузился ({e}): пауза прежняя");
            ear
        }
    }
}

/// Адрес сервера слуха на весь запуск: поднятый заново сервер обязан слушать там же.
/// Занятый обычный порт (другая программа, прежний сервер) заменяется любым свободным.
fn server_addr() -> Result<SocketAddr, String> {
    static ADDR: OnceLock<SocketAddr> = OnceLock::new();
    if let Some(addr) = ADDR.get() {
        return Ok(*addr);
    }
    let free =
        |port: u16| TcpListener::bind((Ipv4Addr::LOCALHOST, port)).and_then(|l| l.local_addr());
    let addr = free(GIGASTT_PORT)
        .or_else(|_| free(0))
        .map_err(|e| format!("Не слышу: нет свободного порта для слуха ({})", e.kind()))?;
    Ok(*ADDR.get_or_init(|| addr))
}

/// Запустить сервер слуха: пути из флагов, переменных или папки `hearing` в папке данных.
pub(crate) fn start_server(opts: &VoiceOpts) -> Result<(GigasttServer, SocketAddr), String> {
    let named = |flag: &Option<PathBuf>, var: &str| {
        flag.clone()
            .or_else(|| env_nonempty(var).map(PathBuf::from))
    };
    let (exe, models) = crate::speech::hearing::find(
        named(&opts.gigastt, "ALFRED_GIGASTT"),
        named(&opts.gigastt_models, "ALFRED_GIGASTT_MODELS"),
        crate::setup::data::process_data_dir().as_deref(),
    )?;
    let addr = server_addr()?;
    let mut cfg = GigasttServerConfig::new(exe, addr);
    // GigaAM v4 за переключателем ALFRED_GIGAAM=v4 и своей папкой ALFRED_GIGASTT_MODELS_V4.
    let version =
        env_nonempty("ALFRED_GIGAAM").map_or_else(GigaVersion::default, |v| GigaVersion::parse(&v));
    let v4_models = env_nonempty("ALFRED_GIGASTT_MODELS_V4").map(PathBuf::from);
    if version == GigaVersion::V4 && v4_models.is_none() {
        eprintln!("ALFRED_GIGAAM=v4 без ALFRED_GIGASTT_MODELS_V4: остаётся v3");
    }
    cfg.args = serve_args(models, v4_models, version);
    cfg.args
        .extend(["--port".into(), addr.port().to_string().into()]);
    cfg.ready_timeout = SERVER_READY;
    // Упавший Альфред не оставляет сервер держать порт: иначе поднятый не смог бы слышать.
    cfg.on_spawn = Some(|pid| {
        if !alfred_windows::die_with_me(pid) {
            eprintln!("сервер слуха не привязан к Альфреду");
        }
    });
    let server = GigasttServer::spawn(&cfg)
        .map_err(|e| format!("Не слышу: программа слуха не заработала ({e})"))?;
    Ok((server, addr))
}
