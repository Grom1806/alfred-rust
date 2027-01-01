//! WASAPI: захват микрофона и вывод на динамик. Общий режим, событийный (без опроса).
//!
//! Каждый поток владеет своими COM-объектами целиком (COM поднимается в самом потоке),
//! поэтому между потоками ходят только дескрипторы событий. Ожидание — `WaitForMultipleObjects`
//! по событиям «пакет готов», «данные есть» и «выход»; таймаут 1 с нужен лишь на случай
//! пропавшего устройства и даёт ≤1 пробуждение/с в покое.
//!
//! Этот файл проверен только типами (облачная Linux-сборка): на реальном устройстве не запускался.

use std::sync::Arc;
use std::sync::mpsc::{SyncSender, sync_channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use ::windows::Win32::Foundation::{
    CloseHandle, E_ACCESSDENIED, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use ::windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
    AUDCLNT_STREAMFLAGS_LOOPBACK, AUDCLNT_STREAMOPTIONS_NONE, AudioCategory_Communications,
    AudioClientProperties, EDataFlow, ERole, IAudioCaptureClient, IAudioClient, IAudioClient2,
    IAudioRenderClient, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, WAVEFORMATEX,
    WAVEFORMATEXTENSIBLE, eCapture, eCommunications, eConsole, eRender,
};
use ::windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree};
use ::windows::Win32::System::Threading::{
    CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects,
};
use ::windows::core::{Interface, PCWSTR};

use super::uia::ComGuard;
use crate::audio::{AudioError, MicPipeline, PlayQueue, RenderFeeder};
use crate::echo::Echo;
use crate::resample::{DeviceFormat, SampleFormat};

/// Таймаут ожидания, мс: страховка от пропавшего устройства.
const GUARD_MS: u32 = 1000;
/// Пауза между потерей динамика и открытием следующего, мс.
const SETTLE_MS: u32 = 100;
/// Как часто искать динамик, когда его нет, мс.
const REOPEN_MS: u32 = 1000;
/// Как часто узнавать, не выбран ли в системе другой микрофон.
const MOVED_EVERY: Duration = Duration::from_secs(5);
/// `WAVE_FORMAT_EXTENSIBLE`.
const TAG_EXTENSIBLE: u16 = 0xFFFE;

/// Событие Win32, закрывается при выходе.
struct Event(HANDLE);

// SAFETY: дескриптор события можно использовать из любых потоков (`SetEvent`, ожидание);
// закрывается только в `Drop` единственного владельца-`Arc`.
unsafe impl Send for Event {}
// SAFETY: см. выше; все операции над событием потокобезопасны по определению ядра.
unsafe impl Sync for Event {}

impl Event {
    fn new(manual_reset: bool) -> Result<Self, AudioError> {
        // SAFETY: атрибутов и имени нет; параметры допустимы; дескриптор берёт во владение `Event`.
        let h = unsafe { CreateEventW(None, manual_reset, false, PCWSTR::null()) }
            .map_err(os("CreateEventW"))?;
        Ok(Self(h))
    }

