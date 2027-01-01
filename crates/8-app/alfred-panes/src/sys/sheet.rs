//! Лист окна: кадры, на которых лежат надписи и точки.
//!
//! Надписи почти всегда стоят, а точки движутся, поэтому надписи нарисованы один раз на своей
//! картинке: кадр начинается с её копии, и перо Windows просыпается, только когда слова сменились.

use windows::Win32::Foundation::{CloseHandle, DXGI_STATUS_OCCLUDED, HANDLE, HWND, WAIT_OBJECT_0};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D1_ALPHA_MODE_IGNORE, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_ALIASED, D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_TARGET,
    D2D1_BITMAP_PROPERTIES1, D2D1_CAP_STYLE_ROUND, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
    D2D1_ROUNDED_RECT, D2D1_STROKE_STYLE_PROPERTIES, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
    ID2D1Bitmap1, ID2D1DeviceContext, ID2D1Factory, ID2D1StrokeStyle,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, ID3D11RenderTargetView, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_IGNORE, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_PRESENT, DXGI_SCALING_NONE, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG,
    DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
    DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIDevice, IDXGIFactory2, IDXGISurface, IDXGISwapChain1,
    IDXGISwapChain2,
};
use windows::Win32::System::Threading::WaitForSingleObjectEx;
use windows::core::Interface;
use windows_numerics::Vector2;

use super::bell::Turn;
use super::gpu::Gpu;
use super::letters::Scribe;
use super::{Result, What};
use crate::kit::{Ink, Mark, Rect, Scene};

pub(super) const FLAGS: DXGI_SWAP_CHAIN_FLAG = DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT;

/// Лист одного окна.
pub(crate) struct Sheet {
    chain: IDXGISwapChain1,
    turn: Option<Held>,
    size: [u32; 2],
    scale: f32,
    /// Всё, что держится за размер окна; отпускается, пока размер меняется.
    faces: Option<Faces>,
    round: ID2D1StrokeStyle,
    /// Что уже нарисовано на картинке надписей.
    drawn: Option<(Ink, Vec<Mark>)>,
}

struct Faces {
    back: ID3D11Texture2D,
    target: ID3D11RenderTargetView,
    over: ID2D1Bitmap1,
    ground: ID3D11Texture2D,
    under: ID2D1Bitmap1,
}

/// Сигнал экрана, которым владеет один лист.
pub(super) struct Held(HANDLE);

impl Held {
    pub(super) fn turn(&self) -> Turn {
        Turn(self.0)
    }

