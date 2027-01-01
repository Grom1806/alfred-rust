//! Значок окна для панели задач и переключения окон.

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconFromResourceEx, DestroyIcon, HICON, ICON_BIG, LR_DEFAULTCOLOR, SendMessageW,
    WM_SETICON,
};

/// Значок. Живёт не меньше своего окна.
pub(super) struct Badge(HICON);

impl Badge {
    /// Собрать из точек экрана: строки сверху вниз, синий первым. Не вышло, и у окна останется
    /// обычная картинка Windows.
    pub(super) fn new(side: u32, dots: &[u8]) -> Option<Self> {
        // Так картинка лежит внутри файла .ico: заголовок, строки снизу вверх и пустая маска.
        let head = [40, side, side * 2, 1 | 32 << 16, 0, 0, 0, 0, 0, 0];
        let mut file: Vec<u8> = head.into_iter().flat_map(u32::to_le_bytes).collect();
        let lines = dots.chunks_exact(side as usize * 4).rev();
        lines.for_each(|line| file.extend_from_slice(line));
        let mask = side.div_ceil(32) * 4 * side;
        file.resize(file.len() + mask as usize, 0);
        let whole = side.cast_signed();
        // SAFETY: картинка жива до конца вызова, а её заголовок говорит настоящий размер.
        let made = unsafe {
            CreateIconFromResourceEx(&file, true, 0x0003_0000, whole, whole, LR_DEFAULTCOLOR)
        };
        made.ok().map(Self)
    }

    /// Повесить на окно.
    pub(super) fn hang(&self, window: HWND) {
        let (big, icon) = (WPARAM(ICON_BIG as usize), LPARAM(self.0.0 as isize));
        // SAFETY: окно своё, а значок отпускают только после него или после того, как его сменили.
        unsafe { SendMessageW(window, WM_SETICON, Some(big), Some(icon)) };
    }
}

impl Drop for Badge {
    fn drop(&mut self) {
        // SAFETY: значок создан здесь, и ни одно окно его уже не держит.
        let _ = unsafe { DestroyIcon(self.0) };
    }
}