    fn set(&self) {
        // SAFETY: дескриптор живой, пока жив `self`. Ошибку сделать нечем.
        unsafe {
            let _ = SetEvent(self.0);
        }
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: дескриптор получен от `CreateEventW` и закрывается ровно один раз.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// Результат ожидания событий.
enum Woke {
    /// Сработало событие с этим номером.
    Event(usize),
    /// Вышел таймаут.
    Timeout,
    /// Ожидание сломалось.
    Failed,
}

fn wait(handles: &[HANDLE], ms: u32) -> Woke {
    // SAFETY: дескрипторы принадлежат событиям, которые живут дольше вызова.
    let r = unsafe { WaitForMultipleObjects(handles, false, ms) };
    if r == WAIT_TIMEOUT {
        return Woke::Timeout;
    }
    let idx = r.0.wrapping_sub(WAIT_OBJECT_0.0) as usize;
    if idx < handles.len() {
        Woke::Event(idx)
    } else {
        Woke::Failed
    }
}

/// Перевод ошибки COM в [`AudioError`] с названием шага.
fn os(stage: &'static str) -> impl FnOnce(::windows::core::Error) -> AudioError {
    move |e| {
        if e.code() == E_ACCESSDENIED {
            return AudioError::Denied;
        }
        AudioError::Os {
            stage,
            code: e.code().0.cast_unsigned(),
        }
    }
}

/// Рабочий поток звука с событиями «разбудить» и «выйти».
pub(crate) struct Worker {
    wake: Arc<Event>,
    quit: Arc<Event>,
    thread: Option<JoinHandle<()>>,
}

impl Worker {
    /// Запустить поток; `body` работает уже с поднятым COM и сообщает о готовности через канал.
    fn spawn<F>(name: &str, body: F) -> Result<Self, AudioError>
    where
        F: FnOnce(&Event, &Event, &SyncSender<Result<(), AudioError>>) + Send + 'static,
    {
        let wake = Arc::new(Event::new(false)?);
        let quit = Arc::new(Event::new(true)?);
        let (tx, rx) = sync_channel::<Result<(), AudioError>>(1);
        let (w, q) = (Arc::clone(&wake), Arc::clone(&quit));
        let thread = std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                let Some(_com) = ComGuard::init() else {
                    let _ = tx.send(Err(AudioError::Os {
                        stage: "CoInitializeEx",
                        code: 0,
                    }));
                    return;
                };
                body(&w, &q, &tx);
            })
            .map_err(|_| AudioError::Os {
                stage: "thread",
                code: 0,
            })?;
        let mut me = Self {
            wake,
            quit,
            thread: Some(thread),
        };
        match rx.recv() {
            Ok(Ok(())) => Ok(me),
            Ok(Err(e)) => {
                me.quit();
                Err(e)
            }
            Err(_) => {
                me.quit();
                Err(AudioError::Os {
                    stage: "thread",
                    code: 0,
                })
            }
        }
    }

    /// Разбудить поток (новые данные или сброс).
    pub(crate) fn wake(&self) {
        self.wake.set();
    }

    /// Жив ли поток.
    pub(crate) fn is_running(&self) -> bool {
        self.thread.as_ref().is_some_and(|t| !t.is_finished())
    }

    /// Попросить выйти и дождаться. Идемпотентно.
    pub(crate) fn quit(&mut self) {
        self.quit.set();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.quit();
    }
}

/// Формат смешивания из системной памяти; освобождается `CoTaskMemFree`.
struct MixFormat(*mut WAVEFORMATEX);

impl Drop for MixFormat {
    fn drop(&mut self) {
        // SAFETY: указатель выдан `GetMixFormat` на владение вызывающего и освобождается один раз.
        unsafe { CoTaskMemFree(Some(self.0.cast_const().cast())) };
    }
}

impl MixFormat {
    fn parse(&self) -> Result<DeviceFormat, AudioError> {
        let p = self.0;
        // SAFETY: `GetMixFormat` вернул непустой указатель на валидный `WAVEFORMATEX`
        // (структура упакована, поэтому поля копируются по значению, ссылок не берём).
        let (tag, ch, rate, bits, cb) = unsafe {
            (
                (*p).wFormatTag,
                (*p).nChannels,
                (*p).nSamplesPerSec,
                (*p).wBitsPerSample,
                (*p).cbSize,
            )
        };
        let sub = if tag == TAG_EXTENSIBLE && usize::from(cb) >= 22 {
            // SAFETY: тег и `cbSize` подтверждают `WAVEFORMATEXTENSIBLE`; читаем поле по значению.
            Some(unsafe { (*p.cast::<WAVEFORMATEXTENSIBLE>()).SubFormat.data1 })
        } else {
            None
        };
        let sample = SampleFormat::from_wave(tag, bits, sub).ok_or(AudioError::Format)?;
        if ch == 0 || rate == 0 {
            return Err(AudioError::Format);
        }
        Ok(DeviceFormat {
            sample,
            channels: usize::from(ch),
            rate,
        })
    }
}

/// Устройство по умолчанию: роль «связь» (если просили) с откатом на «консоль».
fn default_device(flow: EDataFlow, communications: bool) -> Result<IMMDevice, AudioError> {
    // SAFETY: COM в потоке поднят; CLSID — константа системы, агрегации нет.
    let en: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
            .map_err(os("MMDeviceEnumerator"))?;
    let get = |role: ERole| {
        // SAFETY: `en` — живой объект; аргументы — допустимые перечисления.
        unsafe { en.GetDefaultAudioEndpoint(flow, role) }
    };
    if communications && let Ok(d) = get(eCommunications) {
        return Ok(d);
    }
    get(eConsole).map_err(|_| AudioError::NoDevice)
}

