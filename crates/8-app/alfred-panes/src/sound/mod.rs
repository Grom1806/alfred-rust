//! Звук до того, как он попал в колонки: скорость без смены голоса, громкость, узор записи.
//! Чистый счёт, Windows здесь не нужна.

mod loud;
mod stretch;

pub use loud::{Loudness, level};
pub use stretch::Stretch;

/// Один миг звука: левое ухо и правое.
pub type Frame = [f32; 2];
