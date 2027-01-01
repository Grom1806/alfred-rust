//! Второй слух на этом ПК: `GigaAM` v4 (Сбер, MIT, русский и английский), ONNX, процессор.
//!
//! Слышит названия латиницей, которые основная модель (только русские буквы) теряет. Файлы
//! кладёт владелец, крейт ничего не качает и никуда не шлёт. Сборка весов:
//! `sherpa-onnx-nemo-transducer-punct-giga-am-v4-ru-en`: энкодер int8, декодер и соединитель
//! RNNT, `tokens.txt`. Работает в одном своём потоке; пока модель грузится, второго мнения нет.

mod mel;

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use ort::session::Session;
use ort::value::Tensor;

use crate::runtime::session;
use crate::{EarError, Pending, SecondRecognizer};
use mel::{LogMel, MELS};

/// Размер состояния предсказателя.
const HIDDEN: usize = 320;
/// Больше букв на один кадр речь не даёт: защита от зацикливания модели.
const PER_FRAME: usize = 10;
/// Команда длиннее не бывает; длинную речь второй слух не разбирает.
const MAX_SAMPLES: usize = 16_000 * 20;
const FAIL: EarError = EarError::Backend("второй слух: модель не ответила");

/// Файлы второго слуха.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpareFiles {
    /// Библиотека ONNX Runtime, абсолютный путь.
    pub runtime: PathBuf,
    /// Папка модели.
    pub model: PathBuf,
}

const ENCODER: &str = "encoder.int8.onnx";
const DECODER: &str = "decoder.onnx";
const JOINER: &str = "joiner.onnx";
const TOKENS: &str = "tokens.txt";

impl SpareFiles {
    /// Всё нужное лежит в одной папке. `None`: чего-то нет.
    #[must_use]
    pub fn in_dir(dir: &Path) -> Option<Self> {
        let runtime = dir.join(if cfg!(windows) {
            "onnxruntime.dll"
        } else {
            "libonnxruntime.so"
        });
        let whole = [ENCODER, DECODER, JOINER, TOKENS]
            .iter()
            .all(|f| dir.join(f).is_file());
        (whole && runtime.is_file()).then(|| Self {
            runtime,
            model: dir.to_owned(),
        })
    }
}

/// Столько без непонятых фраз, и модель отдаёт память.
const REST: Duration = Duration::from_mins(5);

enum Ask {
    Phrase {
        pcm: Vec<i16>,
        reply: Sender<Option<Box<str>>>,
    },
    /// Фразу без второго мнения не поняли.
    Wanted,
}

/// Второй распознаватель целых отрезков в своём потоке. Модель занимает память, только пока
/// нужна: грузится с первой непонятой фразы (эта фраза её не ждёт) и уходит после тишины.
#[derive(Debug)]
pub struct SpareEar {
    asks: Sender<Ask>,
}

impl SpareEar {
    /// `loaded` зовётся после каждой загрузки. Сбой один раз: дальше второго мнения нет,
    /// основной слух работает.
    #[must_use]
    pub fn new(
        files: SpareFiles,
        threads: usize,
        loaded: impl Fn(Result<(), EarError>) + Send + 'static,
    ) -> Self {
        let (asks, rx) = channel();
        std::thread::spawn(move || {
            let load = || {
                let mut model = Model::load(&files, threads)?;
                // Первый запуск модели медленный: пусть он будет не на фразе хозяина.
                let _ = model.text(&[0; 1600]);
                Ok(model)
            };
            work(&rx, REST, load, &loaded, |m, pcm| m.text(pcm).ok());
        });
        Self { asks }
    }
}

impl SecondRecognizer for SpareEar {
    fn submit(&mut self, pcm: &[i16]) -> Pending {
        let (reply, pending) = Pending::channel();
        if pcm.len() > MAX_SAMPLES {
            return pending;
        }
        let pcm = pcm.to_vec();
        let _ = self.asks.send(Ask::Phrase { pcm, reply });
        let asks = self.asks.clone();
        pending.when_wanted(move || {
            let _ = asks.send(Ask::Wanted);
        })
    }
}

/// Очередь второго слуха: `M` модель, которую поднимают по нужде и роняют после `rest` без неё.
fn work<M>(
    asks: &Receiver<Ask>,
    rest: Duration,
    load: impl Fn() -> Result<M, EarError>,
    loaded: &impl Fn(Result<(), EarError>),
    hear: impl Fn(&mut M, &[i16]) -> Option<Box<str>>,
) {
    // Модель и миг, когда она в последний раз понадобилась.
    let mut up: Option<(M, Instant)> = None;
    loop {
        let ask = match &up {
            None => asks.recv().map_err(|_| RecvTimeoutError::Disconnected),
            Some((_, at)) => asks.recv_timeout(rest.saturating_sub(at.elapsed())),
        };
        match (ask, &mut up) {
            (Err(RecvTimeoutError::Disconnected), _) => return,
            (Err(RecvTimeoutError::Timeout), _) => up = None,
            (Ok(Ask::Wanted), Some((_, at))) => *at = Instant::now(),
            (Ok(Ask::Wanted), None) => match load() {
                Ok(model) => {
                    up = Some((model, Instant::now()));
                    loaded(Ok(()));
                }
                Err(e) => return loaded(Err(e)),
            },
            (Ok(Ask::Phrase { pcm, reply }), Some((model, _))) => {
                let _ = reply.send(hear(model, &pcm));
            }
            // Модели нет: ответа не будет, и ждущий узнаёт об этом сразу.
            (Ok(Ask::Phrase { .. }), None) => {}
        }
    }
}

