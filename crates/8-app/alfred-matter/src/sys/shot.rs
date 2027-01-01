//! Снимок своего же кадра в файл: чтобы посмотреть на показ там, где экрана нет.

use std::io::Write;
use std::path::Path;

use super::Result;
use super::gpu::Gpu;
use super::surface::Surface;

impl Surface {
    /// Прочитать нарисованный кадр, пока его не показали: по четыре байта, синий первым.
    pub(crate) fn picture(&self, gpu: &Gpu) -> Result<([u32; 2], Vec<[u8; 4]>)> {
        gpu.read(&self.back()?)
    }
}

/// Записать кадр картинкой BMP: её открывает любая программа, и для неё не нужна библиотека.
pub(crate) fn save(path: &Path, size: [u32; 2], pixels: &[[u8; 4]]) -> std::io::Result<()> {
    const HEAD: u32 = 54;
    let bytes = pixels.as_flattened();
    let mut head = Vec::with_capacity(HEAD as usize);
    head.extend_from_slice(b"BM");
    head.extend_from_slice(&(HEAD + bytes.len() as u32).to_le_bytes());
    for number in [0, HEAD, 40, size[0]] {
        head.extend_from_slice(&number.to_le_bytes());
    }
    // Отрицательная высота: строки идут сверху вниз, как их отдала видеокарта.
    head.extend_from_slice(&(-(size[1] as i32)).to_le_bytes());
    head.extend_from_slice(&[1, 0, 32, 0]);
    head.extend_from_slice(&[0; 24]);
    let mut file = std::fs::File::create(path)?;
    file.write_all(&head)?;
    file.write_all(bytes)
}