/// Открытый общий поток: клиент, формат смешивания и событие «буфер готов».
struct Opened {
    client: IAudioClient,
    fmt: DeviceFormat,
    ready: Event,
    /// Идентификатор устройства; `None` — система его не назвала.
    device: Option<Box<str>>,
}

/// Идентификатор устройства.
fn device_id(dev: &IMMDevice) -> Option<Box<str>> {
    // SAFETY: `dev` живой; строка выдана на владение, читается до освобождения и освобождается
    // один раз.
    unsafe {
        let raw = dev.GetId().ok()?;
        let id = raw.to_string().ok();
        CoTaskMemFree(Some(raw.0.cast_const().cast()));
        id.map(String::into_boxed_str)
    }
}

/// Система уже выбрала другое устройство по умолчанию (подключили наушники, а прежнее осталось).
/// Не удалось узнать — остаёмся на прежнем.
fn moved(o: &Opened, flow: EDataFlow, communications: bool) -> bool {
    left(o.device.as_deref(), flow, communications)
}

/// Устройство по умолчанию уже не `device`.
fn left(device: Option<&str>, flow: EDataFlow, communications: bool) -> bool {
    let now = default_device(flow, communications)
        .ok()
        .and_then(|d| device_id(&d));
    matches!((now.as_deref(), device), (Some(a), Some(b)) if a != b)
}

fn open_stream(flow: EDataFlow, communications: bool) -> Result<Opened, AudioError> {
    let dev = default_device(flow, communications)?;
    // SAFETY: `dev` живой; запрошенный интерфейс совпадает с типом результата.
    let client: IAudioClient = unsafe { dev.Activate(CLSCTX_ALL, None) }.map_err(os("Activate"))?;
    if communications {
        // Категория «связь» включает системное эхо- и шумоподавление, если они есть.
        // Лучшее усилие: отказ не ошибка (старые драйверы и Windows).
        if let Ok(c2) = client.cast::<IAudioClient2>() {
            let props = AudioClientProperties {
                cbSize: u32::try_from(size_of::<AudioClientProperties>()).unwrap_or(0),
                bIsOffload: false.into(),
                eCategory: AudioCategory_Communications,
                Options: AUDCLNT_STREAMOPTIONS_NONE,
            };
            // SAFETY: `props` лежит на стеке, `cbSize` верный; вызов до `Initialize`.
            let _ = unsafe { c2.SetClientProperties(&raw const props) };
        }
    }
    // SAFETY: клиент живой; указатель переходит во владение `MixFormat`.
    let mix = MixFormat(unsafe { client.GetMixFormat() }.map_err(os("GetMixFormat"))?);
    let fmt = mix.parse()?;
    let ready = Event::new(false)?;
    // SAFETY: формат валиден до конца вызова (`mix` жив), событие живёт дольше клиента
    // (хранится рядом в `Opened`, а клиент отпускается раньше — поля объявлены в этом порядке
    // и потоки выходят из `Opened` целиком). Буфер и период 0: система берёт стандартные.
    unsafe {
        client
            .Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
                0,
                0,
                mix.0,
                None,
            )
            .map_err(os("Initialize"))?;
        client
            .SetEventHandle(ready.0)
            .map_err(os("SetEventHandle"))?;
    }
    Ok(Opened {
        client,
        fmt,
        ready,
        device: device_id(&dev),
    })
}

/// Копия звука, уходящего в динамики по умолчанию.
struct Playback {
    client: IAudioClient,
    cap: IAudioCaptureClient,
    fmt: DeviceFormat,
    device: Option<Box<str>>,
}

/// Запас копии, сотни наносекунд (200 мс): её забирают вместе с микрофоном, своего события нет.
const PLAYBACK_BUFFER: i64 = 2_000_000;

