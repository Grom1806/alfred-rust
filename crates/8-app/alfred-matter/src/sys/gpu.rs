//! Видеокарта: устройство, память и программы на ней.

use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_11_0,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_FLAG, D3D11_BIND_INDEX_BUFFER,
    D3D11_BIND_SHADER_RESOURCE, D3D11_BIND_UNORDERED_ACCESS, D3D11_BUFFER_DESC,
    D3D11_CPU_ACCESS_READ, D3D11_CPU_ACCESS_WRITE, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
    D3D11_MAP_READ, D3D11_MAP_WRITE_DISCARD, D3D11_MAPPED_SUBRESOURCE,
    D3D11_RESOURCE_MISC_BUFFER_STRUCTURED, D3D11_SDK_VERSION, D3D11_SUBRESOURCE_DATA,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE, D3D11_USAGE_DEFAULT, D3D11_USAGE_DYNAMIC,
    D3D11_USAGE_IMMUTABLE, D3D11_USAGE_STAGING, D3D11CreateDevice, ID3D11Buffer, ID3D11Device,
    ID3D11DeviceContext, ID3D11Resource, ID3D11ShaderResourceView, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT, DXGI_FORMAT_R8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{
    DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_QUERY_VIDEO_MEMORY_INFO, IDXGIAdapter3, IDXGIDevice,
    IDXGIDevice3,
};
use windows::core::Interface;

use super::{Result, What};

/// Открытая видеокарта.
pub(crate) struct Gpu {
    pub(super) device: ID3D11Device,
    pub(super) context: ID3D11DeviceContext,
}

/// Кто и как часто пишет в память.
#[derive(Clone, Copy)]
pub(super) enum Writer {
    /// Никто: содержимое дано сразу.
    Nobody,
    /// Программа, но редко: раз в перетекание.
    Seldom,
    /// Программа на каждом кадре.
    EachFrame,
    /// Сама видеокарта.
    Gpu,
}

/// Таблица в памяти видеокарты, которую читают шейдеры.
pub(super) struct Table {
    pub(super) buffer: ID3D11Buffer,
    pub(super) view: ID3D11ShaderResourceView,
}

