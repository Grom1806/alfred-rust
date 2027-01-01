//! Снимок одного окна для самопроверки шага: только в памяти, на диск ничего не пишется.
//!
//! `PrintWindow(PW_RENDERFULLCONTENT)`, а когда внутри окна черно (так бывает с `DirectX`) —
//! захват того же окна через `Windows.Graphics.Capture` ([`super::wgc`]). Поверх кладутся его же
//! меню и диалоги, каждое своим снимком ([`windows_over`]). Копии экрана нет, чтобы в кадр не
//! попало чужое окно. Не снимается: личное окно самого Альфреда ([`is_private`]), пустой кадр,
//! защищённый стол (UAC, блокировка), поле пароля в окне или в диалоге того же процесса, свёрнутое и
//! скрытое. Личные программы, почту, банки, пароли и переписку
//! раньше отсеивает вызывающий, по имени программы и заголовку.
//!
//! Дерево пустое или его нельзя читать (игра, холст, программа, которая от чтения раздувается): это
//! не отказ. Имён в таком окне нет, и без снимка мозг в нём слеп совсем, а набранный пароль любая
//! программа рисует точками.

use ::windows::Win32::Foundation::{HANDLE, HGLOBAL, HWND, RECT};
use ::windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS,
    DeleteDC, DeleteObject, HDC, SelectObject,
};
use ::windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatJpeg, GUID_WICPixelFormat24bppBGR,
    IWICImagingFactory, WICBitmapEncoderNoCache,
};
use ::windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
use ::windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;
use ::windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, STREAM_SEEK_END, STREAM_SEEK_SET,
};
use ::windows::Win32::System::StationsAndDesktops::{
    CloseDesktop, DESKTOP_CONTROL_FLAGS, DESKTOP_READOBJECTS, GetUserObjectInformationW,
    OpenInputDesktop, UOI_NAME,
};
use ::windows::Win32::System::Variant::VARIANT;
use ::windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, TreeScope_Descendants, UIA_IsPasswordPropertyId,
};
use ::windows::Win32::UI::WindowsAndMessaging::{
    GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
};

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant};

use alfred_desktop::{UiRect, WindowFrame};
use alfred_sight::{dark_inside, shrink};

use super::uia::ComGuard;
use super::windows::{is_cloaked, is_private, u64_to_hwnd, windows_over};
use crate::capture::{Layer, Shot, blank, stack};
use crate::tree_gate::Refusal;

/// Длинная сторона отправляемого снимка: больше модель сама уменьшит, а при меньшей обычный текст в
/// окне во весь экран 2560 уже не прочитать (23.12: верный список назван неверным).
const MAX_SIDE: usize = 1568;
/// Больше окна не бывает; выше — ошибка, а не картинка.
const HUGE: i32 = 8_192;

/// Окно и то, что лежит поверх него. `None` — снимать нельзя.
fn window_pixels(handle: u64) -> Option<Layer> {
    let hwnd = u64_to_hwnd(handle);
    if is_private(handle) || !normal_desktop() {
        return None;
    }
    // SAFETY: функции только читают состояние окна; чужой или закрытый дескриптор даёт «нет».
    let shown = unsafe { IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool() };
    if !shown || is_cloaked(hwnd) {
        return None;
    }
    let _com = ComGuard::init()?;
    if has_password(hwnd) || same_process(hwnd).into_iter().any(has_password) {
        return None;
    }
    let mut over = Vec::new();
    for w in windows_over(handle) {
        let top = u64_to_hwnd(w.handle);
        // Меню, которое программа рисует сама, о себе молчит: без него на снимке мозг не видел, что
        // его шаг уже открыл.
        if has_password(top) {
            return None;
        }
        over.push(w.handle);
    }
    let base = pixels_of(handle)?;
    // Снизу вверх. Закрывшееся тем временем окно в кадр просто не попадает.
    let over = over.into_iter().rev().filter_map(|top| {
        let part = visible_part(u64_to_hwnd(top))?;
        Some((pixels_of(top)?, part))
    });
    Some(stack(base, over))
}

