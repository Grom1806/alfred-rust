//! Колонки: общий режим Windows, она сама подгоняет частоту записи под звуковую карту.

use std::mem::size_of;

use windows::Win32::Media::Audio::{
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, AUDCLNT_STREAMOPTIONS_NONE, AudioCategory_Media,
    AudioClientProperties, IAudioClient, IAudioClient2, IAudioRenderClient, IMMDevice,
    IMMDeviceEnumerator, MMDeviceEnumerator, WAVEFORMATEX, eConsole, eRender,
};
use windows::Win32::Media::Multimedia::WAVE_FORMAT_IEEE_FLOAT;
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree};
use windows::core::Interface;

use super::super::{Result, What};
use crate::sound::Frame;

/// Открытые колонки.
pub(super) struct Speaker {
    client: IAudioClient,
    render: IAudioRenderClient,
    /// Сколько мигов помещается в очередь.
    size: u32,
    pub(super) rate: u32,
    device: Option<Box<str>>,
    on: bool,
}

impl Speaker {
    /// Открыть то, что хозяин выбрал в Windows, для звука с такой частотой.
    pub(super) fn open(rate: u32) -> Result<Self> {
        const QUEUE: i64 = 2_000_000;
        let device = current()?;
        let format = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_IEEE_FLOAT as u16,
            nChannels: 2,
            nSamplesPerSec: rate,
            nAvgBytesPerSec: rate * size_of::<Frame>() as u32,
            nBlockAlign: size_of::<Frame>() as u16,
            wBitsPerSample: 32,
            cbSize: 0,
        };
        // SAFETY: устройство живо, описания лежат здесь же до конца вызовов.
        unsafe {
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None).what("колонки")?;
            if let Ok(named) = client.cast::<IAudioClient2>() {
                // Windows узнаёт, что это запись, а не звонок, и во время звонка делает её тише.
                let kind = AudioClientProperties {
                    cbSize: size_of::<AudioClientProperties>() as u32,
                    bIsOffload: false.into(),
                    eCategory: AudioCategory_Media,
                    Options: AUDCLNT_STREAMOPTIONS_NONE,
                };
                let _ = named.SetClientProperties(&raw const kind);
            }
            let turned =
                AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
            client
                .Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    turned,
                    QUEUE,
                    0,
                    &raw const format,
                    None,
                )
                .what("колонки")?;
            Ok(Self {
                size: client.GetBufferSize().what("колонки")?,
                render: client.GetService().what("колонки")?,
                client,
                rate,
                device: name(&device),
                on: false,
            })
        }
    }

    /// Сколько мигов уже отдано, но ещё не прозвучало.
    pub(super) fn queued(&self) -> Result<u32> {
        // SAFETY: колонки открыты.
        unsafe { self.client.GetCurrentPadding() }.what("колонки")
    }

    /// Отдать звук; лишнего, чем помещается в очередь, давать нельзя.
    pub(super) fn write(&self, frames: &[Frame]) -> Result<()> {
        let room = self.size.saturating_sub(self.queued()?);
        let count = (frames.len() as u32).min(room);
        if count == 0 {
            return Ok(());
        }
        // SAFETY: Windows выдаёт место ровно под `count` мигов по два дробных отсчёта, столько и
        // копируется; место возвращается тем же числом.
        unsafe {
            let place = self.render.GetBuffer(count).what("колонки")?;
            let bytes = count as usize * size_of::<Frame>();
            std::ptr::copy_nonoverlapping(frames.as_ptr().cast::<u8>(), place, bytes);
            self.render.ReleaseBuffer(count, 0).what("колонки")
        }
    }

    /// Начать играть то, что в очереди.
    pub(super) fn start(&mut self) -> Result<()> {
        if !self.on {
            // SAFETY: колонки открыты.
            unsafe { self.client.Start() }.what("колонки")?;
            self.on = true;
        }
        Ok(())
    }

    /// Замолчать и выбросить очередь.
    pub(super) fn stop(&mut self) {
        // SAFETY: колонки открыты; остановка остановленного ничего не меняет.
        unsafe {
            let _ = self.client.Stop();
            let _ = self.client.Reset();
        }
        self.on = false;
    }

    /// Хозяин выбрал другие колонки или надел наушники.
    pub(super) fn is_moved(&self) -> bool {
        let now = current().ok().and_then(|device| name(&device));
        matches!((&now, &self.device), (Some(now), Some(ours)) if now != ours)
    }
}

/// Колонки, выбранные в Windows.
fn current() -> Result<IMMDevice> {
    // SAFETY: COM в этом потоке поднят, вид объекта известен заранее.
    unsafe {
        let all: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).what("колонки")?;
        all.GetDefaultAudioEndpoint(eRender, eConsole)
            .what("колонки")
    }
}

fn name(device: &IMMDevice) -> Option<Box<str>> {
    // SAFETY: строку Windows отдаёт во владение: читаем и освобождаем один раз.
    unsafe {
        let raw = device.GetId().ok()?;
        let name = raw.to_string().ok();
        CoTaskMemFree(Some(raw.0.cast_const().cast()));
        name.map(String::into_boxed_str)
    }
}
