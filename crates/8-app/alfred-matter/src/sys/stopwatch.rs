//! Сколько видеокарта работала над кадром. Ответ приходит через несколько кадров; ждать его
//! нельзя, поэтому замеров несколько и готовые забирают по дороге.

use windows::Win32::Foundation::S_OK;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_ASYNC_GETDATA_DONOTFLUSH, D3D11_QUERY, D3D11_QUERY_DATA_TIMESTAMP_DISJOINT,
    D3D11_QUERY_DESC, D3D11_QUERY_TIMESTAMP, D3D11_QUERY_TIMESTAMP_DISJOINT, ID3D11Query,
};

use super::gpu::Gpu;
use super::{Result, What};

const KEPT: usize = 6;

struct Lap {
    whole: ID3D11Query,
    start: ID3D11Query,
    end: ID3D11Query,
    running: bool,
}

/// Секундомер видеокарты.
pub(crate) struct Stopwatch {
    laps: Vec<Lap>,
    next: usize,
}

impl Stopwatch {
    pub(crate) fn new(gpu: &Gpu) -> Result<Self> {
        let query = |kind: D3D11_QUERY| {
            let desc = D3D11_QUERY_DESC {
                Query: kind,
                MiscFlags: 0,
            };
            let mut made = None;
            // SAFETY: описание живо до конца вызова.
            unsafe { gpu.device.CreateQuery(&raw const desc, Some(&raw mut made)) }
                .what("секундомер")?;
            made.what("секундомер")
        };
        let laps = (0..KEPT)
            .map(|_| {
                Ok(Lap {
                    whole: query(D3D11_QUERY_TIMESTAMP_DISJOINT)?,
                    start: query(D3D11_QUERY_TIMESTAMP)?,
                    end: query(D3D11_QUERY_TIMESTAMP)?,
                    running: false,
                })
            })
            .collect::<Result<_>>()?;
        Ok(Self { laps, next: 0 })
    }

    /// Кадр начался. Отдаёт время одного из прошлых кадров в миллисекундах, если оно готово.
    pub(crate) fn start(&mut self, gpu: &Gpu) -> Option<f32> {
        let lap = &mut self.laps[self.next];
        let took = if lap.running { lap.took(gpu) } else { None };
        // SAFETY: запросы созданы этим же устройством; Begin и End идут парами.
        unsafe {
            gpu.context.Begin(&lap.whole);
            gpu.context.End(&lap.start);
        }
        lap.running = true;
        took
    }

    /// Кадр закончен.
    pub(crate) fn stop(&mut self, gpu: &Gpu) {
        let lap = &self.laps[self.next];
        // SAFETY: см. `start`.
        unsafe {
            gpu.context.End(&lap.end);
            gpu.context.End(&lap.whole);
        }
        self.next = (self.next + 1) % KEPT;
    }
}

impl Lap {
    fn took(&self, gpu: &Gpu) -> Option<f32> {
        let mut whole = D3D11_QUERY_DATA_TIMESTAMP_DISJOINT::default();
        read(gpu, &self.whole, &mut whole)?;
        let (mut start, mut end) = (0_u64, 0_u64);
        read(gpu, &self.start, &mut start)?;
        read(gpu, &self.end, &mut end)?;
        // Частота менялась посреди кадра: такому замеру верить нельзя.
        if whole.Disjoint.as_bool() || whole.Frequency == 0 {
            return None;
        }
        Some((end.saturating_sub(start) as f64 / whole.Frequency as f64 * 1000.0) as f32)
    }
}

fn read<T: Copy>(gpu: &Gpu, query: &ID3D11Query, into: &mut T) -> Option<()> {
    use windows::core::Interface;
    // SAFETY: `into` ровно того размера, который отдаёт этот вид запроса. Вызов через таблицу
    // нужен, чтобы отличить «готово» от «ещё нет»: обёртка считает успехом оба ответа.
    let state = unsafe {
        (Interface::vtable(&gpu.context).GetData)(
            Interface::as_raw(&gpu.context),
            Interface::as_raw(query),
            std::ptr::from_mut(into).cast(),
            size_of::<T>() as u32,
            D3D11_ASYNC_GETDATA_DONOTFLUSH.0 as u32,
        )
    };
    (state == S_OK).then_some(())
}
