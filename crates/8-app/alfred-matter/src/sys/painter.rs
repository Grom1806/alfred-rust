//! Рисование: один шаг всех точек и один кадр.

use windows::Win32::Graphics::Direct3D::D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_INDEX_BUFFER, D3D11_BIND_RENDER_TARGET,
    D3D11_BIND_SHADER_RESOURCE, D3D11_BLEND, D3D11_BLEND_DESC, D3D11_BLEND_INV_SRC_ALPHA,
    D3D11_BLEND_ONE, D3D11_BLEND_OP, D3D11_BLEND_OP_ADD, D3D11_BLEND_OP_MAX, D3D11_CLEAR_DEPTH,
    D3D11_COLOR_WRITE_ENABLE_ALL, D3D11_COMPARISON_LESS_EQUAL, D3D11_COMPARISON_NEVER,
    D3D11_CULL_NONE, D3D11_DEPTH_STENCIL_DESC, D3D11_DEPTH_WRITE_MASK_ALL,
    D3D11_DEPTH_WRITE_MASK_ZERO, D3D11_FILL_SOLID, D3D11_FILTER_MIN_MAG_MIP_LINEAR,
    D3D11_RASTERIZER_DESC, D3D11_RENDER_TARGET_BLEND_DESC, D3D11_SAMPLER_DESC,
    D3D11_TEXTURE_ADDRESS_CLAMP, D3D11_VIEWPORT, ID3D11BlendState, ID3D11Buffer,
    ID3D11ComputeShader, ID3D11DepthStencilState, ID3D11DeviceContext, ID3D11PixelShader,
    ID3D11RasterizerState, ID3D11RenderTargetView, ID3D11SamplerState, ID3D11ShaderResourceView,
    ID3D11UnorderedAccessView, ID3D11VertexShader,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R8_UNORM, DXGI_FORMAT_R32_UINT};

use super::gpu::{Gpu, Picture, Table, Writer, shader};
use super::letters::Letters;
use super::notes::Notes;
use super::sheets::Sheets;
use super::surface::Surface;
use super::{Result, What};
use crate::cloud::Dot;
use crate::flow::{MAP, Order};
use crate::live::Note;
use crate::scene::MAX_PARTS;
use crate::sound::STEPS;
use crate::stage::{Frame, Stage};

/// Байт на точку в полёте, см. `Grain` в `common.hlsli`.
const GRAIN: usize = 80;
/// Точек на один вызов вычислительной программы.
const GROUP: usize = 256;

/// Строк в таблице мест: по три на часть и по четверти на то, насколько она приглушена, для
/// прежней и для новой фигуры.
const ROWS: usize = 2 * (3 * MAX_PARTS + MAX_PARTS / 4);

struct Shaders {
    step: ID3D11ComputeShader,
    body: Pair,
    edge: Pair,
    mark: Pair,
    cast: Pair,
    blur: [Pair; 2],
    cover: Pair,
}

/// Программы вершин и точек экрана, которые работают вместе.
#[derive(Clone)]
pub(super) struct Pair(ID3D11VertexShader, ID3D11PixelShader);

struct Blends {
    /// Обычное наложение с прозрачностью.
    over: ID3D11BlendState,
    /// Остаётся большее: тени не складываются в черноту.
    most: ID3D11BlendState,
}

struct Depths {
    /// Проверять и записывать.
    write: ID3D11DepthStencilState,
    /// Только проверять: сглаженный край не должен закрывать соседей.
    look: ID3D11DepthStencilState,
    /// Не участвует.
    off: ID3D11DepthStencilState,
}

/// Тень в четверть экрана: две картинки, чтобы размывать туда и обратно.
struct Shadow {
    size: [u32; 2],
    pictures: [(Picture, ID3D11RenderTargetView); 2],
}