/// Картинка в памяти видеокарты.
pub(super) struct Picture {
    pub(super) texture: ID3D11Texture2D,
    pub(super) view: ID3D11ShaderResourceView,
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
        Ok(Self {
            device: device.what("видеокарта")?,
            context: context.what("видеокарта")?,
        })
    }

    /// Её название: по нему читают замеры.
    pub(crate) fn name(&self) -> String {
        // SAFETY: устройство живо, описание целиком принадлежит нам.
        let described = unsafe {
            self.device
                .cast::<IDXGIDevice>()
                .and_then(|dxgi| dxgi.GetAdapter())
                .and_then(|adapter| adapter.GetDesc())
        };
        described.map_or_else(
            |_| String::from("неизвестна"),
            |desc| {
                let end = desc.Description.iter().position(|c| *c == 0);
                String::from_utf16_lossy(&desc.Description[..end.unwrap_or(desc.Description.len())])
            },
        )
    }

    /// Сколько памяти видеокарты занимает программа, в байтах. На старых Windows неизвестно.
    pub(crate) fn memory(&self) -> Option<u64> {
        let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
        // SAFETY: устройство живо, `info` нужного размера живёт до конца вызова.
        unsafe {
            let dxgi: IDXGIDevice = self.device.cast().ok()?;
            let adapter: IDXGIAdapter3 = dxgi.GetAdapter().ok()?.cast().ok()?;
            adapter
                .QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &raw mut info)
                .ok()?;
        }
        Some(info.CurrentUsage)
    }

    /// Отдать системе всё, что драйвер держит про запас: сцена пуста, рисовать нечего.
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

    /// Память под `count` записей; `first` задаёт начальное содержимое.
    pub(super) fn buffer<T: Copy>(
        &self,
        count: usize,
        writer: Writer,
        binds: D3D11_BIND_FLAG,
        first: Option<&[T]>,
    ) -> Result<ID3D11Buffer> {
        let (usage, access) = usage_of(writer);
        // Константы и индексы читаются своим путём, всё остальное записями.
        let plain = (D3D11_BIND_CONSTANT_BUFFER | D3D11_BIND_INDEX_BUFFER).0;
        let structured = binds.0 & plain == 0;
        let desc = D3D11_BUFFER_DESC {
            ByteWidth: (count * size_of::<T>()) as u32,
            Usage: usage,
            BindFlags: binds.0 as u32,
            CPUAccessFlags: access,
            MiscFlags: if structured {
                D3D11_RESOURCE_MISC_BUFFER_STRUCTURED.0 as u32
            } else {
                0
            },
            StructureByteStride: size_of::<T>() as u32,
        };
        let first = first
            .filter(|data| data.len() == count)
            .map(|data| D3D11_SUBRESOURCE_DATA {
                pSysMem: data.as_ptr().cast(),
                ..D3D11_SUBRESOURCE_DATA::default()
            });
        let mut made = None;
        // SAFETY: описание и начальные данные живы до конца вызова, их длина сверена выше.
        unsafe {
            self.device.CreateBuffer(
                &raw const desc,
                first.as_ref().map(std::ptr::from_ref),
                Some(&raw mut made),
            )
        }
        .what("память видеокарты")?;
        made.what("память видеокарты")
    }

    /// Таблица записей для чтения шейдером.
    pub(super) fn table<T: Copy>(&self, count: usize, writer: Writer) -> Result<Table> {
        let binds = match writer {
            Writer::Gpu => D3D11_BIND_SHADER_RESOURCE | D3D11_BIND_UNORDERED_ACCESS,
            _ => D3D11_BIND_SHADER_RESOURCE,
        };
        let buffer = self.buffer::<T>(count, writer, binds, None)?;
        let view = self.view(&buffer)?;
        Ok(Table { buffer, view })
    }

    fn view(&self, what: &impl Interface) -> Result<ID3D11ShaderResourceView> {
        let mut view = None;
        // SAFETY: ресурс создан этим же устройством, без описания берётся весь целиком.
        unsafe {
            let resource: ID3D11Resource = what.cast().what("вид на память")?;
            self.device
                .CreateShaderResourceView(&resource, None, Some(&raw mut view))
        }
        .what("вид на память")?;
        view.what("вид на память")
    }

    /// Картинка `size`; `binds` добавляет к чтению другие роли.
    pub(super) fn picture(
        &self,
        size: [u32; 2],
        format: DXGI_FORMAT,
        binds: D3D11_BIND_FLAG,
    ) -> Result<Picture> {
        let binds = binds | D3D11_BIND_SHADER_RESOURCE;
        let texture = self.texture(size, format, binds, Writer::Seldom)?;
        let view = self.view(&texture)?;
        Ok(Picture { texture, view })
    }

    pub(super) fn texture(
        &self,
        [width, height]: [u32; 2],
        format: DXGI_FORMAT,
        binds: D3D11_BIND_FLAG,
        writer: Writer,
    ) -> Result<ID3D11Texture2D> {
        let (usage, access) = usage_of(writer);
        let desc = D3D11_TEXTURE2D_DESC {
            Width: width.max(1),
            Height: height.max(1),
            MipLevels: 1,
            ArraySize: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: usage,
            BindFlags: binds.0 as u32,
            CPUAccessFlags: access,
            MiscFlags: 0,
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

    /// Прочитать картинку обратно в память программы, по четыре байта на точку.
    pub(super) fn read(&self, from: &ID3D11Texture2D) -> Result<([u32; 2], Vec<[u8; 4]>)> {
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: картинка жива, описание наше.
        unsafe { from.GetDesc(&raw mut desc) };
        desc.Usage = D3D11_USAGE_STAGING;
        desc.BindFlags = 0;
        desc.MiscFlags = 0;
        desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
        let size = [desc.Width, desc.Height];
        let [width, height] = size.map(|side| side as usize);
        let mut pixels = Vec::with_capacity(width * height);
        let mut copy = None;
        // SAFETY: копия того же размера и формата; строки читаются только в пределах отображённой
        // памяти: `height` строк по `width` точек с шагом RowPitch, который не меньше строки.
        unsafe {
            self.device
                .CreateTexture2D(&raw const desc, None, Some(&raw mut copy))
                .what("копия картинки")?;
            let copy = copy.what("копия картинки")?;
            self.context.CopyResource(&copy, from);
            let mut seen = D3D11_MAPPED_SUBRESOURCE::default();
            self.context
                .Map(&copy, 0, D3D11_MAP_READ, 0, Some(&raw mut seen))
                .what("чтение картинки")?;
            for row in 0..height {
                let start = seen.pData.cast::<u8>().add(row * seen.RowPitch as usize);
                pixels.extend_from_slice(std::slice::from_raw_parts(start.cast(), width));
            }
            self.context.Unmap(&copy, 0);
        }
        Ok((size, pixels))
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

    /// Заменить редкие данные целиком. Данные другой длины не пишутся: это ошибка вызывающего.
    pub(super) fn refill<T: Copy>(&self, buffer: &ID3D11Buffer, data: &[T]) {
        let mut desc = D3D11_BUFFER_DESC::default();
        // SAFETY: буфер жив, и данных в срезе ровно столько, сколько видеокарта из него прочтёт.
        unsafe {
            buffer.GetDesc(&raw mut desc);
            let fits = size_of_val(data) == desc.ByteWidth as usize;
            debug_assert!(fits, "длина данных и таблицы разная");
            if fits {
                self.context
                    .UpdateSubresource(buffer, 0, None, data.as_ptr().cast(), 0, 0);
            }
        }
    }

    /// Заменить картинку, в которой по байту на точку. Данные другой длины не пишутся.
    pub(super) fn repaint(&self, picture: &ID3D11Texture2D, bytes: &[u8]) {
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: картинка жива; формат и длина сверены, строка занимает `Width` байт.
        unsafe {
            picture.GetDesc(&raw mut desc);
            let whole = desc.Width as usize * desc.Height as usize;
            let fits = desc.Format == DXGI_FORMAT_R8_UNORM && bytes.len() == whole;
            debug_assert!(fits, "длина данных и картинки разная");
            if fits {
                let row = desc.Width;
                self.context
                    .UpdateSubresource(picture, 0, None, bytes.as_ptr().cast(), row, 0);
            }
        }
    }
}

fn usage_of(writer: Writer) -> (D3D11_USAGE, u32) {
    match writer {
        Writer::Nobody => (D3D11_USAGE_IMMUTABLE, 0),
        Writer::Seldom | Writer::Gpu => (D3D11_USAGE_DEFAULT, 0),
        Writer::EachFrame => (D3D11_USAGE_DYNAMIC, D3D11_CPU_ACCESS_WRITE.0 as u32),
    }
}

/// Программы видеокарты, собранные заранее официальным компилятором Microsoft. Собирать их при
/// каждом запуске значило бы держать в памяти целый компилятор и ждать его.
macro_rules! shader {
    ($name:literal) => {
        include_bytes!(concat!("../../shaders/", $name, ".dxbc"))
    };
}
pub(super) use shader;
