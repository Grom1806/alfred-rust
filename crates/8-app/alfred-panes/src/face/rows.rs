//! Узоры строками: столбики волны и ровное поле. Время идёт слева направо и сверху вниз.

use super::{Face, Grain, Path, levels};

/// Строки одинаковых мест.
#[derive(Clone, Copy, Debug)]
pub(super) struct Rows {
    /// Угол первого места и его размер.
    from: [f32; 2],
    cell: [f32; 2],
    columns: usize,
    lines: usize,
}

impl Rows {
    fn count(&self) -> usize {
        self.columns * self.lines
    }

    pub(super) fn at(&self, time: f32) -> [f32; 2] {
        let far = time * self.count() as f32;
        let row = ((far / self.columns as f32) as usize).min(self.lines - 1);
        [
            self.from[0] + (far - (row * self.columns) as f32) * self.cell[0],
            self.from[1] + (row as f32 + 0.5) * self.cell[1],
        ]
    }

    pub(super) fn time_at(&self, [x, y]: [f32; 2]) -> f32 {
        let row = ((y - self.from[1]) / self.cell[1])
            .floor()
            .clamp(0.0, (self.lines - 1) as f32);
        let column = ((x - self.from[0]) / self.cell[0]).clamp(0.0, self.columns as f32 - 0.01);
        (row * self.columns as f32 + column) / self.count() as f32
    }

    /// Место `n`: его середина и миг записи.
    fn place(&self, n: usize) -> ([f32; 2], f32) {
        let (row, column) = (n / self.columns, n % self.columns);
        let at = [
            self.from[0] + (column as f32 + 0.5) * self.cell[0],
            self.from[1] + (row as f32 + 0.5) * self.cell[1],
        ];
        (at, (n as f32 + 0.5) / self.count() as f32)
    }
}

fn face(rows: Rows, grains: Vec<Grain>, pitch: f32, head: f32) -> Face {
    Face {
        grains,
        sand: Vec::new(),
        pitch,
        head,
        core: 0.0,
        path: Path::Rows(rows),
        turned: 0.0,
    }
}

/// Столбик выше там, где громче.
pub(super) fn wave([wide, high]: [f32; 2], loud: &[u8]) -> Face {
    let pitch = (wide / 66.0).clamp(5.4, 8.2);
    let lines = (high / 88.0).round().max(1.0) as usize;
    let columns = ((wide - pitch * 2.4) / pitch).floor().max(4.0) as usize;
    let rows = Rows {
        from: [(wide - columns as f32 * pitch) / 2.0, 0.0],
        cell: [pitch, high / lines as f32],
        columns,
        lines,
    };
    let tall = (rows.cell[1] * 0.45 / pitch - 0.5).max(1.0);
    let mut grains = Vec::with_capacity(rows.count() * 4);
    for (n, level) in levels(loud, rows.count()).into_iter().enumerate() {
        let ([x, y], time) = rows.place(n);
        let level = level * tall;
        let whole = level as usize;
        let mut put = |y: f32, r: f32| {
            grains.push(Grain {
                at: [x, y],
                r: pitch * r,
                time,
            });
        };
        put(y, if level > 0.35 { 0.36 } else { 0.2 });
        for step in 1..=whole + 1 {
            let r = if step <= whole {
                0.36
            } else {
                0.36 * (level - whole as f32).sqrt()
            };
            if r > 0.09 {
                put(y - step as f32 * pitch, r);
                put(y + step as f32 * pitch, r);
            }
        }
    }
    face(rows, grains, pitch, pitch * 0.78)
}

/// Громче значит крупнее.
pub(super) fn field([wide, high]: [f32; 2], loud: &[u8]) -> Face {
    let step = (wide * high / 980.0).sqrt().clamp(10.5, 18.0);
    let columns = ((wide - step * 1.5) / step).floor().max(4.0) as usize;
    let lines = ((high - step * 0.5) / step).floor().max(2.0) as usize;
    let rows = Rows {
        from: [
            (wide - columns as f32 * step) / 2.0,
            (high - lines as f32 * step) / 2.0,
        ],
        cell: [step, step],
        columns,
        lines,
    };
    let grains = levels(loud, rows.count())
        .into_iter()
        .enumerate()
        .map(|(n, level)| {
            let (at, time) = rows.place(n);
            Grain {
                at,
                r: step * (0.075 + 0.385 * level),
                time,
            }
        })
        .collect();
    face(rows, grains, step, step * 0.52)
}
