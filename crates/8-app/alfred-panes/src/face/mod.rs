//! Узор записи: её громкость, разложенная точками.
//!
//! Одна и та же запись рисуется четырьмя способами: витками, волной, дюнами или полем. Точка узора
//! это миг звука, а её место это время, поэтому по узору можно вести пальцем и попадать туда, куда
//! хочется.

mod coil;
mod dunes;
mod rows;

use serde::{Deserialize, Serialize};

use coil::Coil;
use dunes::Dunes;
use rows::Rows;

/// На сколько отрезков разложена громкость записи.
pub const LOUD: usize = 2_400;

/// Каким узором рисовать.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Витки от середины к краю.
    #[default]
    Coil,
    /// Строки столбиков, как в книге: слева направо, сверху вниз.
    Wave,
    /// Гряды от дальней к ближней.
    Dunes,
    /// Ровное поле: громче значит крупнее.
    Field,
}

/// Точка узора.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grain {
    /// Где стоит.
    pub at: [f32; 2],
    /// Какая большая.
    pub r: f32,
    /// Какому мигу записи принадлежит, от 0 до 1.
    pub time: f32,
}

/// Узор на площадке. Все четыре отвечают на одни вопросы: где сейчас, какое время под пальцем.
#[derive(Clone, Debug)]
pub struct Face {
    /// Точки по времени.
    pub grains: Vec<Grain>,
    /// Песчинки на склонах дюн, по времени; у других узоров их нет.
    pub sand: Vec<Grain>,
    /// Расстояние между точками.
    pub pitch: f32,
    /// Радиус точки «сейчас».
    pub head: f32,
    /// Радиус пустой середины, в которой живёт кнопка; ноль, если её нет.
    pub core: f32,
    path: Path,
    /// Угол, до которого довели пальцем: по виткам ведут без скачков.
    turned: f32,
}

#[derive(Clone, Debug)]
enum Path {
    Coil { coil: Coil, middle: [f32; 2] },
    Rows(Rows),
    Dunes(Box<Dunes>),
}

impl Face {
    /// Узор размером `room` по громкости записи `loud`.
    pub fn new(kind: Kind, room: [f32; 2], loud: &[u8]) -> Self {
        Self::make(kind, room, loud, false)
    }

    /// Маленький узор той же записи: строка списка, значок окна.
    pub fn small(side: f32, loud: &[u8]) -> Self {
        Self::make(Kind::Coil, [side, side], loud, true)
    }

    fn make(kind: Kind, room: [f32; 2], loud: &[u8], small: bool) -> Self {
        let mut made = match kind {
            Kind::Coil => coil::face(room, loud, small),
            Kind::Wave => rows::wave(room, loud),
            Kind::Field => rows::field(room, loud),
            Kind::Dunes => dunes::face(room, loud),
        };
        made.sand.sort_by(|a, b| a.time.total_cmp(&b.time));
        made
    }

    /// Где на узоре этот миг записи.
    pub fn at(&self, time: f32) -> [f32; 2] {
        let time = time.clamp(0.0, 1.0);
        match &self.path {
            Path::Coil { coil, middle } => {
                let [x, y] = coil.at(time);
                [middle[0] + x, middle[1] + y]
            }
            Path::Rows(rows) => rows.at(time),
            Path::Dunes(dunes) => dunes.at(time),
        }
    }

    /// Какой миг записи под этой точкой.
    pub fn time_at(&self, at: [f32; 2]) -> f32 {
        match &self.path {
            Path::Coil { coil, middle } => {
                coil.time(coil.near([at[0] - middle[0], at[1] - middle[1]]))
            }
            Path::Rows(rows) => rows.time_at(at),
            Path::Dunes(dunes) => dunes.time_at(at),
        }
    }

    /// Можно ли здесь взяться за узор.
    pub fn has(&self, at: [f32; 2]) -> bool {
        match &self.path {
            Path::Coil { coil, middle } => {
                let far = (at[0] - middle[0]).hypot(at[1] - middle[1]);
                far > coil.inner * 0.78 && far < coil.outer * 1.07
            }
            _ => true,
        }
    }

    /// Взяться за узор пальцем: миг записи под ним.
    pub fn grab(&mut self, at: [f32; 2]) -> f32 {
        if let Path::Coil { coil, middle } = &self.path {
            self.turned = coil.near([at[0] - middle[0], at[1] - middle[1]]);
        }
        self.time_at(at)
    }