/// Всё, что нужно для рисования.
pub(crate) struct Painter {
    count: usize,
    shaders: Shaders,
    blends: Blends,
    depths: Depths,
    flat: ID3D11RasterizerState,
    smooth: ID3D11SamplerState,
    frame: ID3D11Buffer,
    corners: ID3D11Buffer,
    grains: Table,
    grains_write: ID3D11UnorderedAccessView,
    /// Прежние и новые места точек.
    dots: [Table; 2],
    places: Table,
    loud: Table,
    orders: [Picture; 2],
    shadow: Option<Shadow>,
    sheets: Sheets,
    notes: Notes,
}

impl Painter {
    /// Подготовить видеокарту к `count` точкам.
    pub(crate) fn new(gpu: &Gpu, count: usize) -> Result<Self> {
        let grains = gpu.table::<[u8; GRAIN]>(count, Writer::Gpu)?;
        let corners: Vec<u32> = (0..count as u32)
            .flat_map(|dot| [0, 1, 2, 2, 1, 3].map(|corner| dot * 4 + corner))
            .collect();
        let order = || {
            gpu.picture(
                MAP.map(|side| side as u32),
                DXGI_FORMAT_R8_UNORM,
                D3D11_BIND_SHADER_RESOURCE,
            )
        };
        Ok(Self {
            count,
            shaders: Shaders::new(gpu)?,
            blends: Blends::new(gpu)?,
            depths: Depths::new(gpu)?,
            flat: flat(gpu)?,
            smooth: smooth(gpu)?,
            frame: gpu.buffer::<u8>(
                size_of::<Frame>(),
                Writer::EachFrame,
                D3D11_BIND_CONSTANT_BUFFER,
                None,
            )?,
            corners: gpu.buffer(
                corners.len(),
                Writer::Nobody,
                D3D11_BIND_INDEX_BUFFER,
                Some(&corners),
            )?,
            grains_write: writable(gpu, &grains)?,
            grains,
            dots: [
                gpu.table::<Dot>(count, Writer::Seldom)?,
                gpu.table::<Dot>(count, Writer::Seldom)?,
            ],
            places: gpu.table::<[f32; 4]>(ROWS, Writer::EachFrame)?,
            loud: gpu.table::<f32>(STEPS, Writer::EachFrame)?,
            orders: [order()?, order()?],
            shadow: None,
            sheets: Sheets::new(gpu)?,
            notes: Notes::new(gpu)?,
        })
    }

    /// Точкам назначены новые места: прежние новые становятся прежними.
    pub(crate) fn aim(&mut self, gpu: &Gpu, dots: &[Dot], orders: [Option<&Order>; 2]) {
        self.dots.swap(0, 1);
        gpu.refill(&self.dots[1].buffer, dots);
        for (picture, order) in self.orders.iter().zip(orders) {
            if let Some(order) = order {
                gpu.repaint(&picture.texture, order);
            }
        }
    }

    /// Отпустить память, которая зависит от экрана: в покое она не нужна.
    pub(crate) fn relax(&mut self) {
        self.shadow = None;
    }

    /// Сдвинуть все точки на шаг.
    pub(crate) fn step(&self, gpu: &Gpu, stage: &Stage) -> Result<()> {
        gpu.write(&self.frame, std::slice::from_ref(stage.frame()))?;
        let mut rows = [[0.0_f32; 4]; ROWS];
        let (places, quiet) = rows.split_at_mut(2 * 3 * MAX_PARTS);
        let stands = stage.settings().iter().flat_map(|side| &side.places);
        for (row, place) in places.as_chunks_mut::<3>().0.iter_mut().zip(stands) {
            *row = place.0;
        }
        let dims = stage.dims().as_flattened().as_chunks::<4>().0;
        quiet.copy_from_slice(dims);
        gpu.write(&self.places.buffer, &rows)?;
        let mut loud = [0.0; STEPS];
        stage.loudness(&mut loud);
        gpu.write(&self.loud.buffer, &loud)?;

        let context = &gpu.context;
        let views = [&self.dots[0], &self.dots[1], &self.places, &self.loud];
        let views = views.map(|table| Some(table.view.clone()));
        let into = Some(self.grains_write.clone());
        let nothing: Option<ID3D11UnorderedAccessView> = None;
        // SAFETY: все ресурсы созданы этим же устройством и живут дольше вызовов; точки
        // отвязываются в конце, чтобы их могли читать программы рисования.
        unsafe {
            // Каждый кадр начинается с чистого листа: ни прошлый кадр, ни Direct2D, который пишет
            // буквы на этом же устройстве, не оставляют в нём своих настроек.
            context.ClearState();
            context.CSSetShader(&self.shaders.step, None);
            context.CSSetConstantBuffers(0, Some(&[Some(self.frame.clone())]));
            context.CSSetShaderResources(0, Some(&views));
            context.CSSetUnorderedAccessViews(0, 1, Some(&raw const into), None);
            context.Dispatch(self.count.div_ceil(GROUP) as u32, 1, 1);
            context.CSSetUnorderedAccessViews(0, 1, Some(&raw const nothing), None);
        }
        Ok(())
    }