/// Пиксели одного окна, уже проверенного вызывающим.
fn pixels_of(handle: u64) -> Option<Layer> {
    let rect = rect_of(u64_to_hwnd(handle))?;
    let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
    if !(1..=HUGE).contains(&w) || !(1..=HUGE).contains(&h) {
        return None;
    }
    let width = usize::try_from(w).ok()?;
    let pixels = seen_inside(handle, rect, width, print_in_worker(handle, w, h)?);
    let pixels = (!blank(&pixels)).then_some(pixels)?;
    // Окно успели изменить между снимком и замером: места на кадре уже не те.
    (rect_of(u64_to_hwnd(handle)) == Some(rect)).then_some(Layer {
        rect: ui_rect(rect),
        width,
        bgrx: pixels,
    })
}

fn ui_rect(r: RECT) -> UiRect {
    UiRect {
        left: r.left,
        top: r.top,
        right: r.right,
        bottom: r.bottom,
    }
}

/// Рамка окна, какой её видно.
pub(crate) fn seen_rect(handle: u64) -> Option<UiRect> {
    visible_part(u64_to_hwnd(handle))
}

/// Видимая часть окна: `GetWindowRect` считает и прозрачную полосу вокруг рамки, а на снимке она
/// чёрная.
fn visible_part(hwnd: HWND) -> Option<UiRect> {
    use ::windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
    let mut seen = RECT::default();
    // SAFETY: буфер это живой `RECT` ровно того размера, что передан; дескриптор любой.
    let ok = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&raw mut seen).cast(),
            u32::try_from(size_of::<RECT>()).ok()?,
        )
    };
    if ok.is_ok() {
        return Some(ui_rect(seen));
    }
    rect_of(hwnd).map(ui_rect)
}

/// Внутри черно — взять окно другим путём; не вышло или там тоже черно — остаётся прежний кадр.
/// Окну, которому второй путь не помог, какое-то время его не предлагаем: оно черно на самом деле.
fn seen_inside(handle: u64, rect: RECT, width: usize, printed: Vec<u8>) -> Vec<u8> {
    static USELESS: Mutex<Option<(u64, Instant)>> = Mutex::new(None);
    if !blank(&printed) && !dark_inside(&printed, width) {
        return printed;
    }
    let recent = USELESS.lock().ok().and_then(|u| *u);
    if recent.is_some_and(|(h, at)| h == handle && at.elapsed() < USELESS_FOR) {
        return printed;
    }
    let second = capture_in_worker(handle, rect)
        .filter(|p| !blank(p) && (blank(&printed) || !dark_inside(p, width)));
    second.unwrap_or_else(|| {
        if let Ok(mut useless) = USELESS.lock() {
            *useless = Some((handle, Instant::now()));
        }
        printed
    })
}

/// Сколько не пробуем второй путь у окна, которому он не помог.
const USELESS_FOR: Duration = Duration::from_secs(5);
/// Дольше снимок не ждём: зависшая программа или драйвер не должны вешать Альфреда.
const SHOT_WAIT: Duration = Duration::from_secs(2);

/// Снимает в отдельном потоке и ждёт не дольше [`SHOT_WAIT`]. Пока прошлый вызов этого пути
/// висит, новый не начинается: потоки не копятся.
fn in_worker(
    busy: &'static AtomicBool,
    name: &str,
    job: impl FnOnce() -> Option<Vec<u8>> + Send + 'static,
) -> Option<Vec<u8>> {
    if busy.swap(true, Ordering::AcqRel) {
        return None;
    }
    let (tx, rx) = mpsc::channel();
    let spawned = std::thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            let pixels = job();
            // Поток отпускает замок сам, когда вызов наконец вернулся.
            busy.store(false, Ordering::Release);
            let _ = tx.send(pixels);
        });
    if spawned.is_err() {
        busy.store(false, Ordering::Release);
        return None;
    }
    rx.recv_timeout(SHOT_WAIT).ok().flatten()
}

