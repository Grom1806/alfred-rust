//! Снимок окна для самопроверки: общий тип и разбор пикселей (без Windows, проверяется всюду).

use alfred_desktop::{TextLine, UiRect, WindowEyes, WindowFrame};
use alfred_domain::WindowRef;

use crate::WindowsDesktop;

/// Снимок одного окна в памяти.
pub struct Shot {
    /// JPEG, длинная сторона не больше 1568.
    pub jpeg: Vec<u8>,
    /// Ширина картинки.
    pub width: u32,
    /// Высота картинки.
    pub height: u32,
}

/// Снять только это окно. `None` — проверить нельзя (личное окно самого Альфреда, защищённый стол,
/// поле пароля, пустой кадр, окно свёрнуто). Запрет по программам проверяет вызывающий до вызова.
#[must_use]
pub fn capture_window(window: WindowRef) -> Option<Shot> {
    #[cfg(windows)]
    {
        crate::sys::capture::window_jpeg(window.handle)
    }
    #[cfg(not(windows))]
    {
        let _ = window;
        None
    }
}

/// Уже снятый кадр таким же снимком, какой даёт [`capture_window`]: окно второй раз не снимается.
#[must_use]
pub fn frame_shot(frame: &WindowFrame) -> Option<Shot> {
    #[cfg(windows)]
    {
        crate::sys::capture::shot(&frame.bgrx, frame.width)
    }
    #[cfg(not(windows))]
    {
        let _ = frame;
        None
    }
}

/// Часть кадра (`left`, `top`, `width`, `height` в его пикселях) картинкой JPEG без уменьшения,
/// только в памяти. `None`: такой части в кадре нет или картинка не собралась.
#[must_use]
pub fn frame_jpeg(frame: &WindowFrame, part: [usize; 4]) -> Option<Vec<u8>> {
    let bgr = cut(&frame.bgrx, frame.width, part)?;
    #[cfg(windows)]
    {
        crate::sys::capture::jpeg(&bgr, part[2], part[3])
    }
    #[cfg(not(windows))]
    {
        let _ = bgr;
        None
    }
}

/// Прямоугольник из BGRX шириной `width` в BGR.
fn cut(bgrx: &[u8], width: usize, [left, top, w, h]: [usize; 4]) -> Option<Vec<u8>> {
    if w == 0 || h == 0 || left.checked_add(w)? > width {
        return None;
    }
    let mut out = Vec::with_capacity(w * h * 3);
    for row in bgrx.chunks_exact(width * 4).skip(top).take(h) {
        for p in row[left * 4..(left + w) * 4].as_chunks::<4>().0 {
            out.extend_from_slice(&p[..3]);
        }
    }
    (out.len() == w * h * 3).then_some(out)
}

/// Кадр остаётся на этом компьютере; запреты те же, что у [`capture_window`].
impl WindowEyes for WindowsDesktop {
    fn frame(&self, window: WindowRef) -> Option<WindowFrame> {
        #[cfg(windows)]
        {
            crate::sys::capture::window_frame(window.handle)
        }
        #[cfg(not(windows))]
        {
            let _ = window;
            None
        }
    }

    fn numbered(&self, frame: &WindowFrame, tags: &[(u16, UiRect)]) -> Option<Vec<u8>> {
        #[cfg(windows)]
        {
            let (bgr, width, height) = alfred_sight::numbered(frame, tags);
            crate::sys::capture::jpeg(&bgr, width, height)
        }
        #[cfg(not(windows))]
        {
            let _ = (frame, tags);
            None
        }
    }

    fn read(&self, frame: &WindowFrame, area: UiRect) -> Vec<TextLine> {
        crate::read_frame_text(frame, area).unwrap_or_default()
    }

    fn words(&self, frame: &WindowFrame, area: UiRect) -> Vec<TextLine> {
        crate::canvas_text::read_frame_words(frame, area)
    }
}

/// Снимок одного окна со своим местом на экране.
#[cfg(any(windows, test))]
pub(crate) type Layer = WindowFrame;

/// Больше этого общий кадр не бывает: окно далеко в стороне в него не берётся.
#[cfg(any(windows, test))]
const WIDEST: i32 = 8_192;

