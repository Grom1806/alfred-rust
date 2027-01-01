//! Слой полёта: прозрачное окно поверх экрана, сквозь которое проходит мышь.
//!
//! Живёт он, только пока летят точки, и занимает ровно то место, где они летят. Точки кадра лежат в
//! одной таблице: летящие рисуются кружками, а из севших видеокарта сращивает лист, и на нём
//! проступает настоящий кадр окна.

use std::mem::size_of;

use windows::Win32::Foundation::{COLORREF, HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Direct3D::D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE,
    D3D11_TEXTURE2D_DESC, D3D11_VIEWPORT, ID3D11Buffer, ID3D11PixelShader, ID3D11RenderTargetView,
    ID3D11ShaderResourceView, ID3D11Texture2D, ID3D11VertexShader,
};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::Graphics::Dwm::{DWMWA_TRANSITIONS_FORCEDISABLED, DwmSetWindowAttribute};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_PRESENT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
    DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIDevice, IDXGIFactory2, IDXGISwapChain1,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, HTTRANSPARENT, HWND_TOPMOST, LWA_ALPHA,
    MA_NOACTIVATE, RegisterClassExW, RemovePropW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_SHOWWINDOW, SetLayeredWindowAttributes, SetPropW, SetWindowPos, WM_DPICHANGED,
    WM_MOUSEACTIVATE, WM_NCHITTEST, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{BOOL, Interface, PCWSTR, w};

use super::bell::Turn;
use super::gpu::{Gpu, buffer, table};
use super::sheet::{self, Held, Sheet};
use super::window::PRIVATE;
use super::{Result, What};
use crate::flight::{Cloth, Grain};
use crate::kit::Ink;

const CLASS: PCWSTR = w!("AlfredVeil");
/// Метка для панели задач: слой во весь экран это не игра, прятаться из-за него не нужно.
const CALM: PCWSTR = w!("NonRudeHWND");

/// Программы собраны заранее, см. `shaders/build.sh`.
const FLY_PLACE: &[u8] = include_bytes!("../../shaders/fly_vs.dxbc");
const FLY_PAINT: &[u8] = include_bytes!("../../shaders/fly_ps.dxbc");
const CLOTH_PLACE: &[u8] = include_bytes!("../../shaders/cloth_vs.dxbc");
const CLOTH_PAINT: &[u8] = include_bytes!("../../shaders/cloth_ps.dxbc");

/// Чем лист похож на окно, которое появится на его месте.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Trim {
    /// Точек экрана в единице Windows.
    pub(crate) scale: f32,
    /// Скругление углов и толщина черты вокруг окна, в точках экрана.
    pub(crate) curve: f32,
    pub(crate) line: f32,
    /// Краска этой черты, ободка летящих точек и края растущего листа.
    pub(crate) edge: Ink,
    pub(crate) halo: Ink,
    pub(crate) rim: Ink,
}

/// Общее для всего кадра, как его читает видеокарта.
#[derive(Clone, Copy)]
#[repr(C)]
struct Common {
    size: [f32; 2],
    corner: [f32; 2],
    room: [f32; 2],
    cell: [f32; 2],
    count: [u32; 2],
    curve: f32,
    scale: f32,
    halo: [f32; 4],
    rim: [f32; 4],
    edging: [f32; 4],
    shade: f32,
    flow: f32,
    rest: [f32; 2],
}

/// Слой одного полёта.
pub(crate) struct Veil {
    /// Окно и кадры экрана. Для пробы их нет: она рисует на картинку и читает её.
    pall: Option<Pall>,
    size: [u32; 2],
    back: ID3D11Texture2D,
    target: ID3D11RenderTargetView,
    /// Последний кадр окна.
    picture: ID3D11ShaderResourceView,
    /// Точки этого кадра и прошлого: таблицы меняются местами.
    grains: [(ID3D11Buffer, ID3D11ShaderResourceView); 2],
    common: ID3D11Buffer,
    fly: (ID3D11VertexShader, ID3D11PixelShader),
    cloth: (ID3D11VertexShader, ID3D11PixelShader),
}

