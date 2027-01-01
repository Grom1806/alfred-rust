//! Надписи показа на видеокарте: каждая это бумага, готовые буквы и нить одним прямоугольником.

use windows::Win32::Graphics::Direct3D::{
    D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST, D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP,
};
use windows::Win32::Graphics::Direct3D11::{D3D11_BIND_CONSTANT_BUFFER, ID3D11Buffer};

use super::Result;
use super::gpu::{Gpu, Writer, shader};
use super::letters::Letters;
use super::painter::Pair;
use crate::live::{Look, Note};
use crate::scene::ALARM;

/// Числа надписи в том виде, в каком их читает `note.hlsl`.
#[repr(C)]
#[derive(Clone, Copy)]
struct NoteFrame {
    window: [f32; 4],
    tie: [f32; 4],
    plate: [f32; 4],
    calm: [f32; 4],
    shape: [f32; 4],
    alarm: [f32; 4],
}

/// Всё, что нужно, чтобы класть надписи на кадр.
pub(super) struct Notes {
    pair: Pair,
    numbers: ID3D11Buffer,
}

const PAPER: [f32; 3] = [0.957, 0.980, 0.965];
/// Субтитры лежат поверх любого стола, поэтому они светлым по тёмному.
const NIGHT: [f32; 3] = [0.059, 0.165, 0.137];
/// Слова, до которых голос ещё не дошёл.
const UNSAID: [f32; 3] = [0.560, 0.720, 0.655];

impl Notes {
    pub(super) fn new(gpu: &Gpu) -> Result<Self> {
        let bytes = size_of::<NoteFrame>();
        Ok(Self {
            pair: Pair::new(gpu, shader!("note_vs"), shader!("note_ps"))?,
            numbers: gpu.buffer::<u8>(
                bytes,
                Writer::EachFrame,
                D3D11_BIND_CONSTANT_BUFFER,
                None,
            )?,
        })
    }

    /// Положить надписи поверх всего; `zoom`: во сколько раз они крупнее обычных. Кадр, его числа и
    /// наложение с прозрачностью уже привязаны.
    pub(super) fn lay<'a>(
        &self,
        gpu: &Gpu,
        notes: impl Iterator<Item = (&'a Note, &'a Letters)>,
        zoom: f32,
    ) -> Result<()> {
        let context = &gpu.context;
        let numbers = [Some(self.numbers.clone())];
        // SAFETY: программы и память созданы этим же устройством и живут дольше кадра.
        unsafe {
            self.pair.bind(context);
            context.VSSetConstantBuffers(1, Some(&numbers));
            context.PSSetConstantBuffers(1, Some(&numbers));
            context.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
        }
        for (note, letters) in notes.filter(|(note, _)| note.shown > 0.004) {
            gpu.write(&self.numbers, &[NoteFrame::of(note, zoom)])?;
            let view = [Some(letters.picture().view.clone())];
            // SAFETY: картинка букв создана этим же устройством; вершин у прямоугольника четыре.
            unsafe {
                context.PSSetShaderResources(0, Some(&view));
                context.Draw(4, 0);
            }
        }
        // SAFETY: только возвращает то, что привязывает кадр.
        unsafe {
            context.PSSetShaderResources(0, Some(&[None]));
            context.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        }
        Ok(())
    }
}

impl NoteFrame {
    fn of(note: &Note, zoom: f32) -> Self {
        /// Точек догорающего ряда на столько единиц Windows приходится одна.
        const STEP: f32 = 11.0;
        let place = note.place;
        let blaze = ALARM.map(|v| f32::from(v) / 255.0);
        let (paint, dense, round, dark): (_, _, f32, _) = match note.look {
            Look::Label => (PAPER, 0.96, 9.0, 0.26),
            Look::Mark => (PAPER, 0.88, 7.0, 0.0),
            Look::Title => (PAPER, 0.96, 12.0, 0.26),
            Look::Speech => (NIGHT, 0.92, 14.0, 0.20),
            Look::Alarm => (blaze, 1.0, 16.0, 0.34),
            Look::Spark => (blaze, 1.0, place.h, 0.0),
            // Круг: скругление всё равно не больше половины высоты.
            Look::Bead => (PAPER, 1.0, f32::MAX, 0.0),
            Look::Rim => (NIGHT, 0.75, f32::MAX, 0.0),
        };
        let [r, g, b] = paint;
        let [x, y] = note.tie.unwrap_or([place.x, place.y]);
        let is_alarm = note.look == Look::Alarm;
        let has_tie = if note.tie.is_some() { 1.0 } else { 0.0 };
        // За голосом светлеют только субтитры, остальное прочитано сразу.
        let read = if note.look == Look::Speech {
            note.read
        } else {
            2.0
        };
        Self {
            window: [place.x, place.y, place.w, place.h],
            tie: [x, y, has_tie, note.shown],
            plate: [r, g, b, dense],
            calm: [UNSAID[0], UNSAID[1], UNSAID[2], read],
            shape: [
                round.min(place.h / 2.0),
                dark,
                if is_alarm {
                    28.0 * zoom
                } else {
                    20.0_f32.min(place.w / 4.0)
                },
                if note.look == Look::Spark { 1.6 } else { 0.0 },
            ],
            alarm: if is_alarm {
                let row = (place.w / zoom - 56.0) / STEP;
                [note.grown, note.read, row.round().max(2.0), zoom]
            } else {
                [0.0, 0.0, 0.0, 1.0]
            },
        }
    }
}