    /// Вести дальше. По виткам угол копится, а с витка на виток точка переходит, только когда палец
    /// ушёл далеко: дрогнувшая рука не перебросит запись на минуту.
    pub fn pull(&mut self, at: [f32; 2]) -> f32 {
        if let Path::Coil { coil, middle } = &self.path {
            let at = [at[0] - middle[0], at[1] - middle[1]];
            self.turned = coil.follow(self.turned, at);
            return coil.time(self.turned);
        }
        self.time_at(at)
    }

    /// Сколько точек узора уже прошло.
    pub fn passed(&self, time: f32) -> usize {
        self.grains.partition_point(|g| g.time <= time)
    }

    /// Сколько песчинок уже потемнело.
    pub fn sand_passed(&self, time: f32) -> usize {
        self.sand.partition_point(|g| g.time <= time)
    }
}

/// Самое громкое место на отрезке `n` из `count`.
fn peak(loud: &[u8], n: usize, count: usize) -> f32 {
    let (from, to) = span(loud.len(), n, count);
    let most = loud.get(from..to).unwrap_or_default().iter().copied().max();
    f32::from(most.unwrap_or(0)) / 255.0
}

fn span(all: usize, n: usize, count: usize) -> (usize, usize) {
    let from = n * all / count;
    (from, ((n + 1) * all / count).max(from + 1).min(all))
}

/// Громкость по точкам: средняя на каждом отрезке, а разница растянута, чтобы записи не были на
/// одно лицо.
fn levels(loud: &[u8], count: usize) -> Vec<f32> {
    let mut made: Vec<f32> = (0..count)
        .map(|n| {
            let (from, to) = span(loud.len(), n, count);
            let part = loud.get(from..to).unwrap_or_default();
            let sum: u32 = part.iter().copied().map(u32::from).sum();
            sum as f32 / (part.len().max(1) as f32 * 255.0)
        })
        .collect();
    let low = made.iter().copied().fold(1.0_f32, f32::min);
    let high = made.iter().copied().fold(0.0_f32, f32::max);
    let gap = if high > low { high - low } else { 1.0 };
    for v in &mut made {
        *v = ((*v - low) / gap).powf(1.25);
    }
    made
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Запись с паузами: слог, тишина, слог погромче.
    fn talk() -> Vec<u8> {
        (0..LOUD)
            .map(|i| {
                let word = (i / 26) % 5;
                if word == 4 { 8 } else { (90 + word * 40) as u8 }
            })
            .collect()
    }

    #[test]
    fn a_finger_on_the_pattern_lands_on_the_moment_it_shows() {
        for kind in [Kind::Coil, Kind::Wave, Kind::Field, Kind::Dunes] {
            let face = Face::new(kind, [480.0, 480.0], &talk());
            assert!(face.grains.len() > 200, "{kind:?}");
            for step in 1..20 {
                let time = step as f32 / 20.0;
                let back = face.time_at(face.at(time));
                assert!((back - time).abs() < 0.02, "{kind:?}: {time} стало {back}");
            }
            // Точки стоят по времени и не выходят за площадку.
            assert!(
                face.grains.is_sorted_by(|a, b| a.time <= b.time),
                "{kind:?}"
            );
            let inside = |g: &Grain| g.at.iter().all(|v| (-g.r - 1.0..=481.0 + g.r).contains(v));
            assert!(face.grains.iter().all(inside), "{kind:?}");
        }
    }

    #[test]
    fn leading_around_the_coil_does_not_jump_to_another_turn() {
        let mut face = Face::new(Kind::Coil, [480.0, 480.0], &talk());
        let start = face.at(0.5);
        let mut time = face.grab(start);
        // Рука ведёт по витку и дрожит на треть расстояния между витками.
        for step in 1..40 {
            let [x, y] = face.at(0.5 + step as f32 * 0.002);
            let shake = if step % 2 == 0 { 3.0 } else { -3.0 };
            let next = face.pull([x + shake, y]);
            assert!((next - time).abs() < 0.03, "с {time} на {next}");
            time = next;
        }
        assert!((time - 0.578).abs() < 0.03);
    }

    #[test]
    fn a_silent_or_unmeasured_recording_still_has_a_pattern() {
        for kind in [Kind::Coil, Kind::Wave, Kind::Field, Kind::Dunes] {
            for loud in [vec![0; LOUD], vec![26; LOUD], Vec::new()] {
                let face = Face::new(kind, [300.0, 200.0], &loud);
                assert!(!face.grains.is_empty(), "{kind:?}");
                assert!(face.at(0.3).iter().all(|v| v.is_finite()), "{kind:?}");
            }
        }
        assert!(Face::small(36.0, &talk()).grains.len() > 20);
    }
}
