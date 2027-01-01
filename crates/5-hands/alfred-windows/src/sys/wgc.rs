//! Второй путь снимка одного окна: `Windows.Graphics.Capture`. Берёт то, что окно показало на
//! экране через DWM, поэтому видит `DirectX`, который `PrintWindow` отдаёт чёрным. В кадр попадает
//! только это окно: ни чужих окон, ни уведомлений. Дерево окна здесь не читается; запреты на съёмку
//! проверяет вызывающий ([`super::capture`]).

use std::time::{Duration, Instant};

use ::windows::Graphics::Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem};
use ::windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use ::windows::Graphics::DirectX::DirectXPixelFormat;
use ::windows::Win32::Foundation::{HMODULE, HWND, RECT};
use ::windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use ::windows::Win32::Graphics::Direct3D11::{
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ,
    D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
};
use ::windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use ::windows::Win32::Graphics::Dxgi::IDXGIDevice;
use ::windows::Win32::System::WinRT::Direct3D11::{
    CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess,
};
use ::windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use ::windows::core::{Interface, factory};

use super::uia::ComGuard;

/// Дольше первого кадра не ждём.
const FRAME_WAIT: Duration = Duration::from_millis(500);

/// Кадр окна в размерах `rect` (как у `GetWindowRect`), BGRX сверху вниз: места на кадре те же,
/// что у `PrintWindow`, невидимый край окна остаётся чёрным. `None`: этот путь не сработал.
pub(super) fn grab(hwnd: HWND, rect: RECT) -> Option<Vec<u8>> {
    let _com = ComGuard::init()?;
    let mut seen = RECT::default();
    // SAFETY: `seen` живёт на время вызова, его размер передан верно.
    unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&raw mut seen).cast(),
            u32::try_from(size_of::<RECT>()).ok()?,
        )
    }
    .ok()?;
    let (device, context) = device()?;
    let (width, pixels) = first_frame(hwnd, &device, |shot, width, height| {
        // Окно меняло размер во время снимка: места на кадре уже не те.
        if i32::try_from(width).ok()? != seen.right - seen.left
            || i32::try_from(height).ok()? != seen.bottom - seen.top
        {
            return None;
        }
        Some((width, read_back(&device, &context, shot, width, height)?))
    })?;
    place(&pixels, width, seen, rect)
}

fn device() -> Option<(ID3D11Device, ID3D11DeviceContext)> {
    let (mut device, mut context) = (None, None);
    // SAFETY: выходные указатели живут на время вызова; адаптер и модуль не передаются.
    unsafe {
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&raw mut device),
            None,
            Some(&raw mut context),
        )
    }
    .ok()?;
    Some((device?, context?))
}

/// Отдать `read` первый кадр окна: текстуру на видеокарте и его размер. Текстура принадлежит
/// пулу, поэтому читается, пока кадр не отпущен и пул не закрыт.
fn first_frame<T>(
    hwnd: HWND,
    device: &ID3D11Device,
    read: impl FnOnce(&ID3D11Texture2D, usize, usize) -> Option<T>,
) -> Option<T> {
    let interop = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>().ok()?;
    // SAFETY: чужой или закрытый дескриптор даёт ошибку.
    let item: GraphicsCaptureItem = unsafe { interop.CreateForWindow(hwnd) }.ok()?;
    let dxgi: IDXGIDevice = device.cast().ok()?;
    // SAFETY: `dxgi` жив; обёртка держит свою ссылку.
    let wrapped = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi) }.ok()?;
    let wrapped: IDirect3DDevice = wrapped.cast().ok()?;
    let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
        &wrapped,
        DirectXPixelFormat::B8G8R8A8UIntNormalized,
        1,
        item.Size().ok()?,
    )
    .ok()?;
    let session = pool.CreateCaptureSession(&item).ok()?;
    // Без курсора и жёлтой рамки; старые Windows этого не умеют, кадр всё равно годен.
    let _ = session.SetIsCursorCaptureEnabled(false);
    let _ = session.SetIsBorderRequired(false);
    session.StartCapture().ok()?;
    let until = Instant::now() + FRAME_WAIT;
    let frame = loop {
        if let Ok(frame) = pool.TryGetNextFrame() {
            break Some(frame);
        }
        if Instant::now() > until {
            break None;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let out = frame.and_then(|frame| {
        let size = frame.ContentSize().ok()?;
        let access: IDirect3DDxgiInterfaceAccess = frame.Surface().ok()?.cast().ok()?;
        // SAFETY: поверхность кадра и есть текстура D3D11; она держит свою ссылку.
        let texture: ID3D11Texture2D = unsafe { access.GetInterface() }.ok()?;
        let out = read(
            &texture,
            usize::try_from(size.Width).ok()?,
            usize::try_from(size.Height).ok()?,
        );
        let _ = frame.Close();
        out
    });
    let _ = session.Close();
    let _ = pool.Close();
    out
}

/// Скопировать текстуру в память процесса: `width` на `height` точек без хвостов строк.
fn read_back(
    device: &ID3D11Device,
    context: &ID3D11DeviceContext,
    shot: &ID3D11Texture2D,
    width: usize,
    height: usize,
) -> Option<Vec<u8>> {
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    // SAFETY: `desc` живёт на время вызова.
    unsafe { shot.GetDesc(&raw mut desc) };
    if width > usize::try_from(desc.Width).ok()? || height > usize::try_from(desc.Height).ok()? {
        return None;
    }
    desc.Usage = D3D11_USAGE_STAGING;
    desc.BindFlags = 0;
    desc.MiscFlags = 0;
    desc.CPUAccessFlags = u32::try_from(D3D11_CPU_ACCESS_READ.0).ok()?;
    let mut staging = None;
    // SAFETY: описание заполнено самой текстурой; начальных данных нет.
    unsafe { device.CreateTexture2D(&raw const desc, None, Some(&raw mut staging)) }.ok()?;
    let staging = staging?;
    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    // SAFETY: обе текстуры одного размера и устройства. После успешного `Map` строки по
    // `RowPitch` байт читаются, пока не вызван `Unmap`; `width`, `height` не больше текстуры.
    unsafe {
        context.CopyResource(&staging, shot);
        context
            .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&raw mut mapped))
            .ok()?;
        let pitch = usize::try_from(mapped.RowPitch).unwrap_or(0);
        let out = (!mapped.pData.is_null() && pitch >= width * 4).then(|| {
            let mut out = Vec::with_capacity(width * height * 4);
            for y in 0..height {
                let row = mapped.pData.cast::<u8>().add(y * pitch);
                out.extend_from_slice(core::slice::from_raw_parts(row, width * 4));
            }
            out
        });
        context.Unmap(&staging, 0);
        out
    }
}

/// Уложить видимую часть окна в прямоугольник `rect`.
fn place(pixels: &[u8], width: usize, seen: RECT, rect: RECT) -> Option<Vec<u8>> {
    let left = usize::try_from(seen.left - rect.left).ok()?;
    let top = usize::try_from(seen.top - rect.top).ok()?;
    let full = usize::try_from(rect.right - rect.left).ok()?;
    let height = usize::try_from(rect.bottom - rect.top).ok()?;
    if left + width > full || top + pixels.len() / 4 / width > height {
        return None;
    }
    let mut out = vec![0; full * height * 4];
    for (y, row) in pixels.chunks_exact(width * 4).enumerate() {
        let at = ((top + y) * full + left) * 4;
        out[at..at + width * 4].copy_from_slice(row);
    }
    Some(out)
}