impl Playback {
    fn open() -> Result<Self, AudioError> {
        let dev = default_device(eRender, false)?;
        // SAFETY: `dev` живой; запрошенный интерфейс совпадает с типом результата.
        let client: IAudioClient =
            unsafe { dev.Activate(CLSCTX_ALL, None) }.map_err(os("Activate"))?;
        // SAFETY: клиент живой; указатель переходит во владение `MixFormat`.
        let mix = MixFormat(unsafe { client.GetMixFormat() }.map_err(os("GetMixFormat"))?);
        let fmt = mix.parse()?;
        // SAFETY: формат валиден до конца вызова (`mix` жив); служба запрошена с типом результата
        // после `Initialize`; клиент принадлежит этому потоку.
        let cap = unsafe {
            client
                .Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    AUDCLNT_STREAMFLAGS_LOOPBACK,
                    PLAYBACK_BUFFER,
                    0,
                    mix.0,
                    None,
                )
                .map_err(os("Initialize"))?;
            let cap: IAudioCaptureClient = client.GetService().map_err(os("GetService"))?;
            client.Start().map_err(os("Start"))?;
            cap
        };
        Ok(Self {
            client,
            cap,
            fmt,
            device: device_id(&dev),
        })
    }

    /// Отдать накопившееся вычитателю. `false`: динамики пропали.
    fn drain(&self, echo: &mut Echo) -> bool {
        drain_packets(&self.cap, self.fmt, |bytes, frames, silent| {
            echo.played(bytes, frames, silent);
            true
        })
    }
}

impl Drop for Playback {
    fn drop(&mut self) {
        // SAFETY: клиент запущен этим потоком; ошибку остановки сделать нечем.
        let _ = unsafe { self.client.Stop() };
    }
}

/// Найти динамики и начать вычитать их звук. Динамиков нет: микрофон идёт как есть.
fn hear_playback(pipe: &mut MicPipeline) -> Option<Playback> {
    let p = Playback::open().ok();
    pipe.set_echo(p.as_ref().map(|p| Echo::new(p.fmt)));
    p
}

/// Запустить захват микрофона. `make` строит конвейер уже по формату устройства.
pub(crate) fn start_capture<F>(communications: bool, make: F) -> Result<Worker, AudioError>
where
    F: FnOnce(DeviceFormat) -> MicPipeline + Send + 'static,
{
    Worker::spawn("alfred-mic", move |_wake, quit, ready_tx| {
        let setup = open_stream(eCapture, communications).and_then(|o| {
            // SAFETY: клиент инициализирован; сервис запрошен с типом результата.
            let cap: IAudioCaptureClient =
                unsafe { o.client.GetService() }.map_err(os("GetService"))?;
            Ok((o, cap))
        });
        let (o, cap) = match setup {
            Ok(v) => v,
            Err(e) => {
                let _ = ready_tx.send(Err(e));
                return;
            }
        };
        let mut pipe = make(o.fmt);
        // SAFETY: клиент инициализирован и принадлежит этому потоку.
        if let Err(e) = unsafe { o.client.Start() } {
            let _ = ready_tx.send(Err(os("Start")(e)));
            return;
        }
        let _ = ready_tx.send(Ok(()));
        // У «связи» эхо убирает сама Windows.
        let echo = !communications && std::env::var_os("ALFRED_ECHO").is_none_or(|v| v != "0");
        let mut playback = echo.then(|| hear_playback(&mut pipe)).flatten();
        let handles = [quit.0, o.ready.0];
        let mut checked = Instant::now();
        loop {
            match wait(&handles, GUARD_MS) {
                Woke::Event(0) | Woke::Failed => break,
                // Живой микрофон шлёт пакеты и в тишине. Молчание значит, что устройство могло
                // пропасть, а событие о том не пришло: спрашиваем его сами.
                Woke::Event(_) | Woke::Timeout => {
                    if let (Some(p), Some(e)) = (&playback, pipe.echo())
                        && !p.drain(e)
                    {
                        // Новые динамики найдёт проверка ниже.
                        playback = None;
                    }
                    if !drain_capture(&cap, o.fmt, &mut pipe) {
                        break;
                    }
                }
            }
            // Подключили гарнитуру, а прежний микрофон остался: поток кончается, и владелец
            // открывает новый.
            if checked.elapsed() >= MOVED_EVERY {
                checked = Instant::now();
                if moved(&o, eCapture, communications) {
                    break;
                }
                if echo
                    && playback
                        .as_ref()
                        .is_none_or(|p| left(p.device.as_deref(), eRender, false))
                {
                    playback = hear_playback(&mut pipe);
                }
            }
        }
        // SAFETY: клиент запущен этим потоком; ошибку остановки сделать нечем.
        let _ = unsafe { o.client.Stop() };
    })
}