impl Veil {
    /// Слой поверх экрана, ещё скрытый. `private`: в нём видно личное окно.
    pub(crate) fn over_screen(
        gpu: &Gpu,
        sheet: &Sheet,
        [x, y, wide, high]: [i32; 4],
        count: usize,
        private: bool,
    ) -> Result<Self> {
        let size = [wide, high].map(|side| side.max(1) as u32);
        let pall = Pall::new(gpu, [x, y], size, private)?;
        // SAFETY: цепочка кадров жива, нулевой буфер в ней есть всегда.
        let back = unsafe { pall.chain.GetBuffer(0) }.what("кадр полёта")?;
        Self::new(gpu, sheet, size, count, back, Some(pall))
    }

    /// То же на картинке, для пробы.
    pub(crate) fn on_paper(
        gpu: &Gpu,
        sheet: &Sheet,
        [_, _, wide, high]: [i32; 4],
        count: usize,
    ) -> Result<Self> {
        let size = [wide, high].map(|side| side.max(1) as u32);
        let back = gpu.texture(size, D3D11_BIND_RENDER_TARGET)?;
        Self::new(gpu, sheet, size, count, back, None)
    }

    fn new(
        gpu: &Gpu,
        sheet: &Sheet,
        size: [u32; 2],
        count: usize,
        back: ID3D11Texture2D,
        pall: Option<Pall>,
    ) -> Result<Self> {
        let grains = || table::<Grain>(&gpu.device, count.max(1));
        let mut target = None;
        // SAFETY: картинка принадлежит этому же устройству; без описания берётся целиком.
        unsafe {
            gpu.device
                .CreateRenderTargetView(&back, None, Some(&raw mut target))
        }
        .what("кадр полёта")?;
        Ok(Self {
            picture: copy_of(gpu, sheet)?,
            grains: [grains()?, grains()?],
            common: buffer::<Common>(&gpu.device, 1, D3D11_BIND_CONSTANT_BUFFER)?,
            fly: gpu.program(FLY_PLACE, FLY_PAINT)?,
            cloth: gpu.program(CLOTH_PLACE, CLOTH_PAINT)?,
            target: target.what("кадр полёта")?,
            back,
            size,
            pall,
        })
    }

    /// Нарисовать кадр. `shade`: какая доля тени уже лежит под листом; `flow`: сколько таких кадров,
    /// как этот, уместилось бы в кадр обычного экрана.
    pub(crate) fn paint(
        &mut self,
        gpu: &Gpu,
        cloth: &Cloth,
        trim: &Trim,
        [shade, flow]: [f32; 2],
        grains: &[Grain],
    ) -> Result<()> {
        let [wide, high] = self.size.map(|side| side as f32);
        let ink = |ink: Ink, rest: f32| {
            let [r, g, b, _] = ink.0.map(|v| f32::from(v) / 255.0);
            [r, g, b, rest]
        };
        self.grains.swap(0, 1);
        let [(now, seen), (_, before)] = &self.grains;
        gpu.write(now, grains)?;
        gpu.write(
            &self.common,
            &[Common {
                size: [wide, high],
                corner: cloth.corner,
                room: cloth.room,
                cell: cloth.cell,
                count: cloth.count,
                curve: trim.curve,
                scale: trim.scale,
                halo: ink(trim.halo, 0.9),
                rim: ink(trim.rim, 1.0),
                edging: ink(trim.edge, trim.line),
                shade,
                flow,
                rest: [0.0; 2],
            }],
        )?;
        let view = D3D11_VIEWPORT {
            Width: wide,
            Height: high,
            MaxDepth: 1.0,
            ..D3D11_VIEWPORT::default()
        };
        // SAFETY: всё, что привязывается, создано этим же устройством и живо до конца вызова; в
        // таблице столько точек, сколько клеток у листа.
        unsafe {
            let context = &gpu.context;
            context.OMSetRenderTargets(Some(&[Some(self.target.clone())]), None);
            context.ClearRenderTargetView(&self.target, &[0.0; 4]);
            context.OMSetBlendState(&gpu.blend, None, u32::MAX);
            context.RSSetState(&gpu.raster);
            context.RSSetViewports(Some(&[view]));
            context.IASetInputLayout(None);
            context.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            let common = [Some(self.common.clone())];
            context.VSSetConstantBuffers(0, Some(&common));
            context.PSSetConstantBuffers(0, Some(&common));
            context.VSSetShaderResources(0, Some(&[Some(seen.clone())]));
            context.VSSetShaderResources(2, Some(&[Some(before.clone())]));
            let both = [Some(seen.clone()), Some(self.picture.clone())];
            context.PSSetShaderResources(0, Some(&both));
            context.VSSetShader(&self.cloth.0, None);
            context.PSSetShader(&self.cloth.1, None);
            context.Draw(4, 0);
            context.VSSetShader(&self.fly.0, None);
            context.PSSetShader(&self.fly.1, None);
            context.DrawInstanced(4, grains.len() as u32, 0, 0);
            context.OMSetRenderTargets(None, None);
        }
        Ok(())
    }

