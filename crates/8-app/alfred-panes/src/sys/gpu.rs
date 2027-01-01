//! Видеокарта: устройство и программа, которая рисует точки. Одно на все окна.

use std::cell::RefCell;

use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct2D::{
    D2D1_DEVICE_CONTEXT_OPTIONS_NONE, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1CreateFactory,
    ID2D1DeviceContext, ID2D1Factory1,
};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_11_0,
    D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_FLAG, D3D11_BIND_SHADER_RESOURCE, D3D11_BLEND_DESC,
    D3D11_BLEND_INV_SRC_ALPHA, D3D11_BLEND_ONE, D3D11_BLEND_OP_ADD, D3D11_BUFFER_DESC,
    D3D11_COLOR_WRITE_ENABLE_ALL, D3D11_CPU_ACCESS_READ, D3D11_CPU_ACCESS_WRITE,
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CULL_NONE, D3D11_FILL_SOLID, D3D11_MAP_READ,
    D3D11_MAP_WRITE_DISCARD, D3D11_MAPPED_SUBRESOURCE, D3D11_RASTERIZER_DESC,
    D3D11_RENDER_TARGET_BLEND_DESC, D3D11_RESOURCE_MISC_BUFFER_STRUCTURED, D3D11_SDK_VERSION,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_DYNAMIC, D3D11_USAGE_STAGING,
    D3D11_VIEWPORT, D3D11CreateDevice, ID3D11BlendState, ID3D11Buffer, ID3D11Device,
    ID3D11DeviceContext, ID3D11PixelShader, ID3D11RasterizerState, ID3D11RenderTargetView,
    ID3D11ShaderResourceView, ID3D11Texture2D, ID3D11VertexShader,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{IDXGIDevice, IDXGIDevice3};
use windows::core::Interface;

use super::{Result, What};
use crate::kit::Dot;

/// Программы собраны заранее официальным компилятором Microsoft, см. `shaders/build.sh`.
const PLACE: &[u8] = include_bytes!("../../shaders/dot_vs.dxbc");
const PAINT: &[u8] = include_bytes!("../../shaders/dot_ps.dxbc");

/// Точка, как её читает видеокарта.
#[derive(Clone, Copy)]
#[repr(C)]
struct Bead {
    at: [f32; 2],
    r: f32,
    ink: u32,
}

/// Общее для всех точек кадра.
#[derive(Clone, Copy)]
#[repr(C)]
struct Frame {
    size: [f32; 2],
    scale: f32,
    shape: u32,
}

/// Открытая видеокарта.
pub(crate) struct Gpu {
    pub(super) device: ID3D11Device,
    pub(super) context: ID3D11DeviceContext,
    pub(super) pen: ID2D1DeviceContext,
    place: ID3D11VertexShader,
    paint: ID3D11PixelShader,
    pub(super) blend: ID3D11BlendState,
    pub(super) raster: ID3D11RasterizerState,
    frame: ID3D11Buffer,
    beads: RefCell<Beads>,
    /// Вместо видеокарты считает процессор.
    soft: bool,
}

/// Память под точки: растёт, когда их стало больше.
struct Beads {
    room: usize,
    buffer: ID3D11Buffer,
    view: ID3D11ShaderResourceView,
    /// Точки кадра, чтобы не занимать память заново на каждом.
    list: Vec<Bead>,
}

impl Gpu {
    /// Открыть видеокарту; если её нет или она старая, посчитает процессор.
    pub(crate) fn open() -> Result<Self> {
        Self::open_as(D3D_DRIVER_TYPE_HARDWARE).or_else(|_| Self::open_as(D3D_DRIVER_TYPE_WARP))
    }