/// Забрать все готовые пакеты. `false` — устройство пропало или получатель закрыт.
fn drain_capture(cap: &IAudioCaptureClient, fmt: DeviceFormat, pipe: &mut MicPipeline) -> bool {
    drain_packets(cap, fmt, |bytes, frames, silent| {
        pipe.push(bytes, frames, silent)
    })
}

/// Отдать `take` каждый готовый пакет: байты, число кадров и «это тишина».
fn drain_packets(
    cap: &IAudioCaptureClient,
    fmt: DeviceFormat,
    mut take: impl FnMut(&[u8], usize, bool) -> bool,
) -> bool {
    loop {
        // SAFETY: `cap` живой; вызов без указателей.
        let Ok(n) = (unsafe { cap.GetNextPacketSize() }) else {
            return false;
        };
        if n == 0 {
            return true;
        }
        let mut data: *mut u8 = std::ptr::null_mut();
        let mut frames = 0u32;
        let mut flags = 0u32;
        // SAFETY: все выходные указатели — локальные переменные нужных типов.
        if unsafe { cap.GetBuffer(&raw mut data, &raw mut frames, &raw mut flags, None, None) }
            .is_err()
        {
            return false;
        }
        let count = frames as usize;
        let silent = flags & (AUDCLNT_BUFFERFLAGS_SILENT.0.cast_unsigned()) != 0 || data.is_null();
        let bytes: &[u8] = if silent {
            &[]
        } else {
            // SAFETY: WASAPI гарантирует `frames * block_align` читаемых байт до `ReleaseBuffer`;
            // срез не переживает этот блок.
            unsafe { std::slice::from_raw_parts(data, count * fmt.frame_bytes()) }
        };
        let alive = take(bytes, count, silent);
        // SAFETY: освобождаем ровно полученные кадры; `bytes` дальше не используется.
        let released = unsafe { cap.ReleaseBuffer(frames) }.is_ok();
        if !alive || !released {
            return false;
        }
    }
}

/// Открыть динамик по умолчанию: поток, служба вывода и размер буфера.
fn open_render(communications: bool) -> Result<(Opened, IAudioRenderClient, u32), AudioError> {
    let o = open_stream(eRender, communications)?;
    // SAFETY: клиент инициализирован; сервис запрошен с типом результата.
    let rc: IAudioRenderClient = unsafe { o.client.GetService() }.map_err(os("GetService"))?;
    // SAFETY: клиент инициализирован.
    let size = unsafe { o.client.GetBufferSize() }.map_err(os("GetBufferSize"))?;
    Ok((o, rc, size))
}

/// Запустить вывод на динамик: звук берётся из `queue` с частотой `src_rate`. Устройство пропало
/// (сняли наушники) — поток открывает новое по умолчанию и продолжает с того же места очереди.
pub(crate) fn start_render(
    communications: bool,
    src_rate: u32,
    queue: Arc<PlayQueue>,
) -> Result<Worker, AudioError> {
    Worker::spawn("alfred-speaker", move |wake, quit, ready_tx| {
        let mut opened = match open_render(communications) {
            Ok(v) => Some(v),
            Err(e) => {
                let _ = ready_tx.send(Err(e));
                return;
            }
        };
        let _ = ready_tx.send(Ok(()));
        loop {
            if let Some((o, rc, size)) = opened.take() {
                queue.found();
                let mut feeder = RenderFeeder::new(o.fmt, src_rate, Arc::clone(&queue));
                // Звук мог накопиться, пока устройства не было.
                wake.set();
                let end = render_loop(&o, &rc, size, communications, (wake, quit), &mut feeder);
                // SAFETY: останавливаем свой клиент; ошибку сделать нечем.
                let _ = unsafe { o.client.Stop() };
                match end {
                    End::Quit => return,
                    // Новое устройство уже готово: речь ждать не должна.
                    End::Moved => {}
                    // Windows меняет устройство по умолчанию не мгновенно, а сбойное не должно
                    // крутить цикл.
                    End::Lost => {
                        if !matches!(wait(&[quit.0], SETTLE_MS), Woke::Timeout) {
                            return;
                        }
                    }
                }
            }
            opened = open_render(communications).ok();
            if opened.is_none() {
                queue.discard();
                if !matches!(wait(&[quit.0], REOPEN_MS), Woke::Timeout) {
                    return;
                }
            }
        }
    })
}

