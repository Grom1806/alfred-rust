//! Чтение записи: файл любого вида, который знает Windows, превращается в звук для двух ушей.

use std::path::Path;

use windows::Win32::Media::MediaFoundation::{
    IMFMediaType, IMFSample, IMFSourceReader, MF_MT_AUDIO_BITS_PER_SAMPLE,
    MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE,
    MF_PD_DURATION, MF_SOURCE_READER_ALL_STREAMS, MF_SOURCE_READER_FIRST_AUDIO_STREAM,
    MF_SOURCE_READER_MEDIASOURCE, MF_SOURCE_READERF_ENDOFSTREAM, MF_SOURCE_READERF_ERROR,
    MF_VERSION, MFAudioFormat_Float, MFAudioFormat_PCM, MFCreateMediaType,
    MFCreateSourceReaderFromURL, MFMediaType_Audio, MFSTARTUP_LITE, MFShutdown, MFStartup,
};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::core::GUID;

use super::super::{Result, SysError, What, files};
use crate::sound::Frame;

/// Сотен наносекунд в секунде: в них Windows меряет время записи.
const TICKS: f64 = 1e7;

/// Разрешение читать записи в этом потоке; кончается вместе с ним.
pub(super) struct Media;

impl Media {
    pub(super) fn open() -> Result<Self> {
        // SAFETY: COM в потоке уже поднят; пара к этому вызову в `Drop`.
        unsafe { MFStartup(MF_VERSION, MFSTARTUP_LITE) }.what("чтение записей")?;
        Ok(Self)
    }
}

impl Drop for Media {
    fn drop(&mut self) {
        // SAFETY: пара к `MFStartup` из `open`. Ошибка при выходе ничего не меняет.
        let _ = unsafe { MFShutdown() };
    }
}

/// Открытая запись.
pub(super) struct Reader {
    source: IMFSourceReader,
    /// Мигов звука в секунде.
    pub(super) rate: u32,
    /// Длина в секундах; ноль, если файл её не знает.
    pub(super) secs: f32,
    channels: usize,
    /// Дробные отсчёты или целые по шестнадцать бит.
    float: bool,
    /// До этого места звук пропускается: файл перематывается не точно, а до ближайшей своей метки.
    skip_to: Option<i64>,
}