struct Model {
    encoder: Session,
    decoder: Session,
    joiner: Session,
    tokens: Vec<Box<str>>,
    mel: LogMel,
}

impl Model {
    fn load(files: &SpareFiles, threads: usize) -> Result<Self, EarError> {
        let open = |name: &str, n| session(&files.runtime, &files.model.join(name), n);
        let tokens: Vec<Box<str>> = std::fs::read_to_string(files.model.join(TOKENS))
            .map_err(|_| EarError::Backend("второй слух: нет tokens.txt"))?
            .lines()
            .map(|l| l.rsplit_once(' ').map_or(l, |(t, _)| t).into())
            .collect();
        if tokens.last().map(AsRef::as_ref) != Some("<blk>") {
            return Err(EarError::Backend("второй слух: чужой tokens.txt"));
        }
        Ok(Self {
            encoder: open(ENCODER, threads)?,
            decoder: open(DECODER, 1)?,
            joiner: open(JOINER, 1)?,
            tokens,
            mel: LogMel::new(),
        })
    }

    /// Текст отрезка.
    fn text(&mut self, pcm: &[i16]) -> Result<Box<str>, EarError> {
        let (features, frames) = self.mel.compute(pcm);
        if frames == 0 {
            return Ok("".into());
        }
        let ids = self.ids(features, frames).map_err(|_| FAIL)?;
        let pieces: String = ids
            .iter()
            .filter_map(|&i| self.tokens.get(i))
            .map(AsRef::as_ref)
            .collect();
        Ok(pieces.replace('▁', " ").trim().into())
    }

    /// Жадный разбор RNNT: на каждом кадре лучшая буква, пока модель не скажет «дальше».
    fn ids(&mut self, features: Vec<f32>, frames: usize) -> ort::Result<Vec<usize>> {
        let blank = self.tokens.len() - 1;
        let length = i64::try_from(frames).unwrap_or(i64::MAX);
        let encoded = self.encoder.run(ort::inputs![
            "audio_signal" => Tensor::from_array(([1, MELS, frames], features))?,
            "length" => Tensor::from_array(([1usize], vec![length]))?,
        ])?;
        let (shape, sound) = encoded["encoded"].try_extract_tensor::<f32>()?;
        let steps = usize::try_from(shape[2]).unwrap_or(0);
        let mut state = Predictor::start();
        let mut said = state.after(&mut self.decoder, blank)?;
        let mut ids = Vec::new();
        for t in 0..steps {
            // Память идёт «признак за признаком»: кадр собирается через шаг.
            let frame: Vec<f32> = sound.iter().skip(t).step_by(steps).copied().collect();
            let frame = Tensor::from_array(([1, frame.len(), 1], frame))?;
            for _ in 0..PER_FRAME {
                let joint = self
                    .joiner
                    .run(ort::inputs!["enc" => &frame, "dec" => &said])?;
                let (_, scores) = joint["joint"].try_extract_tensor::<f32>()?;
                let best = scores
                    .iter()
                    .enumerate()
                    .max_by(|a, b| a.1.total_cmp(b.1))
                    .map_or(blank, |(i, _)| i);
                if best == blank {
                    break;
                }
                ids.push(best);
                said = state.after(&mut self.decoder, best)?;
            }
        }
        Ok(ids)
    }
}

/// Память предсказателя о сказанных буквах.
struct Predictor {
    h: Vec<f32>,
    c: Vec<f32>,
}

impl Predictor {
    fn start() -> Self {
        Self {
            h: vec![0.0; HIDDEN],
            c: vec![0.0; HIDDEN],
        }
    }

    /// Учесть букву и получить ожидание следующей.
    fn after(&mut self, decoder: &mut Session, id: usize) -> ort::Result<Tensor<f32>> {
        let id = i32::try_from(id).unwrap_or(0);
        let cell = |v: &mut Vec<f32>| Tensor::from_array(([1, 1, HIDDEN], std::mem::take(v)));
        let out = decoder.run(ort::inputs![
            "x" => Tensor::from_array(([1usize, 1], vec![id]))?,
            "unused_x_len.1" => Tensor::from_array(([1usize], vec![1_i32]))?,
            "h.1" => cell(&mut self.h)?,
            "c.1" => cell(&mut self.c)?,
        ])?;
        self.h = out["h"].try_extract_tensor::<f32>()?.1.to_vec();
        self.c = out["c"].try_extract_tensor::<f32>()?.1.to_vec();
        let dec = out["dec"].try_extract_tensor::<f32>()?.1.to_vec();
        Tensor::from_array(([1, HIDDEN, 1], dec))
    }
}

#[cfg(test)]
mod tests;