fn print_in_worker(handle: u64, w: i32, h: i32) -> Option<Vec<u8>> {
    static BUSY: AtomicBool = AtomicBool::new(false);
    in_worker(&BUSY, "alfred-printwindow", move || {
        let hwnd = u64_to_hwnd(handle);
        grab(w, h, |dc| {
            // SAFETY: `dc` живёт на время вызова; для чужого или закрытого окна вызов вернёт
            // «нет»; 2 = PW_RENDERFULLCONTENT.
            unsafe { PrintWindow(hwnd, dc, PRINT_WINDOW_FLAGS(2)).as_bool() }
        })
    })
}

fn capture_in_worker(handle: u64, rect: RECT) -> Option<Vec<u8>> {
    static BUSY: AtomicBool = AtomicBool::new(false);
    in_worker(&BUSY, "alfred-wgc", move || {
        super::wgc::grab(u64_to_hwnd(handle), rect)
    })
}

/// Кадр окна целиком, без уменьшения. С диалогом за его краем кадр шире самого окна.
pub(crate) fn window_frame(handle: u64) -> Option<WindowFrame> {
    window_pixels(handle)
}

/// Снять окно. `None` — проверить нельзя.
pub(crate) fn window_jpeg(handle: u64) -> Option<Shot> {
    let seen = window_pixels(handle)?;
    shot(&seen.bgrx, seen.width)
}

/// Пиксели BGRX шириной `width` снимком не больше [`MAX_SIDE`].
pub(crate) fn shot(pixels: &[u8], width: usize) -> Option<Shot> {
    let _com = ComGuard::init()?;
    let (bgr, width, height) = shrink(pixels, width, MAX_SIDE);
    let (width, height) = (u32::try_from(width).ok()?, u32::try_from(height).ok()?);
    Some(Shot {
        jpeg: encode(&bgr, width, height)?,
        width,
        height,
    })
}

/// Пиксели окна (BGRX, сверху вниз) и размер, только в памяти. Для проверки рисунка в окне, которое
/// открыл сам Альфред: холст вырезает вызывающий. Обычный стол и видимое окно, как у снимка шага;
/// пути съёмки те же: `PrintWindow`, а при чёрном кадре захват этого же окна. `None` — снять нельзя.
pub(crate) fn window_bgrx(handle: u64) -> Option<(Vec<u8>, i32, i32)> {
    let hwnd = u64_to_hwnd(handle);
    if is_private(handle) || !normal_desktop() {
        return None;
    }
    // SAFETY: функции только читают состояние окна; чужой или закрытый дескриптор даёт «нет».
    let shown = unsafe { IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool() };
    if !shown || is_cloaked(hwnd) {
        return None;
    }
    let rect = rect_of(hwnd)?;
    let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
    if !(1..=HUGE).contains(&w) || !(1..=HUGE).contains(&h) {
        return None;
    }
    let pixels = grab(w, h, |dc| {
        // SAFETY: `dc` живёт на время вызова, окно проверено выше; 2 = PW_RENDERFULLCONTENT.
        unsafe { PrintWindow(hwnd, dc, PRINT_WINDOW_FLAGS(2)).as_bool() }
    })?;
    let pixels = seen_inside(handle, rect, usize::try_from(w).ok()?, pixels);
    Some((pixels, w, h))
}

/// Обычный рабочий стол, а не защищённый (UAC, экран блокировки).
pub(crate) fn normal_desktop() -> bool {
    let mut name = [0u16; 64];
    // SAFETY: дескриптор стола закрывается здесь же; буфер и его размер в байтах согласованы.
    let ok = unsafe {
        let Ok(desk) = OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS)
        else {
            return false;
        };
        let ok = GetUserObjectInformationW(
            HANDLE(desk.0),
            UOI_NAME,
            Some(name.as_mut_ptr().cast()),
            u32::try_from(size_of_val(&name)).unwrap_or(0),
            None,
        )
        .is_ok();
        let _ = CloseDesktop(desk);
        ok
    };
    let end = name.iter().position(|&c| c == 0).unwrap_or(name.len());
    ok && String::from_utf16_lossy(&name[..end]).eq_ignore_ascii_case("default")
}