impl Reader {
    pub(super) fn open(path: &Path) -> Result<Self> {
        let url = files::wide(path);
        let every = MF_SOURCE_READER_ALL_STREAMS.0 as u32;
        let first = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
        // SAFETY: строка пути жива до конца вызова, остальное передаётся по значению.
        unsafe {
            let reader = MFCreateSourceReaderFromURL(&url, None).what("запись")?;
            reader.SetStreamSelection(every, false).what("запись")?;
            reader.SetStreamSelection(first, true).what("запись")?;
            let float = ask_for(&reader, &MFAudioFormat_Float, 32);
            if float.is_err() {
                ask_for(&reader, &MFAudioFormat_PCM, 16).what("запись")?;
            }
            let format = reader.GetCurrentMediaType(first).what("запись")?;
            let rate = format
                .GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)
                .what("запись")?;
            let channels = format.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS).what("запись")?;
            Ok(Self {
                secs: length(&reader).unwrap_or(0.0),
                rate: rate.clamp(4_000, 384_000),
                channels: channels.clamp(1, 32) as usize,
                float: float.is_ok(),
                source: reader,
                skip_to: None,
            })
        }
    }

    /// Встать на эту секунду.
    pub(super) fn seek(&mut self, secs: f32) -> Result<()> {
        let at = (f64::from(secs.max(0.0)) * TICKS) as i64;
        let place = PROPVARIANT::from(at);
        // SAFETY: место передаётся записью нужного вида, она жива до конца вызова.
        unsafe {
            self.source
                .SetCurrentPosition(&GUID::zeroed(), &raw const place)
        }
        .what("перемотка")?;
        self.skip_to = Some(at);
        Ok(())
    }

    /// Прочитать следующий кусок в конец `into`. `false`: запись кончилась.
    pub(super) fn next(&mut self, into: &mut Vec<Frame>) -> Result<bool> {
        let first = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
        let (mut flags, mut time, mut sample) = (0_u32, 0_i64, None);
        // SAFETY: все ответы пишутся в живые переменные этой функции.
        unsafe {
            self.source.ReadSample(
                first,
                0,
                None,
                Some(&raw mut flags),
                Some(&raw mut time),
                Some(&raw mut sample),
            )
        }
        .what("чтение записи")?;
        let was = into.len();
        if let Some(sample) = sample {
            self.unpack(&sample, into)?;
        }
        if let Some(to) = self.skip_to {
            let early = (to - time) as f64 / TICKS * f64::from(self.rate);
            let early = early.max(0.0) as usize;
            let new = into.len() - was;
            into.drain(was..was + early.min(new));
            if early < new {
                self.skip_to = None;
            }
        }
        if flags & MF_SOURCE_READERF_ERROR.0 as u32 != 0 {
            let source = windows::core::Error::from(windows::Win32::Foundation::E_FAIL);
            return Err(SysError {
                what: "чтение записи",
                source,
            });
        }
        Ok(flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 == 0)
    }

    fn unpack(&self, sample: &IMFSample, into: &mut Vec<Frame>) -> Result<()> {
        // SAFETY: память куска заперта на время чтения, её длину называет сама Windows; байты
        // копируются по одному отсчёту, поэтому выравнивание не важно.
        unsafe {
            let buffer = sample.ConvertToContiguousBuffer().what("чтение записи")?;
            let (mut data, mut long) = (std::ptr::null_mut(), 0_u32);
            buffer
                .Lock(&raw mut data, None, Some(&raw mut long))
                .what("чтение записи")?;
            let bytes = std::slice::from_raw_parts(data.cast_const(), long as usize);
            if self.float {
                spread(bytes, self.channels, into, f32::from_le_bytes);
            } else {
                spread(bytes, self.channels, into, |two: [u8; 2]| {
                    f32::from(i16::from_le_bytes(two)) / 32_768.0
                });
            }
            buffer.Unlock().what("чтение записи")
        }
    }
}

/// Разложить отсчёты на два уха. Одноголосая запись идёт в оба, у многоголосой берутся первые два
/// канала и середина, в которой обычно голос.
fn spread<const N: usize>(
    bytes: &[u8],
    channels: usize,
    into: &mut Vec<Frame>,
    read: impl Fn([u8; N]) -> f32,
) {
    let at = |frame: &[u8], n: usize| {
        let from = n * N;
        frame
            .get(from..from + N)
            .and_then(|part| part.try_into().ok())
            .map_or(0.0, &read)
    };
    into.extend(bytes.chunks_exact(channels * N).map(|frame| {
        let left = at(frame, 0);
        match channels {
            1 => [left, left],
            2 => [left, at(frame, 1)],
            _ => {
                let middle = at(frame, 2) * 0.7;
                [
                    (left + middle).clamp(-1.0, 1.0),
                    (at(frame, 1) + middle).clamp(-1.0, 1.0),
                ]
            }
        }
    }));
}

/// Попросить звук в таком виде.
///
/// # Safety
/// Чтение записей поднято в этом потоке.
unsafe fn ask_for(reader: &IMFSourceReader, kind: &GUID, bits: u32) -> windows::core::Result<()> {
    // SAFETY: описание создаётся здесь же и живо до конца вызова; ответов в чужую память нет.
    unsafe {
        let format: IMFMediaType = MFCreateMediaType()?;
        format.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        format.SetGUID(&MF_MT_SUBTYPE, kind)?;
        format.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, bits)?;
        reader.SetCurrentMediaType(MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32, None, &format)
    }
}

fn length(reader: &IMFSourceReader) -> Option<f32> {
    // SAFETY: чтение свойства открытой записи.
    let long = unsafe {
        reader.GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION)
    };
    let ticks = u64::try_from(&long.ok()?).ok()?;
    Some((ticks as f64 / TICKS) as f32)
}
