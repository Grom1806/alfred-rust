//! Чистый лист на видеокарте: бумага из капель и готовые буквы на ней.

use windows::Win32::Graphics::Direct3D::{
    D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST, D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP,
};
use windows::Win32::Graphics::Direct3D11::{D3D11_BIND_CONSTANT_BUFFER, ID3D11Buffer};

use super::Result;
use super::gpu::{Gpu, Picture, Writer, shader};
use super::letters::Letters;
use super::painter::Pair;
use crate::cloud::ROUND;
use crate::scene::{ALARM, Tone};
use crate::stage::Sheet;

/// Числа листа в том виде, в каком их читает `sheet.hlsl`.
#[repr(C)]
#[derive(Clone, Copy)]
struct SheetFrame {
    window: [f32; 4],
    clock: [f32; 4],
    color: [f32; 4],
    shape: [f32; 4],
    rim: [f32; 4],
    keys: [[f32; 4]; 2],
}

/// Всё, что нужно, чтобы класть листы на кадр.
pub(super) struct Sheets {
    pair: Pair,
    numbers: ID3D11Buffer,
}

impl Sheets {
    pub(super) fn new(gpu: &Gpu) -> Result<Self> {
        let bytes = size_of::<SheetFrame>();
        Ok(Self {
            pair: Pair::new(gpu, shader!("sheet_vs"), shader!("sheet_ps"))?,
            numbers: gpu.buffer::<u8>(
                bytes,
                Writer::EachFrame,
                D3D11_BIND_CONSTANT_BUFFER,
                None,
            )?,
        })
    }

    /// Положить лист `sheet` с буквами `letters`; `order`: какой его кусок когда смыкается. Кадр,
    /// его числа и проверка глубины уже привязаны.
    pub(super) fn lay(
        &self,
        gpu: &Gpu,
        sheet: &Sheet,
        letters: &Letters,
        order: &Picture,
    ) -> Result<()> {
        gpu.write(&self.numbers, &[SheetFrame::of(sheet, letters)])?;
        let context = &gpu.context;
        let views = [
            Some(letters.picture().view.clone()),
            Some(order.view.clone()),
        ];
        let numbers = [Some(self.numbers.clone())];
        // SAFETY: ресурсы этого же устройства, живут дольше кадра.
        unsafe {
            context.VSSetConstantBuffers(1, Some(&numbers));
            context.PSSetConstantBuffers(1, Some(&numbers));
            context.PSSetShaderResources(0, Some(&views));
            context.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            self.pair.bind(context);
            context.Draw(4, 0);
            context.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            context.PSSetShaderResources(0, Some(&[None, None]));
        }
        Ok(())
    }
}

impl SheetFrame {
    fn of(sheet: &Sheet, letters: &Letters) -> Self {
        let place = sheet.window;
        let (paint, rim) = match letters.tone {
            Tone::Paper | Tone::Spoken => ([0.957, 0.980, 0.965], [0.05, 0.15, 0.12]),
            Tone::Red => (ALARM.map(|v| f32::from(v) / 255.0), [0.25, 0.03, 0.01]),
        };
        let [r, g, b] = paint;
        Self {
            window: [place.x, place.y, place.w, place.h],
            clock: sheet.clock,
            color: [r, g, b, 0.30],
            shape: [
                ROUND,
                if sheet.leaving { -1.0 } else { 1.0 },
                if sheet.written { 1.0 } else { 0.0 },
                sheet.full_height(),
            ],
            rim: [rim[0], rim[1], rim[2], letters.opened],
            keys: letters.keys(),
        }
    }
}
