//! Громкость для лица Альфреда: микрофон, пока слушает, и его голос, пока он звучит.
//!
//! Считается в звуковых потоках по тем же отсчётам, что уже идут в слух и в динамик: ни
//! опроса, ни второго микрофона. Никто не подписан: не считается ничего.

// Звуковые потоки есть только на Windows; на других ОС счёт проверяют тесты.
#![cfg_attr(not(windows), allow(dead_code))]

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

type Listener = Box<dyn Fn(f32) + Send + Sync>;

static LISTENER: OnceLock<Listener> = OnceLock::new();
/// Звучит голос Альфреда: микрофон слышит его же, поэтому молчит.
static VOICE: AtomicBool = AtomicBool::new(false);

/// Тише этого для лица тишина, дБ от полной шкалы. Шум обычной комнаты лежит ниже.
const QUIET_DB: f32 = -50.0;
/// Громкая речь: полная волна.
const LOUD_DB: f32 = -15.0;
/// Меньшее изменение глаз не заметит, строку на него не тратим.
const STEP: f32 = 0.03;

/// Подписаться на громкость, 0.0..=1.0, не чаще 20 раз в секунду звука; тишина это один ноль.
/// Слушатель зовётся из звукового потока и не должен ничего ждать. Подписка одна на процесс;
/// ложь: она уже занята.
pub fn on_level(f: impl Fn(f32) + Send + Sync + 'static) -> bool {
    LISTENER.set(Box::new(f)).is_ok()
}

/// Громкость порций звука: одно число на 50 мс, и только когда оно изменилось.
#[derive(Debug)]
struct Meter {
    /// Отсчётов в 50 мс.
    span: u16,
    sum: f32,
    count: u16,
    last: f32,
}

impl Meter {
    fn new(rate: u32) -> Self {
        Self {
            span: u16::try_from(rate / 20).unwrap_or(u16::MAX).max(1),
            sum: 0.0,
            count: 0,
            last: 0.0,
        }
    }

    fn push(&mut self, pcm: &[i16], mut out: impl FnMut(f32)) {
        for &s in pcm {
            let x = f32::from(s) / 32768.0;
            self.sum += x * x;
            self.count += 1;
            if self.count < self.span {
                continue;
            }
            let level = level_of(self.sum / f32::from(self.span));
            (self.sum, self.count) = (0.0, 0);
            // Ноль сообщается всегда: иначе волна застыла бы на последнем слабом звуке.
            if (level - self.last).abs() >= STEP || (level == 0.0 && self.last > 0.0) {
                self.last = level;
                out(level);
            }
        }
    }

    /// Звук кончился.
    fn silence(&mut self, mut out: impl FnMut(f32)) {
        (self.sum, self.count) = (0.0, 0);
        if self.last > 0.0 {
            self.last = 0.0;
            out(0.0);
        }
    }
}

/// Средняя мощность в долю волны: ухо и глаз считают громкость в децибелах.
fn level_of(power: f32) -> f32 {
    let db = 10.0 * power.max(1e-10).log10();
    ((db - QUIET_DB) / (LOUD_DB - QUIET_DB)).clamp(0.0, 1.0)
}

/// Громкость микрофона.
#[derive(Debug)]
pub(crate) struct MicLevel(Meter);

impl MicLevel {
    pub(crate) fn new(rate: u32) -> Self {
        Self(Meter::new(rate))
    }

    pub(crate) fn push(&mut self, pcm: &[i16]) {
        let Some(tell) = LISTENER.get() else { return };
        if VOICE.load(Ordering::Acquire) {
            // Волну сейчас ведёт голос; после него микрофон начнёт с нуля.
            self.0.silence(|_| {});
        } else {
            self.0.push(pcm, tell);
        }
    }
}

/// Громкость голоса Альфреда по звуку, который прямо сейчас уходит в динамик.
#[derive(Debug)]
pub(crate) struct VoiceLevel(Meter);

impl VoiceLevel {
    pub(crate) fn new(rate: u32) -> Self {
        Self(Meter::new(rate))
    }

    pub(crate) fn push(&mut self, pcm: &[i16]) {
        if let (Some(tell), false) = (LISTENER.get(), pcm.is_empty()) {
            VOICE.store(true, Ordering::Release);
            self.0.push(pcm, tell);
        }
    }

    /// Доиграл или заглушён.
    pub(crate) fn silence(&mut self) {
        if let Some(tell) = LISTENER.get() {
            self.0.silence(tell);
            VOICE.store(false, Ordering::Release);
        }
    }
}

impl Drop for VoiceLevel {
    /// Динамик закрыт посреди речи: микрофон не остаётся заглушённым для лица.
    fn drop(&mut self) {
        self.silence();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speech_moves_the_wave_and_silence_is_told_once() {
        let mut m = Meter::new(16_000);
        let mut told = Vec::new();
        let tone =
            |a: i16| -> Vec<i16> { (0..1600).map(|i| if i % 8 < 4 { a } else { -a }).collect() };
        // Шум комнаты (около -60 дБ) лица не трогает.
        m.push(&tone(30), |v| told.push(v));
        assert_eq!(told, [] as [f32; 0]);
        m.push(&tone(300), |v| told.push(v));
        m.push(&tone(6000), |v| told.push(v));
        // Ровный звук повторно не сообщается.
        assert_eq!(told.len(), 2);
        assert!(told[0] > 0.0 && told[0] < told[1] && told[1] <= 1.0);
        m.push(&[0; 8000], |v| told.push(v));
        m.silence(|v| told.push(v));
        assert_eq!(told.len(), 3);
        assert_eq!(told.last().copied(), Some(0.0));
    }
}