    /// Нарисовать кадр. `letters` лежат на уходящем и на пришедшем листе, `notes` поверх всего и во
    /// столько-то раз крупнее обычных.
    pub(crate) fn draw<'a>(
        &mut self,
        gpu: &Gpu,
        surface: &Surface,
        stage: &Stage,
        letters: [Option<&Letters>; 2],
        (notes, zoom): (impl Iterator<Item = (&'a Note, &'a Letters)>, f32),
    ) -> Result<()> {
        let shadow = match self.shadow.take() {
            Some(shadow) if shadow.fits(surface, stage) => shadow,
            _ => Shadow::new(gpu, surface, stage)?,
        };
        self.prepare(gpu);
        self.cast_shadow(gpu, &shadow);
        self.lay_ground(gpu, surface, &shadow);
        // SAFETY: это состояние глубины создано этим же устройством.
        unsafe { gpu.context.OMSetDepthStencilState(&self.depths.look, 0) };
        for (i, sheet) in stage.sheets().iter().enumerate() {
            if let (Some(sheet), Some(letters)) = (sheet, letters[i]) {
                self.sheets.lay(gpu, sheet, letters, &self.orders[i])?;
            }
        }
        self.put_dots(gpu);
        // SAFETY: это состояние глубины создано этим же устройством.
        unsafe { gpu.context.OMSetDepthStencilState(&self.depths.off, 0) };
        self.notes.lay(gpu, notes, zoom)?;
        self.shadow = Some(shadow);
        Ok(())
    }

    /// Кадр из одних надписей: точек на экране нет, и считать их незачем.
    pub(crate) fn jot<'a>(
        &self,
        gpu: &Gpu,
        surface: &Surface,
        stage: &Stage,
        (notes, zoom): (impl Iterator<Item = (&'a Note, &'a Letters)>, f32),
    ) -> Result<()> {
        gpu.write(&self.frame, std::slice::from_ref(stage.frame()))?;
        let context = &gpu.context;
        // SAFETY: только возвращает настройки к начальным, как и в `step`.
        unsafe { context.ClearState() };
        self.prepare(gpu);
        // SAFETY: цель кадра и настройки созданы этим же устройством и живут дольше кадра.
        unsafe {
            context.RSSetViewports(Some(&[viewport(surface.size)]));
            context.OMSetRenderTargets(Some(&[Some(surface.target.clone())]), None);
            context.ClearRenderTargetView(&surface.target, &[0.0; 4]);
            context.OMSetBlendState(&self.blends.over, None, u32::MAX);
            context.OMSetDepthStencilState(&self.depths.off, 0);
        }
        self.notes.lay(gpu, notes, zoom)
    }

    fn prepare(&self, gpu: &Gpu) {
        let context = &gpu.context;
        let frame = [Some(self.frame.clone())];
        let grains = [Some(self.grains.view.clone())];
        // SAFETY: ресурсы этого же устройства, живут дольше кадра.
        unsafe {
            context.VSSetConstantBuffers(0, Some(&frame));
            context.PSSetConstantBuffers(0, Some(&frame));
            context.VSSetShaderResources(0, Some(&grains));
            context.PSSetSamplers(0, Some(&[Some(self.smooth.clone())]));
            context.RSSetState(&self.flat);
            context.IASetIndexBuffer(&self.corners, DXGI_FORMAT_R32_UINT, 0);
            context.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        }
    }

    /// Все точки разом парой программ `pair`.
    ///
    /// # Safety
    /// Цель рисования привязана, ресурсы кадра подготовлены в [`Self::prepare`].
    unsafe fn all_dots(&self, context: &ID3D11DeviceContext, pair: &Pair) {
        // SAFETY: индексов ровно шесть на точку, буфер создан под `count` точек.
        unsafe {
            pair.bind(context);
            context.DrawIndexed(6 * self.count as u32, 0, 0);
        }
    }

    fn cast_shadow(&self, gpu: &Gpu, shadow: &Shadow) {
        let context = &gpu.context;
        let [(first, first_target), (second, second_target)] = &shadow.pictures;
        // SAFETY: картинка не бывает сразу и целью, и источником: перед сменой цели источник
        // отвязан. Всё создано этим же устройством.
        unsafe {
            context.RSSetViewports(Some(&[viewport(shadow.size)]));
            context.PSSetShaderResources(0, Some(&NOTHING));
            context.OMSetDepthStencilState(&self.depths.off, 0);
            context.OMSetRenderTargets(Some(&[Some(first_target.clone())]), None);
            context.ClearRenderTargetView(first_target, &[0.0; 4]);
            context.OMSetBlendState(&self.blends.most, None, u32::MAX);
            self.all_dots(context, &self.shaders.cast);
            context.OMSetBlendState(None, None, u32::MAX);
            let [across, down] = &self.shaders.blur;
            for (pair, from, into) in [(across, first, second_target), (down, second, first_target)]
            {
                context.PSSetShaderResources(0, Some(&NOTHING));
                context.OMSetRenderTargets(Some(&[Some(into.clone())]), None);
                context.PSSetShaderResources(0, Some(&[Some(from.view.clone())]));
                pair.bind(context);
                context.Draw(3, 0);
            }
        }
    }

    /// Чистый прозрачный кадр и тень на нём.
    fn lay_ground(&self, gpu: &Gpu, surface: &Surface, shadow: &Shadow) {
        let context = &gpu.context;
        // SAFETY: цель и глубина одного размера, тень больше не является целью.
        unsafe {
            context.RSSetViewports(Some(&[viewport(surface.size)]));
            context.OMSetRenderTargets(Some(&[Some(surface.target.clone())]), &surface.depth);
            context.ClearRenderTargetView(&surface.target, &[0.0; 4]);
            let all = D3D11_CLEAR_DEPTH.0;
            context.ClearDepthStencilView(&surface.depth, all, 1.0, 0);
            context.OMSetBlendState(&self.blends.over, None, u32::MAX);
            let cast = [Some(shadow.pictures[0].0.view.clone())];
            context.PSSetShaderResources(0, Some(&cast));
            self.shaders.cover.bind(context);
            context.Draw(3, 0);
        }
    }

    /// Сначала сплошные кружки с глубиной, затем их сглаженные края, затем тёмные точки сверху.
    fn put_dots(&self, gpu: &Gpu) {
        let context = &gpu.context;
        // SAFETY: цель кадра привязана в `lay_ground`, точки привязаны в `prepare`.
        unsafe {
            context.OMSetBlendState(None, None, u32::MAX);
            context.OMSetDepthStencilState(&self.depths.write, 0);
            self.all_dots(context, &self.shaders.body);
            context.OMSetBlendState(&self.blends.over, None, u32::MAX);
            context.OMSetDepthStencilState(&self.depths.look, 0);
            self.all_dots(context, &self.shaders.edge);
            self.all_dots(context, &self.shaders.mark);
        }
    }
}

