//! Скорость без смены голоса.
//!
//! Если просто играть быстрее, голос станет писклявым. Поэтому запись режется на короткие куски, и
//! они кладутся ближе или дальше друг от друга, а место склейки каждый раз ищется там, где волны
//! совпадают: ухо не слышит шва. Способ известен как WSOLA.

use std::collections::VecDeque;

use super::Frame;

/// Склейка, секунды.
const OVERLAP: f32 = 0.008;

/// Кусок записи, который ждёт своей скорости.
#[derive(Debug)]
pub struct Stretch {
    rate: f32,
    speed: f32,
    input: VecDeque<Frame>,
    /// Чем продолжался бы прошлый кусок: с этим срастается следующий.
    tail: Vec<Frame>,
    /// Доля отсчёта, на которую вход ушёл вперёд.
    rest: f64,
}

impl Stretch {
    /// Для записи с такой частотой.
    pub fn new(rate: u32) -> Self {
        Self {
            rate: rate.max(8_000) as f32,
            speed: 1.0,
            input: VecDeque::new(),
            tail: Vec::new(),
            rest: 0.0,
        }
    }

    /// Во сколько раз быстрее обычного.
    pub fn speed(&mut self, speed: f32) {
        self.speed = speed.clamp(0.5, 2.0);
    }

    /// Забыть всё, что лежит внутри: запись перемотали.
    pub fn clear(&mut self) {
        self.input.clear();
        self.tail.clear();
        self.rest = 0.0;
    }

    /// Положить ещё записи.
    pub fn feed(&mut self, frames: &[Frame]) {
        self.input.extend(frames);
    }

    /// Хватает ли записи внутри, чтобы продолжить.
    pub fn is_hungry(&self) -> bool {
        let step = self.speed * (self.piece() - self.samples(OVERLAP)) as f32;
        self.input.len() < (self.piece() + self.reach()).max(step.ceil() as usize + 1)
    }

    fn is_plain(&self) -> bool {
        (self.speed - 1.0).abs() < 0.005
    }

    fn samples(&self, secs: f32) -> usize {
        (secs * self.rate) as usize
    }

    /// Длина куска: на медленной скорости длиннее, на быстрой короче, иначе пропадали бы слоги.
    fn piece(&self) -> usize {
        self.samples(0.09 - (self.speed - 0.5) / 1.5 * 0.045)
    }

    /// Как далеко искать место для склейки.
    fn reach(&self) -> usize {
        self.samples(0.018)
    }

    /// Дать следующий кусок звука в `into`. Отвечает, сколько мигов записи на него ушло. `last`:
    /// запись кончилась, больше ничего не положат.
    pub fn take(&mut self, into: &mut Vec<Frame>, last: bool) -> f64 {
        if self.input.is_empty() {
            return 0.0;
        }
        if self.is_hungry() {
            if !last {
                return 0.0;
            }
            // Конец записи: хвост короче куска, растягивать нечего.
            let gone = self.input.len();
            let from = self.join(into, 0);
            into.extend(self.input.drain(..).skip(from));
            return gone as f64;
        }
        if self.is_plain() {
            let start = if self.tail.is_empty() { 0 } else { self.seam() };
            let from = self.join(into, start);
            let to = (from + self.piece()).min(self.input.len());
            into.extend(self.input.drain(..to).skip(from));
            return to as f64;
        }
        let (piece, overlap) = (self.piece(), self.samples(OVERLAP));
        let start = if self.tail.is_empty() { 0 } else { self.seam() };
        let from = self.join(into, start);
        let body = start + piece - overlap;
        into.extend(self.input.range(from..body));
        self.tail = self.input.range(body..body + overlap).copied().collect();
        let step = f64::from(self.speed) * (piece - overlap) as f64 + self.rest;
        let whole = (step.floor() as usize).min(self.input.len());
        self.rest = step.fract();
        self.input.drain(..whole);
        whole as f64
    }

    /// Срастить конец прошлого куска с началом этого. Отвечает, откуда брать дальше.
    fn join(&mut self, into: &mut Vec<Frame>, start: usize) -> usize {
        let tail = std::mem::take(&mut self.tail);
        let long = tail.len().min(self.input.len().saturating_sub(start));
        for (n, (old, new)) in tail
            .iter()
            .zip(self.input.range(start..start + long))
            .enumerate()
        {
            let k = (n as f32 + 0.5) / long as f32;
            into.push([
                old[0] + (new[0] - old[0]) * k,
                old[1] + (new[1] - old[1]) * k,
            ]);
        }
        start + long
    }

