//! Перо Windows: положить следы на картинку и прочесть её обратно.

use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1,
    D2D1_DEVICE_CONTEXT_OPTIONS_NONE, D2D1_DRAW_TEXT_OPTIONS_NONE,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_ROUNDED_RECT, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
    D2D1CreateFactory, ID2D1DeviceContext, ID2D1Factory1,
};
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Dxgi::{IDXGIDevice, IDXGISurface};
use windows::core::Interface;
use windows_numerics::Vector2;

use super::gpu::Gpu;
use super::letters::Trace;
use super::{Result, What};
use crate::cloud::Mask;
use crate::form::Rect;

fn color(rgb: u32) -> D2D1_COLOR_F {
    let [_, r, g, b] = rgb.to_be_bytes().map(|v| f32::from(v) / 255.0);
    D2D1_COLOR_F { r, g, b, a: 1.0 }
}

/// Тонкую черту положить на целые точки экрана, иначе она размажется на два ряда или пропадёт.
fn crisp(place: Rect, scale: f32) -> Rect {
    const THIN: f32 = 2.0;
    if place.h > THIN {
        return place;
    }
    let whole = |v: f32| (v * scale).round();
    Rect {
        y: whole(place.y) / scale,
        h: whole(place.h).max(1.0) / scale,
        ..place
    }
}

pub(super) fn new_pen(gpu: &Gpu) -> Result<ID2D1DeviceContext> {
    // SAFETY: видеокарта открыта с правом рисовать через Direct2D.
    unsafe {
        let factory: ID2D1Factory1 =
            D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).what("перо Windows")?;
        let dxgi: IDXGIDevice = gpu.device.cast().what("перо Windows")?;
        factory
            .CreateDevice(&dxgi)
            .and_then(|device| device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE))
            .what("перо Windows")
    }
}

pub(super) fn draw(
    pen: &ID2D1DeviceContext,
    into: &ID3D11Texture2D,
    scale: f32,
    traces: &[Trace],
) -> Result<()> {
    let options = D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0 * scale,
        dpiY: 96.0 * scale,
        bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
        ..D2D1_BITMAP_PROPERTIES1::default()
    };
    // SAFETY: картинка принадлежит тому же устройству и допускает рисование; все кисти и тексты
    // живы до EndDraw.
    unsafe {
        let surface: IDXGISurface = into.cast().what("бумага")?;
        let target = pen
            .CreateBitmapFromDxgiSurface(&surface, Some(&raw const options))
            .what("бумага")?;
        pen.SetTarget(&target);
        pen.SetDpi(options.dpiX, options.dpiY);
        // Цветное сглаживание подходит только непрозрачному фону, а здесь фон прозрачный.
        pen.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        pen.BeginDraw();
        pen.Clear(None);
        let point = |[x, y]: [f32; 2]| Vector2 { x, y };
        for trace in traces {
            let (Trace::Words { ink, .. } | Trace::Block { ink, .. } | Trace::Stroke { ink, .. }) =
                trace;
            let brush = pen
                .CreateSolidColorBrush(&color(*ink), None)
                .what("краска")?;
            match trace {
                Trace::Words { layout, at, .. } => {
                    pen.DrawTextLayout(point(*at), layout, &brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
                }
                Trace::Block { place, round, .. } => {
                    let place = crisp(*place, scale);
                    let shape = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: place.x,
                            top: place.y,
                            right: place.x + place.w,
                            bottom: place.y + place.h,
                        },
                        radiusX: *round,
                        radiusY: *round,
                    };
                    pen.FillRoundedRectangle(&raw const shape, &brush);
                }
                Trace::Stroke { ends, thick, .. } => {
                    pen.DrawLine(point(ends[0]), point(ends[1]), &brush, *thick, None);
                }
            }
        }
        pen.EndDraw(None, None).what("буквы")?;
        pen.SetTarget(None);
    }
    Ok(())
}

/// Прочитать буквы обратно: по ним точки узнают свои места.
pub(super) fn mask_of(gpu: &Gpu, picture: &ID3D11Texture2D, scale: f32) -> Result<Mask> {
    let (size, pixels) = gpu.read(picture)?;
    let pixels = pixels
        .into_iter()
        .map(|[b, g, r, a]| {
            // Цвет был умножен на непрозрачность, вернуть его настоящим.
            let whole = |v: u8| (u32::from(v) * 255 / u32::from(a.max(1))).min(255) as u8;
            [whole(r), whole(g), whole(b), a]
        })
        .collect();
    Ok(Mask {
        size: size.map(|side| side as usize),
        scale,
        pixels,
    })
}