const NOTHING: [Option<ID3D11ShaderResourceView>; 2] = [None, None];

impl Shadow {
    fn new(gpu: &Gpu, surface: &Surface, stage: &Stage) -> Result<Self> {
        let size = Self::size_for(surface, stage);
        let picture = || {
            let picture = gpu.picture(size, DXGI_FORMAT_R8_UNORM, D3D11_BIND_RENDER_TARGET)?;
            let mut target = None;
            // SAFETY: картинка создана этим же устройством с ролью цели.
            unsafe {
                gpu.device
                    .CreateRenderTargetView(&picture.texture, None, Some(&raw mut target))
            }
            .what("тень")?;
            Ok((picture, target.what("тень")?))
        };
        Ok(Self {
            size,
            pictures: [picture()?, picture()?],
        })
    }

    /// Четверть экрана в единицах Windows, а не в его точках: на плотном экране тень та же.
    fn size_for(surface: &Surface, stage: &Stage) -> [u32; 2] {
        let scale = stage.frame().view[2].max(0.5);
        surface
            .size
            .map(|side| (side as f32 / scale / 4.0).ceil().max(1.0) as u32)
    }

    fn fits(&self, surface: &Surface, stage: &Stage) -> bool {
        self.size == Self::size_for(surface, stage)
    }
}