    /// Показать готовый кадр на следующем такте экрана.
    pub(crate) fn show(&mut self) -> Result<()> {
        let Some(pall) = &mut self.pall else {
            return Ok(());
        };
        // SAFETY: цепочка кадров жива. Погашенный экран приходит успехом: полёт идёт по часам.
        unsafe { pall.chain.Present(1, DXGI_PRESENT(0)) }
            .ok()
            .what("показ полёта")?;
        // Пустой слой незачем показывать, поэтому окно появляется вслед за первым кадром.
        if !std::mem::replace(&mut pall.shown, true) {
            pall.raise();
        }
        Ok(())
    }

    /// Встать выше окна, которое только что появилось под слоем: выходя вперёд, оно его обогнало.
    pub(crate) fn raise(&self) {
        if let Some(pall) = &self.pall {
            pall.raise();
        }
    }

    /// Сигнал, что экран готов взять следующий кадр.
    pub(crate) fn turn(&self) -> Option<Turn> {
        self.pall.as_ref()?.turn.as_ref().map(Held::turn)
    }

    /// Готов ли экран уже сейчас. Сигнал при этом забирается: спросив, надо рисовать.
    pub(crate) fn is_turn(&self) -> bool {
        let turn = self.pall.as_ref().and_then(|pall| pall.turn.as_ref());
        turn.is_none_or(Held::is_ready)
    }

    /// Номер окна слоя.
    pub(crate) fn id(&self) -> isize {
        self.pall.as_ref().map_or(0, |pall| pall.window.0 as isize)
    }

    /// Прочитать нарисованный кадр, для пробы.
    pub(crate) fn read(&self, gpu: &Gpu) -> Result<([u32; 2], Vec<u8>)> {
        gpu.read(&self.back)
    }
}

/// Последний кадр окна отдельной картинкой: сам лист окна сейчас сменит кадр.
fn copy_of(gpu: &Gpu, sheet: &Sheet) -> Result<ID3D11ShaderResourceView> {
    let from = sheet.back()?;
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    let mut view = None;
    // SAFETY: картинки одного размера и формата принадлежат одному устройству.
    unsafe {
        from.GetDesc(&raw mut desc);
        let copy = gpu.texture([desc.Width, desc.Height], D3D11_BIND_SHADER_RESOURCE)?;
        gpu.context.CopyResource(&copy, from);
        gpu.device
            .CreateShaderResourceView(&copy, None, Some(&raw mut view))
            .what("кадр окна")?;
    }
    view.what("кадр окна")
}

/// Прозрачное окно и его кадры.
struct Pall {
    window: HWND,
    chain: IDXGISwapChain1,
    turn: Option<Held>,
    shown: bool,
    /// Слои Windows: пока они живы, кадры видны.
    _layer: (
        IDCompositionDevice,
        IDCompositionTarget,
        IDCompositionVisual,
    ),
}

impl Pall {
    fn new(gpu: &Gpu, at: [i32; 2], size: [u32; 2], private: bool) -> Result<Self> {
        let window = Shell::new(at, size, private)?;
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
            AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
            Flags: sheet::FLAGS.0 as u32,
            ..DXGI_SWAP_CHAIN_DESC1::default()
        };
        // SAFETY: устройство и окно живы, описание допустимо для выбранного способа показа.
        let (chain, layer) = unsafe {
            let dxgi: IDXGIDevice = gpu.device.cast().what("слой полёта")?;
            let factory: IDXGIFactory2 = dxgi
                .GetAdapter()
                .and_then(|adapter| adapter.GetParent())
                .what("слой полёта")?;
            let chain = factory
                .CreateSwapChainForComposition(&gpu.device, &raw const desc, None)
                .what("прозрачные кадры")?;
            let layers: IDCompositionDevice =
                DCompositionCreateDevice(&dxgi).what("слои Windows")?;
            let target = layers
                .CreateTargetForHwnd(window.0, true)
                .what("слои Windows")?;
            let visual = layers.CreateVisual().what("слои Windows")?;
            visual.SetContent(&chain).what("слои Windows")?;
            target.SetRoot(&visual).what("слои Windows")?;
            layers.Commit().what("слои Windows")?;
            (chain, (layers, target, visual))
        };
        Ok(Self {
            turn: sheet::turn_of(&chain),
            chain,
            window: window.keep(),
            shown: false,
            _layer: layer,
        })
    }

    /// Встать поверх всех и показаться.
    fn raise(&self) {
        let how = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW;
        // SAFETY: окно своё и живо; клавиатура остаётся, где была.
        let _ = unsafe { SetWindowPos(self.window, Some(HWND_TOPMOST), 0, 0, 0, 0, how) };
    }
}