    /// Готов ли экран уже сейчас. Сигнал при этом забирается.
    pub(super) fn is_ready(&self) -> bool {
        // SAFETY: дескриптор жив, пока жив `self`; ожидания нет.
        unsafe { WaitForSingleObjectEx(self.0, 0, false) == WAIT_OBJECT_0 }
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        // SAFETY: дескриптор выдан нам и закрывается один раз. Ошибка закрытия ничего не меняет.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

impl Sheet {
    /// Лист во всё окно.
    pub(crate) fn new(gpu: &Gpu, window: HWND, size: [u32; 2], scale: f32) -> Result<Self> {
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: size[0].max(1),
            Height: size[1].max(1),
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            // Пока окно тянут, прежний кадр стоит на месте, а не растягивается вместе с буквами.
            Scaling: DXGI_SCALING_NONE,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
            AlphaMode: DXGI_ALPHA_MODE_IGNORE,
            Flags: FLAGS.0 as u32,
            ..DXGI_SWAP_CHAIN_DESC1::default()
        };
        // SAFETY: устройство и окно живы, описание допустимо для выбранного способа показа.
        let (chain, round) = unsafe {
            let dxgi: IDXGIDevice = gpu.device.cast().what("кадры окна")?;
            let factory: IDXGIFactory2 = dxgi
                .GetAdapter()
                .and_then(|adapter| adapter.GetParent())
                .what("кадры окна")?;
            let chain = factory
                .CreateSwapChainForHwnd(&gpu.device, window, &raw const desc, None, None)
                .what("кадры окна")?;
            let factory: ID2D1Factory = gpu.pen.GetFactory().what("перо Windows")?;
            let ends = D2D1_STROKE_STYLE_PROPERTIES {
                startCap: D2D1_CAP_STYLE_ROUND,
                endCap: D2D1_CAP_STYLE_ROUND,
                ..D2D1_STROKE_STYLE_PROPERTIES::default()
            };
            let round = factory
                .CreateStrokeStyle(&raw const ends, None)
                .what("перо Windows")?;
            (chain, round)
        };
        let turn = turn_of(&chain);
        let mut sheet = Self {
            chain,
            turn,
            size: [desc.Width, desc.Height],
            scale,
            faces: None,
            round,
            drawn: None,
        };
        sheet.faces = Some(sheet.open(gpu)?);
        Ok(sheet)
    }

    fn open(&self, gpu: &Gpu) -> Result<Faces> {
        let ground = gpu.texture(self.size, D3D11_BIND_RENDER_TARGET)?;
        let mut target = None;
        // SAFETY: картинки созданы этим же устройством; без описания берутся целиком.
        let back = unsafe {
            let back: ID3D11Texture2D = self.chain.GetBuffer(0).what("кадр")?;
            gpu.device
                .CreateRenderTargetView(&back, None, Some(&raw mut target))
                .what("кадр")?;
            back
        };
        Ok(Faces {
            over: self.paper(gpu, &back)?,
            under: self.paper(gpu, &ground)?,
            target: target.what("кадр")?,
            back,
            ground,
        })
    }

    /// Картинка, на которой пишет перо Windows.
    fn paper(&self, gpu: &Gpu, on: &ID3D11Texture2D) -> Result<ID2D1Bitmap1> {
        let options = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_IGNORE,
            },
            dpiX: 96.0 * self.scale,
            dpiY: 96.0 * self.scale,
            bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
            ..D2D1_BITMAP_PROPERTIES1::default()
        };
        // SAFETY: картинка принадлежит тому же устройству и допускает рисование.
        unsafe {
            let surface: IDXGISurface = on.cast().what("бумага")?;
            gpu.pen
                .CreateBitmapFromDxgiSurface(&surface, Some(&raw const options))
                .what("бумага")
        }
    }

    /// Окно стало другого размера или масштаба.
    pub(crate) fn resize(&mut self, gpu: &Gpu, size: [u32; 2], scale: f32) -> Result<()> {
        let size = size.map(|side| side.max(1));
        if size == self.size && (scale - self.scale).abs() < f32::EPSILON && self.faces.is_some() {
            return Ok(());
        }
        self.size = size;
        self.scale = scale;
        self.drawn = None;
        self.faces = None;
        // SAFETY: за кадры больше никто не держится: свои картинки отпущены строкой выше, а
        // привязанные к контексту отпускает ClearState.
        unsafe {
            gpu.pen.SetTarget(None);
            gpu.context.ClearState();
            gpu.context.Flush();
            self.chain
                .ResizeBuffers(0, size[0], size[1], DXGI_FORMAT_UNKNOWN, FLAGS)
                .what("размер кадров")?;
        }
        self.faces = Some(self.open(gpu)?);
        Ok(())
    }

    /// Нарисовать кадр. На экран он попадёт с [`Sheet::show`].
    pub(crate) fn paint(&mut self, gpu: &Gpu, scribe: &mut Scribe, scene: &Scene) -> Result<()> {
        let faces = self.faces.as_ref().what("кадр")?;
        let pen = Pen {
            tip: &gpu.pen,
            round: &self.round,
            scale: self.scale,
        };
        let known = self
            .drawn
            .as_ref()
            .is_some_and(|(paper, marks)| *paper == scene.paper && *marks == scene.under);
        if !known {
            pen.write(scribe, &faces.under, Some(scene.paper), &scene.under)?;
            self.drawn = Some((scene.paper, scene.under.clone()));
        }
        // SAFETY: обе картинки одного размера и формата, принадлежат одному устройству.
        unsafe { gpu.context.CopyResource(&faces.back, &faces.ground) };
        gpu.dots(
            &faces.target,
            self.size,
            self.scale,
            scene.shape,
            &scene.dots,
        )?;
        if !scene.card.is_empty() {
            pen.write(scribe, &faces.over, None, &scene.card)?;
            gpu.dots(
                &faces.target,
                self.size,
                self.scale,
                scene.shape,
                &scene.card_dots,
            )?;
        }
        if !scene.over.is_empty() {
            pen.write(scribe, &faces.over, None, &scene.over)?;
        }
        Ok(())
    }

    /// Сигнал, что экран готов взять следующий кадр. Начатый по нему кадр попадает на экран сразу.
    pub(crate) fn turn(&self) -> Option<Turn> {
        self.turn.as_ref().map(Held::turn)
    }

    /// Готов ли экран уже сейчас. Сигнал при этом забирается: спросив, надо рисовать.
    pub(crate) fn is_turn(&self) -> bool {
        self.turn.as_ref().is_none_or(Held::is_ready)
    }

    /// Показать готовый кадр и держать его `beats` тактов экрана.
    ///
    /// `false`: кадра никто не видит, экран погашен или заперт.
    pub(crate) fn show(&self, beats: u32) -> Result<bool> {
        // SAFETY: цепочка кадров жива.
        let shown = unsafe { self.chain.Present(beats.min(4), DXGI_PRESENT(0)) };
        shown.ok().what("показ кадра")?;
        Ok(shown != DXGI_STATUS_OCCLUDED)
    }

    /// Прочитать нарисованный кадр: размер и точки экрана по четыре байта, синий первым.
    pub(crate) fn read(&self, gpu: &Gpu) -> Result<([u32; 2], Vec<u8>)> {
        gpu.read(self.back()?)
    }

    /// Картинка нарисованного кадра.
    pub(super) fn back(&self) -> Result<&ID3D11Texture2D> {
        self.faces.as_ref().map(|faces| &faces.back).what("кадр")
    }
}