/// Столько верим, что пароля в окне нет. Искать его значит обойти всё дерево, а после шага мышью
/// окно снимается по нескольку раз в секунду.
const NO_PASSWORD_FOR: Duration = Duration::from_secs(1);
/// Больше окон у одного дела не бывает.
const CHECKED_MOST: usize = 16;
/// Столько раз с такой передышкой спрашиваем занятую программу, есть ли в её окне пароль.
const BUSY_TRIES: u32 = 4;
const BUSY_WAIT: Duration = Duration::from_millis(100);
/// Дольше не спрашиваем: одна попытка у незнакомого окна сама бывает обходом на секунды.
const BUSY_MOST: Duration = Duration::from_secs(1);

/// Есть ли в окне поле пароля.
fn has_password(hwnd: HWND) -> bool {
    static CHECKED: Mutex<Vec<(u64, Instant)>> = Mutex::new(Vec::new());
    let handle = super::windows::hwnd_to_u64(hwnd);
    let clean = |seen: &mut Vec<(u64, Instant)>| {
        seen.retain(|(_, at)| at.elapsed() < NO_PASSWORD_FOR);
        seen.iter().any(|(h, _)| *h == handle)
    };
    if CHECKED.lock().is_ok_and(|mut seen| clean(&mut seen)) {
        return false;
    }
    let found = finds_password(hwnd);
    if !found
        && let Ok(mut seen) = CHECKED.lock()
        && seen.len() < CHECKED_MOST
    {
        seen.push((handle, Instant::now()));
    }
    found
}

fn finds_password(hwnd: HWND) -> bool {
    let began = Instant::now();
    for _ in 0..BUSY_TRIES {
        match password_in(hwnd) {
            Err(Refusal::Busy | Refusal::Silent) => std::thread::sleep(BUSY_WAIT),
            // Дерево этого окна не читается никогда: такие окна показываем, так решил хозяин.
            Err(Refusal::Marked | Refusal::Partial) => return false,
            Ok(found) => return found,
        }
        if began.elapsed() > BUSY_MOST {
            break;
        }
    }
    // Программа так и не ответила, и пароль в её окне может быть.
    true
}

/// Одна попытка. Ошибка: прочитать окно не дали.
fn password_in(hwnd: HWND) -> Result<bool, Refusal> {
    // SAFETY: COM в потоке инициализирован вызывающим; все объекты локальны.
    let got =
        unsafe { CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }
            .map(|auto| {
                // Поиск потомка читает дерево так же, как полный запрос: идёт через ту же защиту.
                let handle = super::windows::hwnd_to_u64(hwnd);
                super::tree_guarded(&auto, handle, || unsafe {
                    let root = auto.ElementFromHandle(hwnd)?;
                    let what = auto
                        .CreatePropertyCondition(UIA_IsPasswordPropertyId, &VARIANT::from(true))?;
                    let found = root.FindFirst(TreeScope_Descendants, &what);
                    // Программа рисует поля сама: о пароле знает только её собственное описание.
                    // Описания у программы нет вовсе, значит обычный путь уже сказал всё, что о
                    // ней можно узнать.
                    let nothing = found.as_ref().is_err_and(|e| e.code().is_ok());
                    if nothing
                        && super::draws_itself(handle)
                        && let Some(own) = super::drawn_root(&auto, handle)?
                    {
                        return own.FindFirst(TreeScope_Descendants, &what);
                    }
                    found
                })
            });
    match got {
        Ok(Ok(Ok(_))) => Ok(true),
        // «Ничего не найдено» приходит пустым указателем при успешном коде. Ошибка значит другое:
        // окно сейчас не ответило, и пароль в нём может быть.
        Ok(Ok(Err(e))) | Err(e) => Ok(e.code().is_err()),
        Ok(Err(refused)) => Err(refused),
    }
}