    fn open_as(kind: D3D_DRIVER_TYPE) -> Result<Self> {
        let (mut device, mut context) = (None, None);
        // SAFETY: указатели ведут на живые переменные этой функции, уровень и флаги допустимы.
        unsafe {
            D3D11CreateDevice(
                None,
                kind,
                HMODULE::default(),
                // Этот флаг нужен, чтобы Direct2D писал буквы на той же видеокарте.
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&[D3D_FEATURE_LEVEL_11_0]),
                D3D11_SDK_VERSION,
                Some(&raw mut device),
                None,
                Some(&raw mut context),
            )
        }
        .what("видеокарта")?;
        let device = device.what("видеокарта")?;
        let context = context.what("видеокарта")?;
        let pen = pen_of(&device)?;
        let (mut place, mut paint, mut blend, mut raster) = (None, None, None, None);
        let lay = lay();
        let flat = D3D11_RASTERIZER_DESC {
            FillMode: D3D11_FILL_SOLID,
            CullMode: D3D11_CULL_NONE,
            DepthClipEnable: true.into(),
            ..D3D11_RASTERIZER_DESC::default()
        };
        // SAFETY: программы собраны под этот уровень; описания живы до конца вызовов.
        unsafe {
            device
                .CreateVertexShader(PLACE, None, Some(&raw mut place))
                .what("программа точек")?;
            device
                .CreatePixelShader(PAINT, None, Some(&raw mut paint))
                .what("программа точек")?;
            device
                .CreateBlendState(&raw const lay, Some(&raw mut blend))
                .what("наложение точек")?;
            device
                .CreateRasterizerState(&raw const flat, Some(&raw mut raster))
                .what("наложение точек")?;
        }
        Ok(Self {
            frame: buffer::<Frame>(&device, 1, D3D11_BIND_CONSTANT_BUFFER)?,
            beads: RefCell::new(Beads::new(&device, 4_096)?),
            place: place.what("программа точек")?,
            paint: paint.what("программа точек")?,
            blend: blend.what("наложение точек")?,
            raster: raster.what("наложение точек")?,
            soft: kind == D3D_DRIVER_TYPE_WARP,
            device,
            context,
            pen,
        })
    }

    /// Видеокарты нет, кадры считает процессор.
    pub(crate) fn is_soft(&self) -> bool {
        self.soft
    }

    /// Две части программы: где рисовать и какой краской.
    pub(super) fn program(
        &self,
        place: &[u8],
        paint: &[u8],
    ) -> Result<(ID3D11VertexShader, ID3D11PixelShader)> {
        let (mut first, mut second) = (None, None);
        // SAFETY: программы собраны под уровень этой видеокарты.
        unsafe {
            self.device
                .CreateVertexShader(place, None, Some(&raw mut first))
                .what("программа точек")?;
            self.device
                .CreatePixelShader(paint, None, Some(&raw mut second))
                .what("программа точек")?;
        }
        Ok((
            first.what("программа точек")?,
            second.what("программа точек")?,
        ))
    }

    /// Пустая картинка такого размера.
    pub(super) fn texture(
        &self,
        size: [u32; 2],
        binds: D3D11_BIND_FLAG,
    ) -> Result<ID3D11Texture2D> {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: size[0],
            Height: size[1],
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: binds.0 as u32,
            ..D3D11_TEXTURE2D_DESC::default()
        };
        let mut made = None;
        // SAFETY: описание живо до конца вызова, картинка создаётся пустой.
        unsafe {
            self.device
                .CreateTexture2D(&raw const desc, None, Some(&raw mut made))
        }
        .what("картинка на видеокарте")?;
        made.what("картинка на видеокарте")
    }

    /// Прочитать картинку: размер и точки экрана по четыре байта, синий первым.
    pub(super) fn read(&self, from: &ID3D11Texture2D) -> Result<([u32; 2], Vec<u8>)> {
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        let mut copy = None;
        let mut seen = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: копия того же размера и формата; строки читаются только в пределах отображённой
        // памяти: `Height` строк по `Width` точек с шагом RowPitch, который не меньше строки.
        unsafe {
            from.GetDesc(&raw mut desc);
            desc.Usage = D3D11_USAGE_STAGING;
            desc.BindFlags = 0;
            desc.MiscFlags = 0;
            desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            self.device
                .CreateTexture2D(&raw const desc, None, Some(&raw mut copy))
                .what("копия кадра")?;
            let copy = copy.what("копия кадра")?;
            self.context.CopyResource(&copy, from);
            self.context
                .Map(&copy, 0, D3D11_MAP_READ, 0, Some(&raw mut seen))
                .what("копия кадра")?;
            let row = desc.Width as usize * 4;
            let mut pixels = Vec::with_capacity(row * desc.Height as usize);
            for y in 0..desc.Height as usize {
                let start = seen.pData.cast::<u8>().add(y * seen.RowPitch as usize);
                pixels.extend_from_slice(std::slice::from_raw_parts(start, row));
            }
            self.context.Unmap(&copy, 0);
            Ok(([desc.Width, desc.Height], pixels))
        }
    }

    /// Отдать системе всё, что драйвер держит про запас: окна закрыты или свёрнуты.
    pub(crate) fn relax(&self) {
        // SAFETY: устройство и контекст живы; после ClearState привязанных ресурсов нет.
        unsafe {
            self.context.ClearState();
            self.context.Flush();
            if let Ok(dxgi) = self.device.cast::<IDXGIDevice3>() {
                dxgi.Trim();
            }
        }
    }

    /// Нарисовать точки одним заходом.
    pub(super) fn dots(
        &self,
        into: &ID3D11RenderTargetView,
        size: [u32; 2],
        scale: f32,
        shape: u8,
        dots: &[Dot],
    ) -> Result<()> {
        if dots.is_empty() {
            return Ok(());
        }
        let mut beads = self.beads.borrow_mut();
        if dots.len() > beads.room {
            *beads = Beads::new(&self.device, dots.len().next_power_of_two())?;
        }
        beads.list.clear();
        beads.list.extend(dots.iter().map(|dot| Bead {
            at: dot.at,
            r: dot.r,
            ink: u32::from_le_bytes(dot.ink.0),
        }));
        let [wide, high] = size.map(|side| side as f32);
        let frame = Frame {
            size: [wide, high],
            scale,
            shape: u32::from(shape),
        };
        self.write(&beads.buffer, &beads.list)?;
        self.write(&self.frame, &[frame])?;
        let view = D3D11_VIEWPORT {
            Width: wide,
            Height: high,
            MaxDepth: 1.0,
            ..D3D11_VIEWPORT::default()
        };
        // SAFETY: всё, что привязывается, создано этим же устройством и живо до конца вызова.
        unsafe {
            let context = &self.context;
            context.OMSetRenderTargets(Some(&[Some(into.clone())]), None);
            context.OMSetBlendState(&self.blend, None, u32::MAX);
            context.RSSetState(&self.raster);
            context.RSSetViewports(Some(&[view]));
            context.IASetInputLayout(None);
            context.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            context.VSSetShader(&self.place, None);
            context.PSSetShader(&self.paint, None);
            context.VSSetConstantBuffers(0, Some(&[Some(self.frame.clone())]));
            context.PSSetConstantBuffers(0, Some(&[Some(self.frame.clone())]));
            context.VSSetShaderResources(0, Some(&[Some(beads.view.clone())]));
            context.DrawInstanced(4, dots.len() as u32, 0, 0);
            context.OMSetRenderTargets(None, None);
        }
        Ok(())
    }

    /// Записать данные кадра. Прежнее содержимое пропадает, ждать видеокарту не нужно.
    pub(super) fn write<T: Copy>(&self, buffer: &ID3D11Buffer, data: &[T]) -> Result<()> {
        let mut desc = D3D11_BUFFER_DESC::default();
        let mut place = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: буфер жив; записывается не больше его длины, которую он сам и называет.
        unsafe {
            buffer.GetDesc(&raw mut desc);
            let bytes = size_of_val(data).min(desc.ByteWidth as usize);
            self.context
                .Map(buffer, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&raw mut place))
                .what("данные кадра")?;
            std::ptr::copy_nonoverlapping(data.as_ptr().cast::<u8>(), place.pData.cast(), bytes);
            self.context.Unmap(buffer, 0);
        }
        Ok(())
    }
}

