//! Поверхность, на которой рисуют: прозрачный слой поверх экрана или обычное окно для проб.

use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_DEPTH_STENCIL, ID3D11DepthStencilView, ID3D11RenderTargetView, ID3D11Texture2D,
};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_IGNORE, DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM,
    DXGI_FORMAT_D16_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_PRESENT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1,
    DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
    DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIDevice, IDXGIFactory2, IDXGISwapChain1, IDXGISwapChain2,
};
use windows::Win32::System::Threading::WaitForSingleObjectEx;
use windows::core::Interface;

use super::gpu::{Gpu, Writer};
use super::{Result, What};

/// Окно кадров. Пока она жива, память экрана занята; в покое её отпускают.
pub(crate) struct Surface {
    chain: IDXGISwapChain1,
    pub(super) target: ID3D11RenderTargetView,
    pub(super) depth: ID3D11DepthStencilView,
    pub(super) size: [u32; 2],
    /// Сигнал «пора готовить следующий кадр».
    turn: Option<Turn>,
    /// Слои Windows: пока они живы, поверхность видна.
    _layer: Option<(
        IDCompositionDevice,
        IDCompositionTarget,
        IDCompositionVisual,
    )>,
}

struct Turn(HANDLE);

impl Drop for Turn {
    fn drop(&mut self) {
        // SAFETY: дескриптор выдан нам и закрывается один раз. Ошибка закрытия ничего не меняет.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

impl Surface {
    /// Поверхность во всё окно. `clear` просит настоящую прозрачность, для неё у окна не должно
    /// быть собственной картинки (`WS_EX_NOREDIRECTIONBITMAP`).
    pub(crate) fn new(gpu: &Gpu, window: HWND, size: [u32; 2], clear: bool) -> Result<Self> {
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: size[0],
            Height: size[1],
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
            AlphaMode: if clear {
                DXGI_ALPHA_MODE_PREMULTIPLIED
            } else {
                DXGI_ALPHA_MODE_IGNORE
            },
            Flags: DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT.0 as u32,
            ..DXGI_SWAP_CHAIN_DESC1::default()
        };
        // SAFETY: устройство и окно живы, описание допустимо для выбранного способа показа.
        let (chain, layer) = unsafe {
            let dxgi: IDXGIDevice = gpu.device.cast().what("слой экрана")?;
            let factory: IDXGIFactory2 = dxgi
                .GetAdapter()
                .and_then(|adapter| adapter.GetParent())
                .what("слой экрана")?;
            if clear {
                let chain = factory
                    .CreateSwapChainForComposition(&gpu.device, &raw const desc, None)
                    .what("прозрачные кадры")?;
                let layers: IDCompositionDevice =
                    DCompositionCreateDevice(&dxgi).what("слои Windows")?;
                let target = layers
                    .CreateTargetForHwnd(window, true)
                    .what("слои Windows")?;
                let visual = layers.CreateVisual().what("слои Windows")?;
                visual.SetContent(&chain).what("слои Windows")?;
                target.SetRoot(&visual).what("слои Windows")?;
                layers.Commit().what("слои Windows")?;
                (chain, Some((layers, target, visual)))
            } else {
                let chain = factory
                    .CreateSwapChainForHwnd(&gpu.device, window, &raw const desc, None, None)
                    .what("кадры окна")?;
                (chain, None)
            }
        };
        let turn = turn_of(&chain);

        let (mut target, mut depth) = (None, None);
        let ground = gpu.texture(
            size,
            DXGI_FORMAT_D16_UNORM,
            D3D11_BIND_DEPTH_STENCIL,
            Writer::Seldom,
        )?;
        // SAFETY: картинки созданы этим же устройством; без описания берутся целиком.
        unsafe {
            let back: ID3D11Texture2D = chain.GetBuffer(0).what("кадр")?;
            gpu.device
                .CreateRenderTargetView(&back, None, Some(&raw mut target))
                .what("кадр")?;
            gpu.device
                .CreateDepthStencilView(&ground, None, Some(&raw mut depth))
                .what("глубина кадра")?;
        }
        Ok(Self {
            chain,
            target: target.what("кадр")?,
            depth: depth.what("глубина кадра")?,
            size,
            turn,
            _layer: layer,
        })
    }

    /// Дождаться очереди следующего кадра. Кадр, начатый по этому сигналу, попадает на экран сразу,
    /// а не стоит в очереди; там, где сигнала нет, ждёт сам показ.
    pub(crate) fn await_turn(&self) {
        const LONGEST_MS: u32 = 100;
        if let Some(turn) = &self.turn {
            // SAFETY: дескриптор жив, пока жива поверхность. Если сигнал не пришёл вовремя, кадр
            // просто рисуется без него.
            unsafe { WaitForSingleObjectEx(turn.0, LONGEST_MS, false) };
        }
    }

    /// Показать готовый кадр и держать его `beats` тактов экрана, от одного до четырёх.
    pub(crate) fn show(&self, beats: u32) -> Result<()> {
        // SAFETY: цепочка кадров жива. Состояние «окно закрыто другим» приходит успехом.
        unsafe { self.chain.Present(beats.clamp(1, 4), DXGI_PRESENT(0)) }
            .ok()
            .what("показ кадра")
    }

    pub(super) fn back(&self) -> Result<ID3D11Texture2D> {
        // SAFETY: цепочка кадров жива, нулевой буфер в ней есть всегда.
        unsafe { self.chain.GetBuffer(0) }.what("кадр")
    }
}

/// Сигнал есть не везде: у старых Windows и у Wine его нет, это не ошибка.
fn turn_of(chain: &IDXGISwapChain1) -> Option<Turn> {
    let chain: IDXGISwapChain2 = chain.cast().ok()?;
    // SAFETY: цепочка жива и создана с флагом ожидания; дескриптор дальше закрывает `Turn`.
    unsafe {
        chain.SetMaximumFrameLatency(1).ok()?;
        let turn = chain.GetFrameLatencyWaitableObject();
        (!turn.is_invalid()).then_some(Turn(turn))
    }
}