/// Положить на снимок окна `base` окна `over` (снизу вверх), от каждого только видимую часть. Кадр
/// растёт до них, пустое место серое: что там на экране, чужое, и в снимок не идёт.
#[cfg(any(windows, test))]
pub(crate) fn stack(base: Layer, over: impl Iterator<Item = (Layer, UiRect)>) -> Layer {
    const GRAY: u8 = 0x80;
    let mut all = base.rect;
    let mut layers = vec![(base.rect, base)];
    for (layer, seen) in over {
        let part = UiRect {
            left: seen.left.max(layer.rect.left),
            top: seen.top.max(layer.rect.top),
            right: seen.right.min(layer.rect.right),
            bottom: seen.bottom.min(layer.rect.bottom),
        };
        let wider = UiRect {
            left: all.left.min(part.left),
            top: all.top.min(part.top),
            right: all.right.max(part.right),
            bottom: all.bottom.max(part.bottom),
        };
        if part.is_empty() || wider.right - wider.left > WIDEST || wider.bottom - wider.top > WIDEST
        {
            continue;
        }
        all = wider;
        layers.push((part, layer));
    }
    if layers.len() == 1 {
        return layers.remove(0).1;
    }
    let size = |v: i32| usize::try_from(v).unwrap_or(0);
    let width = size(all.right - all.left);
    let mut bgrx = vec![GRAY; width * size(all.bottom - all.top) * 4];
    for (part, layer) in layers {
        let long = size(part.right - part.left) * 4;
        for y in part.top..part.bottom {
            let from =
                (size(y - layer.rect.top) * layer.width + size(part.left - layer.rect.left)) * 4;
            let to = (size(y - all.top) * width + size(part.left - all.left)) * 4;
            if let (Some(to), Some(from)) = (
                bgrx.get_mut(to..to + long),
                layer.bgrx.get(from..from + long),
            ) {
                to.copy_from_slice(from);
            }
        }
    }
    WindowFrame {
        rect: all,
        width,
        bgrx,
    }
}

/// Кадр одного цвета (обычно весь чёрный): по нему судить не о чем.
#[cfg(any(windows, test))]
pub(crate) fn blank(bgrx: &[u8]) -> bool {
    let Some(first) = bgrx.get(..3) else {
        return true;
    };
    bgrx.as_chunks::<4>().0.iter().all(|p| &p[..3] == first)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Метку личного окна ставит другой процесс, а узнают её руки. Разойдись имена, и код из почты
    /// молча ушёл бы мозгу.
    #[test]
    fn the_mark_of_a_private_window_is_named_alike_on_both_sides() {
        let mark = |source: &'static str| {
            let named = |l: &'static str| l.split_once("const PRIVATE: PCWSTR = ");
            source.lines().find_map(named).map(|(_, name)| name)
        };
        let panes = mark(include_str!(
            "../../../8-app/alfred-panes/src/sys/window.rs"
        ));
        assert!(panes.is_some());
        assert_eq!(panes, mark(include_str!("sys/windows/state.rs")));
    }

    #[test]
    fn only_a_frame_of_one_color_is_blank() {
        assert!(blank(&[0; 64]));
        let mut frame = vec![0; 2048 * 1024 * 4];
        frame[0] = 255;
        assert!(!blank(&frame));
    }

    /// Диалог лежит поверх окна и выходит за его край: кадр растёт, прозрачная полоса вокруг
    /// диалога не берётся, пустое место серое.
    #[test]
    fn a_dialog_is_drawn_over_its_window_even_past_the_edge() {
        let rect = |left, top, right, bottom| UiRect {
            left,
            top,
            right,
            bottom,
        };
        let one = |r: UiRect, color: u8| WindowFrame {
            rect: r,
            width: usize::try_from(r.right - r.left).unwrap_or(0),
            bgrx: vec![
                color;
                usize::try_from((r.right - r.left) * (r.bottom - r.top) * 4).unwrap_or(0)
            ],
        };
        let main = one(rect(10, 0, 14, 3), 1);
        let dialog = (one(rect(11, 1, 14, 5), 2), rect(12, 1, 14, 5));
        let seen = stack(main.clone(), [dialog].into_iter());
        assert_eq!((seen.rect, seen.width), (rect(10, 0, 14, 5), 4));
        let rows: Vec<Vec<u8>> = seen
            .bgrx
            .as_chunks::<16>()
            .0
            .iter()
            .map(|row| row.iter().step_by(4).copied().collect())
            .collect();
        assert_eq!(
            rows,
            [
                [1, 1, 1, 1],
                [1, 1, 2, 2],
                [1, 1, 2, 2],
                [0x80, 0x80, 2, 2],
                [0x80, 0x80, 2, 2]
            ]
        );
        assert_eq!(stack(main.clone(), std::iter::empty()), main);
    }

    #[test]
    fn a_part_is_cut_by_its_own_place() {
        let frame: Vec<u8> = (0..4 * 3).flat_map(|n| [n, n, n, 0]).collect();
        assert_eq!(cut(&frame, 4, [1, 1, 2, 1]), Some(vec![5, 5, 5, 6, 6, 6]));
        assert_eq!(cut(&frame, 4, [3, 0, 2, 1]), None);
        assert_eq!(cut(&frame, 4, [0, 2, 4, 2]), None);
    }
}