impl Drop for Pall {
    fn drop(&mut self) {
        close(self.window);
    }
}

/// Окно слоя, пока для него ещё не всё готово: не вышло, значит, оно закрывается.
struct Shell(HWND);

impl Shell {
    fn new([x, y]: [i32; 2], size: [u32; 2], private: bool) -> Result<Self> {
        // Без собственной картинки, поверх всех, без кнопки на панели и без клавиатуры. LAYERED
        // вместе с TRANSPARENT отдаёт мышь окнам других программ под ним.
        let extra = WS_EX_NOREDIRECTIONBITMAP
            | WS_EX_LAYERED
            | WS_EX_TRANSPARENT
            | WS_EX_NOACTIVATE
            | WS_EX_TOOLWINDOW
            | WS_EX_TOPMOST;
        let [wide, high] = size.map(|side| side as i32);
        // SAFETY: имена статические, описание класса живо до конца вызова. Повторная регистрация
        // вернёт ноль, и это не важно: класс уже есть.
        let window = unsafe {
            let me = GetModuleHandleW(None).what("слой полёта")?;
            let class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(answer),
                hInstance: me.into(),
                lpszClassName: CLASS,
                ..WNDCLASSEXW::default()
            };
            RegisterClassExW(&raw const class);
            CreateWindowExW(
                extra,
                CLASS,
                w!("Альфред"),
                WS_POPUP,
                x,
                y,
                wide,
                high,
                None,
                None,
                Some(me.into()),
                None,
            )
            .what("слой полёта")?
        };
        let shell = Self(window);
        let mark = Some(HANDLE(std::ptr::dangling_mut()));
        // SAFETY: окно своё; значения меток это просто числа, а не адреса. Непрозрачность слоя
        // полная: прозрачность задаёт сама картинка.
        unsafe {
            SetLayeredWindowAttributes(window, COLORREF(0), 255, LWA_ALPHA).what("слой полёта")?;
            // Гаснуть слою нельзя: он сменяет окно в один кадр.
            let still = BOOL(1);
            let _ = DwmSetWindowAttribute(
                window,
                DWMWA_TRANSITIONS_FORCEDISABLED,
                (&raw const still).cast(),
                size_of::<BOOL>() as u32,
            );
            let _ = SetPropW(window, CALM, mark);
            if private {
                SetPropW(window, PRIVATE, mark).what("личное окно")?;
            }
        }
        Ok(shell)
    }

    fn keep(self) -> HWND {
        let window = self.0;
        std::mem::forget(self);
        window
    }
}

impl Drop for Shell {
    fn drop(&mut self) {
        close(self.0);
    }
}

fn close(window: HWND) {
    // SAFETY: окно создано этим же потоком и закрывается один раз. Метки Windows просит снять до
    // конца окна; личной может и не быть.
    unsafe {
        let _ = RemovePropW(window, CALM);
        let _ = RemovePropW(window, PRIVATE);
        let _ = DestroyWindow(window);
    }
}

unsafe extern "system" fn answer(
    window: HWND,
    message: u32,
    wide: WPARAM,
    long: LPARAM,
) -> LRESULT {
    match message {
        // Свои окна живут на этом же потоке, и мышь им слой уступает сам.
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        // Место слоя уже посчитано для своего экрана: подгонять его под масштаб не надо.
        WM_DPICHANGED => LRESULT(0),
        // SAFETY: данные пришли от Windows и без изменений уходят в её обычный обработчик.
        _ => unsafe { DefWindowProcW(window, message, wide, long) },
    }
}