impl Beads {
    fn new(device: &ID3D11Device, room: usize) -> Result<Self> {
        let (buffer, view) = table::<Bead>(device, room)?;
        Ok(Self {
            room,
            buffer,
            view,
            list: Vec::with_capacity(room),
        })
    }
}

/// Таблица, которую программа пишет на каждом кадре, а видеокарта читает.
pub(super) fn table<T: Copy>(
    device: &ID3D11Device,
    room: usize,
) -> Result<(ID3D11Buffer, ID3D11ShaderResourceView)> {
    let buffer = buffer::<T>(device, room, D3D11_BIND_SHADER_RESOURCE)?;
    let mut view = None;
    // SAFETY: ресурс создан этим же устройством, без описания берётся весь целиком.
    unsafe { device.CreateShaderResourceView(&buffer, None, Some(&raw mut view)) }
        .what("память точек")?;
    Ok((buffer, view.what("память точек")?))
}

/// Точки ложатся поверх листа; краска уже умножена на плотность.
fn lay() -> D3D11_BLEND_DESC {
    let mut desc = D3D11_BLEND_DESC::default();
    desc.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
        BlendEnable: true.into(),
        SrcBlend: D3D11_BLEND_ONE,
        DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
        BlendOp: D3D11_BLEND_OP_ADD,
        SrcBlendAlpha: D3D11_BLEND_ONE,
        DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
        BlendOpAlpha: D3D11_BLEND_OP_ADD,
        RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
    };
    desc
}

pub(super) fn buffer<T: Copy>(
    device: &ID3D11Device,
    count: usize,
    binds: D3D11_BIND_FLAG,
) -> Result<ID3D11Buffer> {
    let table = binds.0 & D3D11_BIND_SHADER_RESOURCE.0 != 0;
    let desc = D3D11_BUFFER_DESC {
        ByteWidth: (count * size_of::<T>()) as u32,
        Usage: D3D11_USAGE_DYNAMIC,
        BindFlags: binds.0 as u32,
        CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
        MiscFlags: if table {
            D3D11_RESOURCE_MISC_BUFFER_STRUCTURED.0 as u32
        } else {
            0
        },
        StructureByteStride: size_of::<T>() as u32,
    };
    let mut made = None;
    // SAFETY: описание живо до конца вызова, начальных данных нет.
    unsafe { device.CreateBuffer(&raw const desc, None, Some(&raw mut made)) }
        .what("память видеокарты")?;
    made.what("память видеокарты")
}

fn pen_of(device: &ID3D11Device) -> Result<ID2D1DeviceContext> {
    // SAFETY: видеокарта открыта с правом рисовать через Direct2D.
    unsafe {
        let factory: ID2D1Factory1 =
            D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).what("перо Windows")?;
        let dxgi: IDXGIDevice = device.cast().what("перо Windows")?;
        factory
            .CreateDevice(&dxgi)
            .and_then(|device| device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE))
            .what("перо Windows")
    }
}
