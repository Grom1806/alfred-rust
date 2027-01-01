//! Вызовы Windows.Media.Ocr: картинка из байтов, движок по языку, слова с рамками.

use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use crate::fit::fit;
use crate::types::{OcrError, OcrLine, OcrResult, OcrWord, Rect};
use windows::Globalization::Language;
use windows::Graphics::Imaging::{BitmapDecoder, BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream};
use windows::core::HSTRING;

#[allow(clippy::needless_pass_by_value)] // используется как map_err(err)
fn err(e: windows::core::Error) -> OcrError {
    OcrError::Windows(e.to_string())
}

/// Языки, для которых в системе есть OCR (теги BCP-47).
pub fn available_languages() -> Result<Vec<String>, OcrError> {
    let list = OcrEngine::AvailableRecognizerLanguages().map_err(err)?;
    Ok(list
        .into_iter()
        .filter_map(|l| l.LanguageTag().ok().map(|t| t.to_string_lossy()))
        .collect())
}

fn engine(lang: Option<&str>) -> Result<OcrEngine, OcrError> {
    match lang {
        None => OcrEngine::TryCreateFromUserProfileLanguages().map_err(err),
        Some(tag) => {
            let l = Language::CreateLanguage(&HSTRING::from(tag)).map_err(err)?;
            if !OcrEngine::IsLanguageSupported(&l).map_err(err)? {
                return Err(OcrError::NoLanguage(tag.into()));
            }
            OcrEngine::TryCreateFromLanguage(&l).map_err(err)
        }
    }
}

fn decode(bytes: &[u8]) -> Result<SoftwareBitmap, OcrError> {
    let stream = InMemoryRandomAccessStream::new().map_err(err)?;
    let writer = DataWriter::CreateDataWriter(&stream).map_err(err)?;
    writer.WriteBytes(bytes).map_err(err)?;
    writer.StoreAsync().map_err(err)?.join().map_err(err)?;
    writer.DetachStream().map_err(err)?;
    stream.Seek(0).map_err(err)?;
    let dec = BitmapDecoder::CreateAsync(&stream)
        .map_err(err)?
        .join()
        .map_err(err)?;
    let bmp = dec
        .GetSoftwareBitmapAsync()
        .map_err(err)?
        .join()
        .map_err(err)?;
    // OCR любит Bgra8/Gray8; приводим к Bgra8, если формат другой.
    if bmp.BitmapPixelFormat().map_err(err)? == BitmapPixelFormat::Bgra8 {
        Ok(bmp)
    } else {
        SoftwareBitmap::Convert(&bmp, BitmapPixelFormat::Bgra8).map_err(err)
    }
}

/// Распознать PNG/JPEG из байтов. `lang` = None: языки профиля пользователя.
pub fn recognize(bytes: &[u8], lang: Option<&str>) -> Result<OcrResult, OcrError> {
    read(&engine(lang)?, &decode(bytes)?)
}

/// Общий срок на все языки: зависший движок не держит вызывающего.
const DEADLINE: Duration = Duration::from_secs(1);

/// Задание потоку одного языка.
struct Job {
    bgra: Arc<[u8]>,
    width: i32,
    height: i32,
    reply: mpsc::Sender<(usize, Result<OcrResult, OcrError>)>,
}

/// Поток языка держит свой движок тёплым. Движок не создался — поток выходит, и отправка ему
/// не удаётся. Очередь на одно задание: занятый зависшим вызовом язык просто пропускается.
fn worker(at: usize, tag: String) -> Option<SyncSender<Job>> {
    let (tx, rx) = mpsc::sync_channel::<Job>(1);
    std::thread::Builder::new()
        .name("alfred-ocr".into())
        .spawn(move || {
            let Ok(eng) = engine(Some(&tag)) else {
                return;
            };
            for job in rx {
                let got = bitmap(&job.bgra, job.width, job.height).and_then(|b| read(&eng, &b));
                let _ = job.reply.send((at, got));
            }
        })
        .ok()?;
    Some(tx)
}