/// Чем кончился цикл вывода.
#[derive(Clone, Copy, PartialEq, Eq)]
enum End {
    /// Попросили выйти.
    Quit,
    /// Устройство пропало или сменило формат.
    Lost,
    /// Система выбрала другое устройство; звук ещё не начат и цел в очереди.
    Moved,
}

/// Цикл вывода: в покое клиент остановлен и поток спит без таймаута.
fn render_loop(
    o: &Opened,
    rc: &IAudioRenderClient,
    size: u32,
    communications: bool,
    (wake, quit): (&Event, &Event),
    feeder: &mut RenderFeeder,
) -> End {
    let mut playing = false;
    loop {
        let handles = [quit.0, wake.0, o.ready.0];
        let (set, ms) = if playing {
            (&handles[..], GUARD_MS)
        } else {
            (&handles[..2], INFINITE)
        };
        match wait(set, ms) {
            Woke::Event(0) | Woke::Failed => return End::Quit,
            Woke::Event(1) => {
                if feeder.take_flush() {
                    feeder.clear();
                    if playing {
                        // SAFETY: свой клиент; Stop+Reset сбрасывают то, что уже в буфере устройства.
                        unsafe {
                            let _ = o.client.Stop();
                            let _ = o.client.Reset();
                        }
                        playing = false;
                    }
                }
                if !playing && !feeder.has_pending() {
                    // Новое устройство без остатка звука: старое своё уже не доиграет.
                    feeder.settle();
                }
                if !playing && feeder.has_pending() {
                    if moved(o, eRender, communications) {
                        return End::Moved;
                    }
                    // SAFETY: клиент остановлен этим потоком; Reset допустим только так.
                    let _ = unsafe { o.client.Reset() };
                    match pump(o, rc, size, feeder) {
                        // SAFETY: буфер предзаполнен, клиент свой.
                        Some(n) if n > 0 => match unsafe { o.client.Start() } {
                            Ok(()) => playing = true,
                            Err(_) => return End::Lost,
                        },
                        Some(_) => {}
                        None => return End::Lost,
                    }
                }
            }
            Woke::Event(_) => {
                let Some(written) = pump(o, rc, size, feeder) else {
                    return End::Lost;
                };
                if written == 0 && !feeder.has_pending() && padding(o) == Some(0) {
                    // Всё доиграно: останавливаем клиента и спим до новых данных.
                    // SAFETY: свой клиент.
                    let _ = unsafe { o.client.Stop() };
                    playing = false;
                    feeder.settle();
                }
            }
            // Пропавшее устройство событий не шлёт: играем, а оно молчит.
            Woke::Timeout => {
                if padding(o).is_none() {
                    return End::Lost;
                }
            }
        }
    }
}

/// Сколько кадров ещё в буфере устройства; `None` — устройство не отвечает.
fn padding(o: &Opened) -> Option<u32> {
    // SAFETY: клиент инициализирован.
    unsafe { o.client.GetCurrentPadding() }.ok()
}

/// Дописать в буфер устройства всё, что влезает и что есть. Возвращает записанные кадры;
/// `None` — устройство пропало.
fn pump(
    o: &Opened,
    rc: &IAudioRenderClient,
    size: u32,
    feeder: &mut RenderFeeder,
) -> Option<usize> {
    let free = size.saturating_sub(padding(o)?);
    if free == 0 {
        return Some(0);
    }
    // SAFETY: запрашиваем не больше свободного места; указатель действителен до ReleaseBuffer.
    let ptr = unsafe { rc.GetBuffer(free) }.ok()?;
    if ptr.is_null() {
        return None;
    }
    let len = free as usize * o.fmt.frame_bytes();
    // SAFETY: WASAPI выдал `free` кадров записи; срез живёт только до `ReleaseBuffer` ниже.
    let dst = unsafe { std::slice::from_raw_parts_mut(ptr, len) };
    let n = feeder.fill(dst);
    // Возвращаем только записанные кадры: остаток буфера не отдаём устройству.
    // SAFETY: `n ≤ free`; `dst` дальше не используется.
    let _ = unsafe { rc.ReleaseBuffer(u32::try_from(n).unwrap_or(0), 0) };
    Some(n)
}