/// Другие видимые окна того же процесса (диалоги поверх).
fn same_process(hwnd: HWND) -> Vec<HWND> {
    let mut own = 0u32;
    // SAFETY: чтение номера процесса окна; `own` живёт на время вызова.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&raw mut own)) };
    let mut all = Vec::new();
    super::windows::top_level_windows(&mut all);
    all.into_iter()
        .filter(|w| w.pid == own)
        .map(|w| u64_to_hwnd(w.handle))
        .filter(|&w| w != hwnd)
        .collect()
}

fn rect_of(hwnd: HWND) -> Option<RECT> {
    let mut rect = RECT::default();
    // SAFETY: `rect` живёт на время вызова.
    unsafe { GetWindowRect(hwnd, &raw mut rect) }.ok()?;
    Some(rect)
}

/// Нарисовать в свой 32-битный битмап (BGRX, сверху вниз) и забрать пиксели.
fn grab(w: i32, h: i32, draw: impl FnOnce(HDC) -> bool) -> Option<Vec<u8>> {
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: u32::try_from(size_of::<BITMAPINFOHEADER>()).ok()?,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let len = usize::try_from(w).ok()? * usize::try_from(h).ok()? * 4;
    // SAFETY: битмап и DC создаются и удаляются здесь; память битмапа длиной `len` читается,
    // пока он жив.
    unsafe {
        let dc = CreateCompatibleDC(None);
        if dc.is_invalid() {
            return None;
        }
        let mut bits: *mut core::ffi::c_void = core::ptr::null_mut();
        let made = CreateDIBSection(
            Some(dc),
            &raw const info,
            DIB_RGB_COLORS,
            &raw mut bits,
            None,
            0,
        );
        let out = match made {
            Ok(bmp) if !bits.is_null() => {
                let old = SelectObject(dc, bmp.into());
                let out =
                    draw(dc).then(|| core::slice::from_raw_parts(bits.cast::<u8>(), len).to_vec());
                SelectObject(dc, old);
                let _ = DeleteObject(bmp.into());
                out
            }
            Ok(bmp) => {
                let _ = DeleteObject(bmp.into());
                None
            }
            Err(_) => None,
        };
        let _ = DeleteDC(dc);
        out
    }
}

/// Готовые пиксели BGR картинкой, в память.
pub(crate) fn jpeg(bgr: &[u8], width: usize, height: usize) -> Option<Vec<u8>> {
    let _com = ComGuard::init()?;
    encode(bgr, u32::try_from(width).ok()?, u32::try_from(height).ok()?)
}

/// BGR в JPEG средствами Windows (WIC), в память.
fn encode(bgr: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    // SAFETY: COM инициализирован вызывающим; поток живёт в памяти и освобождается сам
    // (`true`); буфер `bgr` размером height*stride.
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let stream = CreateStreamOnHGlobal(HGLOBAL::default(), true).ok()?;
        let encoder = factory
            .CreateEncoder(&GUID_ContainerFormatJpeg, core::ptr::null())
            .ok()?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache).ok()?;
        let mut frame = None;
        encoder
            .CreateNewFrame(&raw mut frame, core::ptr::null_mut())
            .ok()?;
        let frame = frame?;
        frame.Initialize(None).ok()?;
        frame.SetSize(width, height).ok()?;
        let mut format = GUID_WICPixelFormat24bppBGR;
        frame.SetPixelFormat(&raw mut format).ok()?;
        if format != GUID_WICPixelFormat24bppBGR {
            return None;
        }
        frame.WritePixels(height, width * 3, bgr).ok()?;
        frame.Commit().ok()?;
        encoder.Commit().ok()?;
        let mut size = 0u64;
        stream.Seek(0, STREAM_SEEK_END, Some(&raw mut size)).ok()?;
        stream.Seek(0, STREAM_SEEK_SET, None).ok()?;
        let mut out = vec![0u8; usize::try_from(size).ok()?];
        let mut read = 0u32;
        stream
            .Read(
                out.as_mut_ptr().cast(),
                u32::try_from(size).ok()?,
                Some(&raw mut read),
            )
            .ok()
            .ok()?;
        (u64::from(read) == size).then_some(out)
    }
}