/// Перо Windows над одной картинкой.
struct Pen<'a> {
    tip: &'a ID2D1DeviceContext,
    round: &'a ID2D1StrokeStyle,
    scale: f32,
}

impl Pen<'_> {
    fn write(
        &self,
        scribe: &mut Scribe,
        on: &ID2D1Bitmap1,
        paper: Option<Ink>,
        marks: &[Mark],
    ) -> Result<()> {
        // SAFETY: картинка, кисти и надписи живы до EndDraw; обрезка снимается столько же раз,
        // сколько ставится.
        unsafe {
            self.tip.SetTarget(on);
            self.tip.SetDpi(96.0 * self.scale, 96.0 * self.scale);
            self.tip
                .SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            self.tip.BeginDraw();
            if let Some(paper) = paper {
                let paper = color(paper);
                self.tip.Clear(Some(&raw const paper));
            }
            for mark in marks {
                let (Mark::Fill { clip, .. } | Mark::Line { clip, .. } | Mark::Words { clip, .. }) =
                    mark;
                if let Some(clip) = clip {
                    let edges = edges(*clip);
                    self.tip
                        .PushAxisAlignedClip(&raw const edges, D2D1_ANTIALIAS_MODE_ALIASED);
                }
                let drawn = self.one(scribe, mark);
                if clip.is_some() {
                    self.tip.PopAxisAlignedClip();
                }
                drawn?;
            }
            let ended = self.tip.EndDraw(None, None).what("буквы");
            self.tip.SetTarget(None);
            ended
        }
    }

    fn one(&self, scribe: &mut Scribe, mark: &Mark) -> Result<()> {
        let (Mark::Fill { ink, .. } | Mark::Line { ink, .. } | Mark::Words { ink, .. }) = mark;
        let point = |[x, y]: [f32; 2]| Vector2 { x, y };
        // SAFETY: рисование уже начато вызывающим, все описания живы до конца вызовов.
        unsafe {
            let ink = color(*ink);
            let brush = self
                .tip
                .CreateSolidColorBrush(&raw const ink, None)
                .what("краска")?;
            match mark {
                Mark::Fill { place, round, .. } => {
                    let shape = D2D1_ROUNDED_RECT {
                        rect: edges(*place),
                        radiusX: *round,
                        radiusY: *round,
                    };
                    self.tip.FillRoundedRectangle(&raw const shape, &brush);
                }
                Mark::Line { ends, thick, .. } => {
                    self.tip
                        .DrawLine(point(ends[0]), point(ends[1]), &brush, *thick, self.round);
                }
                Mark::Words {
                    text, style, place, ..
                } => {
                    let layout = scribe.lay(text, style, place.w)?;
                    // Буквы стоят на целых точках экрана: так они резче.
                    let whole = |v: f32| (v * self.scale).round() / self.scale;
                    self.tip.DrawTextLayout(
                        point([whole(place.x), whole(place.y)]),
                        layout,
                        &brush,
                        D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                    );
                }
            }
        }
        Ok(())
    }
}

fn edges(place: Rect) -> D2D_RECT_F {
    D2D_RECT_F {
        left: place.x,
        top: place.y,
        right: place.right(),
        bottom: place.bottom(),
    }
}

fn color(ink: Ink) -> D2D1_COLOR_F {
    let [r, g, b, a] = ink.0.map(|v| f32::from(v) / 255.0);
    D2D1_COLOR_F { r, g, b, a }
}

/// Сигнал есть не везде: у старых Windows и у Wine его нет, это не ошибка.
pub(super) fn turn_of(chain: &IDXGISwapChain1) -> Option<Held> {
    let chain: IDXGISwapChain2 = chain.cast().ok()?;
    // SAFETY: цепочка жива и создана с флагом ожидания; дескриптор дальше закрывает `Held`.
    unsafe {
        chain.SetMaximumFrameLatency(1).ok()?;
        let turn = chain.GetFrameLatencyWaitableObject();
        (!turn.is_invalid()).then_some(Held(turn))
    }
}