/// Потоки установленных языков из русского, английского и немецкого; создаются один раз.
static WORKERS: LazyLock<Vec<SyncSender<Job>>> = LazyLock::new(|| {
    let installed = available_languages().unwrap_or_default();
    ["ru", "en", "de"]
        .iter()
        .filter_map(|want| {
            installed.iter().find(|t| {
                t.split('-')
                    .next()
                    .is_some_and(|p| p.eq_ignore_ascii_case(want))
            })
        })
        .enumerate()
        .filter_map(|(at, tag)| worker(at, tag.clone()))
        .collect()
});

fn bitmap(bgra: &[u8], width: i32, height: i32) -> Result<SoftwareBitmap, OcrError> {
    let writer = DataWriter::new().map_err(err)?;
    writer.WriteBytes(bgra).map_err(err)?;
    let buffer = writer.DetachBuffer().map_err(err)?;
    SoftwareBitmap::CreateCopyFromBuffer(&buffer, BitmapPixelFormat::Bgra8, width, height)
        .map_err(err)
}

/// Распознать пиксели BGRA (`width`×`height`, альфа 255) установленными движками из русского,
/// английского и немецкого, одновременно, и слить по словам. Язык с ошибкой или не успевший
/// за общий срок пропускается. Картинка больше предела движка уменьшается, рамки — в пикселях
/// исходной. `NoLanguage`: ни одного языка нет.
pub fn recognize_bgra(bgra: &[u8], width: i32, height: i32) -> Result<Vec<OcrLine>, OcrError> {
    let size = |v: i32| usize::try_from(v).unwrap_or(0);
    let limit = usize::try_from(OcrEngine::MaxImageDimension().map_err(err)?).unwrap_or(0);
    let (pixels, w, h, factor) = fit(bgra, size(width), size(height), limit)
        .ok_or_else(|| OcrError::Windows("неподходящий размер картинки".into()))?;
    let (w, h) = (i32::try_from(w).unwrap_or(0), i32::try_from(h).unwrap_or(0));
    let pixels: Arc<[u8]> = pixels.into();
    if WORKERS.is_empty() {
        return Err(OcrError::NoLanguage("ru, en, de".into()));
    }
    let (reply, answers) = mpsc::channel();
    for worker in WORKERS.iter() {
        let _ = worker.try_send(Job {
            bgra: Arc::clone(&pixels),
            width: w,
            height: h,
            reply: reply.clone(),
        });
    }
    drop(reply);
    let until = Instant::now() + DEADLINE;
    let mut results = Vec::new();
    let mut failed = None;
    while let Ok((at, got)) = answers.recv_timeout(until.saturating_duration_since(Instant::now()))
    {
        match got {
            Ok(r) => results.push((at, r)),
            Err(e) => failed = Some(e),
        }
    }
    if results.is_empty() {
        return Err(failed.unwrap_or_else(|| OcrError::Windows("не успели прочитать".into())));
    }
    results.sort_by_key(|&(at, _)| at);
    let mut lines = crate::merge(results.into_iter().map(|(_, r)| r).collect());
    let k = f64::from(u32::try_from(factor).unwrap_or(1));
    let back = |r: &mut Rect| {
        *r = Rect {
            x: r.x * k,
            y: r.y * k,
            w: r.w * k,
            h: r.h * k,
        };
    };
    for line in &mut lines {
        back(&mut line.rect);
        line.words.iter_mut().for_each(|word| back(&mut word.rect));
    }
    Ok(lines)
}

fn read(eng: &OcrEngine, bmp: &SoftwareBitmap) -> Result<OcrResult, OcrError> {
    let res = eng.RecognizeAsync(bmp).map_err(err)?.join().map_err(err)?;
    let mut lines = Vec::new();
    for l in res.Lines().map_err(err)? {
        let mut words = Vec::new();
        for w in l.Words().map_err(err)? {
            let r = w.BoundingRect().map_err(err)?;
            words.push(OcrWord {
                text: w.Text().map_err(err)?.to_string_lossy(),
                rect: Rect {
                    x: f64::from(r.X),
                    y: f64::from(r.Y),
                    w: f64::from(r.Width),
                    h: f64::from(r.Height),
                },
            });
        }
        if let Some(line) = OcrLine::from_words(words) {
            lines.push(line);
        }
    }
    let language = eng
        .RecognizerLanguage()
        .and_then(|l| l.LanguageTag())
        .map_or_else(|_| String::new(), |t| t.to_string_lossy());
    Ok(OcrResult { language, lines })
}