impl Pair {
    pub(super) fn new(gpu: &Gpu, corners: &[u8], points: &[u8]) -> Result<Self> {
        let (mut vertex, mut pixel) = (None, None);
        // SAFETY: байты программ собраны официальным компилятором и лежат внутри нашей же
        // программы; видеокарта проверяет их подпись сама.
        unsafe {
            gpu.device
                .CreateVertexShader(corners, None, Some(&raw mut vertex))
                .what("программа видеокарты")?;
            gpu.device
                .CreatePixelShader(points, None, Some(&raw mut pixel))
                .what("программа видеокарты")?;
        }
        Ok(Self(
            vertex.what("программа видеокарты")?,
            pixel.what("программа видеокарты")?,
        ))
    }

    /// # Safety
    /// Контекст того же устройства, на котором созданы программы.
    pub(super) unsafe fn bind(&self, context: &ID3D11DeviceContext) {
        // SAFETY: обеспечено вызывающим.
        unsafe {
            context.VSSetShader(&self.0, None);
            context.PSSetShader(&self.1, None);
        }
    }
}

impl Shaders {
    fn new(gpu: &Gpu) -> Result<Self> {
        let mut step = None;
        // SAFETY: см. `Pair::new`.
        unsafe {
            gpu.device
                .CreateComputeShader(shader!("sim"), None, Some(&raw mut step))
        }
        .what("программа видеокарты")?;
        let smooth = shader!("smooth_ps");
        let screen = shader!("screen_vs");
        Ok(Self {
            step: step.what("программа видеокарты")?,
            body: Pair::new(gpu, shader!("body_vs"), shader!("body_ps"))?,
            edge: Pair::new(gpu, shader!("edge_vs"), smooth)?,
            mark: Pair::new(gpu, shader!("mark_vs"), smooth)?,
            cast: Pair::new(gpu, shader!("shadow_vs"), shader!("shadow_ps"))?,
            blur: [
                Pair::new(gpu, screen, shader!("blur_x_ps"))?,
                Pair::new(gpu, screen, shader!("blur_y_ps"))?,
            ],
            cover: Pair::new(gpu, screen, shader!("cover_ps"))?,
        })
    }
}

