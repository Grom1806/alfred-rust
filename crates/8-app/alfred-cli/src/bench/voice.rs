//! Замер голоса без микрофона и динамика: `alfred --bench-voice ПАПКА [--gigastt EXE ...] [--brain]`.
//!
//! Каждый WAV из папки (16 бит; моно или стерео; любая частота приводится к 16 кГц) идёт через
//! настоящую цепь `VoiceLoop`: детектор конца фразы, слух, движок хода, речь. Рабочий стол
//! поддельный (как в `--selftest` без `--real`), сети и звука нет.
//!
//! - `ALFRED_BENCH_APPS=1`: словарь и разбор знают установленные программы из индекса на диске;
//! - без `--gigastt` распознаватель поддельный: он «слышит» имя файла (`открой блокнот.wav`
//!   даёт фразу «открой блокнот») и раскрывает слова по ходу звука, как живой;
//! - синтезатор не говорит: фраза «готова», когда она взята из кэша звука (настоящий
//!   `PhraseCache` во временной папке) или передана синтезатору. Первое прозвучание стандартной
//!   фразы — промах (в живую это сеть, здесь не замеряется), повторное — попадание;
//! - мозг только с `--brain` (настоящие провайдеры по `--brain-order`). К каждому файлу он уже поднят;
//!   с `ALFRED_BENCH_REST=1` отпущен, как после долгой тишины, и поднимается с первым словом.
//!
//! Время идёт по звуку: часы цикла равны времени звука плюс настоящее время вычислений, а
//! кадры подаются без пауз. Поэтому замер быстрый, а числа — это задержка цепи без микрофона и
//! сети. Стадии считаются от настоящего конца речи (последнего громкого кадра); ранее конца речи
//! — отрицательные.

mod chain;
mod fakes;
mod report;

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

#[cfg(test)]
use alfred_ear::FRAME;
use alfred_voice::PhraseCache;

use self::chain::run_file;
use self::fakes::{CacheStats, NameRec};
use self::report::{footer, section};
use crate::hands::Kit;
#[cfg(test)]
use crate::speech::wav::decode_wav;
use crate::speech::wav::read_wav;

/// Параметры замера.
pub(crate) struct Opts {
    pub(crate) dir: PathBuf,
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) gigastt: Option<PathBuf>,
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) gigastt_models: Option<PathBuf>,
    pub(crate) use_brain: bool,
    pub(crate) brain_order: String,
}

/// WAV-файлы папки по имени.
fn list_wavs(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .map_err(|e| format!("папка не читается: {}", e.kind()))?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("wav")))
        .collect();
    files.sort();
    Ok(files)
}

/// Замер по папке. Код выхода не 0, если не прочитался ни один файл.
pub(crate) fn run(opts: &Opts) -> ExitCode {
    match run_inner(opts) {
        Ok(text) => {
            let _ = writeln!(io::stdout().lock(), "{text}");
            ExitCode::SUCCESS
        }
        Err(msg) => {
            eprintln!("{msg}");
            ExitCode::FAILURE
        }
    }
}

fn run_inner(opts: &Opts) -> Result<String, String> {
    let files = list_wavs(&opts.dir)?;
    if files.is_empty() {
        return Err("в папке нет файлов .wav".into());
    }
    let kit = Kit::open(false, None);
    let tmp = std::env::temp_dir().join(format!("alfred-bench-voice-{}", std::process::id()));
    let cache = PhraseCache::new(&tmp);
    let stats = Arc::new(CacheStats::default());
    #[cfg(all(windows, feature = "voice"))]
    let server = start_gigastt(opts)?;
    #[cfg(not(windows))]
    if opts.gigastt.is_some() {
        return Err("слух gigastt есть только на Windows".into());
    }
    let mut inputs = Vec::new();
    let mut skipped = BTreeMap::new();
    for path in &files {
        let name = path
            .file_stem()
            .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
        let pcm = match read_wav(path) {
            Ok(p) => p,
            Err(why) => {
                skipped.insert(name, why);
                continue;
            }
        };
        inputs.push((name, pcm));
    }
    // Два прохода: сперва кэш звука пуст, потом тёплый.
    let (mut cold, mut warm) = (Vec::new(), Vec::new());
    for rows in [&mut cold, &mut warm] {
        for (name, pcm) in &inputs {
            #[cfg(all(windows, feature = "voice"))]
            if let Some((_, addr)) = server.as_ref() {
                let rec =
                    alfred_ear::GigasttRecognizer::connect(alfred_ear::GigasttConfig::new(*addr))
                        .map_err(|e| format!("слух не подключился: {e}"))?;
                rows.push(run_file(name, rec, pcm, &kit, &cache, &stats, opts, true));
                continue;
            }
            let rec = NameRec::new(name, pcm);
            rows.push(run_file(name, rec, pcm, &kit, &cache, &stats, opts, false));
        }
    }
    let _ = std::fs::remove_dir_all(&tmp);
    if cold.is_empty() {
        return Err("ни один файл не прочитался".into());
    }
    let mut text = section("кэш звука пуст", &cold);
    text.push_str(&section("кэш звука тёплый", &warm));
    text.push_str(&footer(&warm, &stats));
    for (name, why) in skipped {
        let _ = writeln!(text, "пропущен {name}: {why}");
    }
    Ok(text)
}

/// Сервер слуха, если задан `--gigastt` (или переменная окружения); иначе поддельный слух.
#[cfg(all(windows, feature = "voice"))]
fn start_gigastt(
    opts: &Opts,
) -> Result<Option<(alfred_ear::GigasttServer, std::net::SocketAddr)>, String> {
    let have = opts.gigastt.is_some() || std::env::var_os("ALFRED_GIGASTT").is_some();
    if !have {
        return Ok(None);
    }
    let v = crate::speech::voice::VoiceOpts {
        show_events: false,
        use_brain: false,
        brain_order: String::new(),
        journal: None,
        gigastt: opts.gigastt.clone(),
        gigastt_models: opts.gigastt_models.clone(),
        voice_id: None,
        old_alfred: None,
        call_key: None,
        face: false,
    };
    crate::speech::voice::start_server(&v).map(Some)
}

#[cfg(test)]
mod tests;
