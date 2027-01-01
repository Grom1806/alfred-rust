//! Вход звука: приёмник кадров по 20 мс.

use std::sync::mpsc::Receiver;

/// Кадр звука: PCM 16 бит, моно, 16 кГц (обычно 320 отсчётов = 20 мс; длина любая).
pub type AudioFrame = Box<[i16]>;

/// Источник звука. Платформенный захват (WASAPI) отдаёт приёмник кадров.
pub trait AudioIn: Send {
    /// Отдать приёмник кадров. Закрытие канала = конец звука, цикл завершается.
    fn into_receiver(self) -> Receiver<AudioFrame>;
}

impl AudioIn for Receiver<AudioFrame> {
    fn into_receiver(self) -> Receiver<AudioFrame> {
        self
    }
}