impl Blends {
    fn new(gpu: &Gpu) -> Result<Self> {
        let blend = |operation: D3D11_BLEND_OP, rest: D3D11_BLEND| {
            let mut desc = D3D11_BLEND_DESC::default();
            desc.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
                BlendEnable: true.into(),
                SrcBlend: D3D11_BLEND_ONE,
                DestBlend: rest,
                BlendOp: operation,
                SrcBlendAlpha: D3D11_BLEND_ONE,
                DestBlendAlpha: rest,
                BlendOpAlpha: operation,
                RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
            };
            let mut made = None;
            // SAFETY: описание живо до конца вызова.
            unsafe {
                gpu.device
                    .CreateBlendState(&raw const desc, Some(&raw mut made))
            }
            .what("наложение")?;
            made.what("наложение")
        };
        Ok(Self {
            over: blend(D3D11_BLEND_OP_ADD, D3D11_BLEND_INV_SRC_ALPHA)?,
            most: blend(D3D11_BLEND_OP_MAX, D3D11_BLEND_ONE)?,
        })
    }
}

impl Depths {
    fn new(gpu: &Gpu) -> Result<Self> {
        let depth = |on: bool, write: bool| {
            let desc = D3D11_DEPTH_STENCIL_DESC {
                DepthEnable: on.into(),
                DepthWriteMask: if write {
                    D3D11_DEPTH_WRITE_MASK_ALL
                } else {
                    D3D11_DEPTH_WRITE_MASK_ZERO
                },
                DepthFunc: D3D11_COMPARISON_LESS_EQUAL,
                ..D3D11_DEPTH_STENCIL_DESC::default()
            };
            let mut made = None;
            // SAFETY: описание живо до конца вызова.
            unsafe {
                gpu.device
                    .CreateDepthStencilState(&raw const desc, Some(&raw mut made))
            }
            .what("глубина")?;
            made.what("глубина")
        };
        Ok(Self {
            write: depth(true, true)?,
            look: depth(true, false)?,
            off: depth(false, false)?,
        })
    }
}

fn flat(gpu: &Gpu) -> Result<ID3D11RasterizerState> {
    let desc = D3D11_RASTERIZER_DESC {
        FillMode: D3D11_FILL_SOLID,
        // Кружки всегда лицом к зрителю, отсекать изнанку нечего.
        CullMode: D3D11_CULL_NONE,
        DepthClipEnable: true.into(),
        ..D3D11_RASTERIZER_DESC::default()
    };
    let mut made = None;
    // SAFETY: описание живо до конца вызова.
    unsafe {
        gpu.device
            .CreateRasterizerState(&raw const desc, Some(&raw mut made))
    }
    .what("растр")?;
    made.what("растр")
}

fn smooth(gpu: &Gpu) -> Result<ID3D11SamplerState> {
    let desc = D3D11_SAMPLER_DESC {
        Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
        AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
        AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
        AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
        ComparisonFunc: D3D11_COMPARISON_NEVER,
        ..D3D11_SAMPLER_DESC::default()
    };
    let mut made = None;
    // SAFETY: описание живо до конца вызова.
    unsafe {
        gpu.device
            .CreateSamplerState(&raw const desc, Some(&raw mut made))
    }
    .what("выборка")?;
    made.what("выборка")
}

fn writable(gpu: &Gpu, table: &Table) -> Result<ID3D11UnorderedAccessView> {
    let mut made = None;
    // SAFETY: буфер создан этим же устройством с правом записи шейдером.
    unsafe {
        gpu.device
            .CreateUnorderedAccessView(&table.buffer, None, Some(&raw mut made))
    }
    .what("точки в полёте")?;
    let view = made.what("точки в полёте")?;
    // Новая память видеокарты не обязана быть пустой, а мусор в скорости точки остался бы в ней
    // навсегда.
    // SAFETY: вид только что создан этим же устройством.
    unsafe {
        gpu.context.ClearUnorderedAccessViewUint(&view, &[0; 4]);
    }
    Ok(view)
}

fn viewport(size: [u32; 2]) -> D3D11_VIEWPORT {
    let [width, height] = size.map(|side| side as f32);
    D3D11_VIEWPORT {
        Width: width,
        Height: height,
        MaxDepth: 1.0,
        ..D3D11_VIEWPORT::default()
    }
}