    /// Где следующий кусок лучше всего продолжает прошлый.
    fn seam(&self) -> usize {
        const COARSE: usize = 4;
        let mono = |frame: &Frame| frame[0] + frame[1];
        let tail: Vec<f32> = self.tail.iter().map(mono).collect();
        let reach = self.reach();
        let ahead: Vec<f32> = self
            .input
            .range(..(reach + tail.len()).min(self.input.len()))
            .map(mono)
            .collect();
        // Похожесть двух волн: их общая часть, делённая на силу звука.
        let like = |at: usize, step: usize| {
            let Some(piece) = ahead.get(at..at + tail.len()) else {
                return f32::MIN;
            };
            let (mut both, mut own) = (0.0, 1e-9);
            for (a, b) in tail.iter().zip(piece).step_by(step) {
                both += a * b;
                own += b * b;
            }
            both / own.sqrt()
        };
        let best = |places: &mut dyn Iterator<Item = usize>, step: usize| {
            places
                .map(|at| (at, like(at, step)))
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .map_or(0, |(at, _)| at)
        };
        let near = best(&mut (0..reach).step_by(COARSE), COARSE);
        let from = near.saturating_sub(COARSE);
        best(&mut (from..(near + COARSE).min(reach)), 1)
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::TAU;

    use super::*;

    const RATE: u32 = 44_100;

    fn play(speed: f32, pitch: f32, secs: f32) -> (Vec<Frame>, f64) {
        let mut stretch = Stretch::new(RATE);
        stretch.speed(speed);
        let tone: Vec<Frame> = (0..(RATE as f32 * secs) as usize)
            .map(|n| {
                let v = (n as f32 * pitch * TAU / RATE as f32).sin() * 0.5;
                [v, v]
            })
            .collect();
        let (mut out, mut gone) = (Vec::new(), 0.0);
        for piece in tone.chunks(1_152) {
            stretch.feed(piece);
            while !stretch.is_hungry() {
                gone += stretch.take(&mut out, false);
            }
        }
        gone += stretch.take(&mut out, true);
        (out, gone)
    }

    /// Высота тона по числу переходов через ноль.
    fn pitch(sound: &[Frame]) -> f32 {
        let ups = sound.windows(2).filter(|w| w[0][0] < 0.0 && w[1][0] >= 0.0);
        ups.count() as f32 * RATE as f32 / sound.len() as f32
    }

    #[test]
    fn speed_changes_the_length_but_not_the_voice() {
        for speed in [0.5, 0.75, 1.0, 1.25, 1.5, 2.0] {
            let (out, gone) = play(speed, 180.0, 4.0);
            let long = out.len() as f32 / RATE as f32;
            assert!((long - 4.0 / speed).abs() < 0.12, "{speed}: {long} с");
            assert!(
                (pitch(&out) - 180.0).abs() < 4.0,
                "{speed}: {}",
                pitch(&out)
            );
            assert!(
                (gone - 4.0 * f64::from(RATE)).abs() < 2.0,
                "{speed}: {gone}"
            );
            // Щелчка на склейке нет: соседние отсчёты отличаются не больше, чем в самом тоне.
            let most = 180.0 * TAU / RATE as f32 * 0.5;
            let jump = out
                .windows(2)
                .map(|w| (w[1][0] - w[0][0]).abs())
                .fold(0.0, f32::max);
            assert!(jump < most * 2.5, "{speed}: скачок {jump}");
        }
    }

    #[test]
    fn the_speed_can_change_in_the_middle_without_a_click() {
        let mut stretch = Stretch::new(RATE);
        let mut out = Vec::new();
        let tone = |n: usize| (n as f32 * 200.0 * TAU / RATE as f32).sin() * 0.5;
        let mut fed = 0;
        for speed in [1.0, 1.5, 1.0, 0.7, 1.0] {
            stretch.speed(speed);
            for _ in 0..30 {
                let piece: Vec<Frame> = (fed..fed + 1_024).map(|n| [tone(n); 2]).collect();
                fed += piece.len();
                stretch.feed(&piece);
                while !stretch.is_hungry() {
                    stretch.take(&mut out, false);
                }
            }
        }
        let jump = out
            .windows(2)
            .map(|w| (w[1][0] - w[0][0]).abs())
            .fold(0.0, f32::max);
        assert!(jump < 0.036, "скачок {jump}");
    }
}
