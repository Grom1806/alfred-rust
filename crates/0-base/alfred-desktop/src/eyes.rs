//! Глаза: пиксели одного окна для зрения без модели.

use std::fmt;
use std::ops::Range;

use alfred_domain::WindowRef;

use crate::{TextLine, UiRect};

/// Кадр одного окна. Живёт только в памяти; `Debug` показывает лишь размер.
#[derive(Clone, PartialEq, Eq)]
pub struct WindowFrame {
    /// Где окно на экране.
    pub rect: UiRect,
    /// Ширина кадра в пикселях.
    pub width: usize,
    /// Пиксели BGRX, строки сверху вниз.
    pub bgrx: Vec<u8>,
}

/// Полоска перемен уже этой это мигающий курсор.
const CARET: usize = 8;

impl WindowFrame {
    /// То же ли это, что в кадре `before`: окно на месте и ничего не движется, кроме курсора.
    #[must_use]
    pub fn is_still(&self, before: &Self) -> bool {
        if self.rect != before.rect
            || self.width != before.width
            || self.bgrx.len() != before.bgrx.len()
        {
            return false;
        }
        let row = self.width.max(1) * 4;
        let mut span: Option<(usize, usize)> = None;
        let rows = self.bgrx.chunks(row).zip(before.bgrx.chunks(row));
        for (now, was) in rows.filter(|(now, was)| now != was) {
            let points = now.as_chunks::<4>().0.iter().zip(was.as_chunks::<4>().0);
            for (x, _) in points.enumerate().filter(|(_, (a, b))| a[..3] != b[..3]) {
                span = Some(span.map_or((x, x), |(l, r)| (l.min(x), r.max(x))));
            }
        }
        span.is_none_or(|(l, r)| r - l < CARET)
    }

    /// Часть кадра, которую занимает место `area` на экране. `None`: его на кадре нет.
    #[must_use]
    pub fn cut(&self, area: UiRect) -> Option<Self> {
        let (rect, columns, rows) = self.part(area)?;
        let mut bgrx = Vec::with_capacity(columns.len() * rows.len() * 4);
        for y in rows {
            let row = y * self.width;
            bgrx.extend_from_slice(
                self.bgrx
                    .get((row + columns.start) * 4..(row + columns.end) * 4)?,
            );
        }
        Some(Self {
            rect,
            width: columns.len(),
            bgrx,
        })
    }

    /// Закрасить серым место `area` на экране: под краской ничего не прочесть.
    pub fn cover(&mut self, area: UiRect) {
        const GRAY: u8 = 0x70;
        let Some((_, columns, rows)) = self.part(area) else {
            return;
        };
        for y in rows {
            let row = y * self.width;
            if let Some(line) = self
                .bgrx
                .get_mut((row + columns.start) * 4..(row + columns.end) * 4)
            {
                line.fill(GRAY);
            }
        }
    }

    /// Общее у кадра и места на экране: где оно, столбцы и строки кадра.
    fn part(&self, area: UiRect) -> Option<(UiRect, Range<usize>, Range<usize>)> {
        let whole = self.rect;
        let rect = UiRect {
            left: area.left.max(whole.left),
            top: area.top.max(whole.top),
            right: area.right.min(whole.right),
            bottom: area.bottom.min(whole.bottom),
        };
        if rect.is_empty() {
            return None;
        }
        let at = |v: i32, from: i32| usize::try_from(v - from).ok();
        let columns = at(rect.left, whole.left)?..at(rect.right, whole.left)?;
        let rows = at(rect.top, whole.top)?..at(rect.bottom, whole.top)?;
        (columns.end <= self.width).then_some((rect, columns, rows))
    }
}

impl fmt::Debug for WindowFrame {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WindowFrame")
            .field("rect", &self.rect)
            .finish_non_exhaustive()
    }
}

/// Кто умеет снять окно. Личные программы отсекает вызывающий до вызова.
pub trait WindowEyes: Send + Sync {
    /// Кадр окна. `None`: снимать нельзя или нечем (пароль, защищённый стол, свёрнуто).
    fn frame(&self, window: WindowRef) -> Option<WindowFrame>;

    /// Уже снятый кадр картинкой JPEG с номерами `tags` у экранных мест, только в памяти. По
    /// умолчанию не умеет.
    fn numbered(&self, frame: &WindowFrame, tags: &[(u16, UiRect)]) -> Option<Vec<u8>> {
        let _ = (frame, tags);
        None
    }

    /// Уже снятый кадр картинкой JPEG, какой он есть: окно ради неё второй раз не снимают, страницу
    /// вырезают, а пароли закрашивают на кадре.
    fn picture(&self, frame: &WindowFrame) -> Option<Vec<u8>> {
        self.numbered(frame, &[])
    }

    /// Надписи в области уже снятого кадра, места экранные. Чужой текст. По умолчанию не умеет.
    fn read(&self, frame: &WindowFrame, area: UiRect) -> Vec<TextLine> {
        let _ = (frame, area);
        Vec::new()
    }

    /// То же, что [`read`](Self::read), но по словам: по ним находят подпись, которую надо нажать.
    fn words(&self, frame: &WindowFrame, area: UiRect) -> Vec<TextLine> {
        let _ = (frame, area);
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::{UiRect, WindowFrame};

    const fn rect(left: i32, top: i32, right: i32, bottom: i32) -> UiRect {
        UiRect {
            left,
            top,
            right,
            bottom,
        }
    }

    /// Окно 4 на 3 точки в месте (10, 20); в каждой точке её номер.
    fn frame() -> WindowFrame {
        WindowFrame {
            rect: rect(10, 20, 14, 23),
            width: 4,
            bgrx: (0..12u8).flat_map(|n| [n; 4]).collect(),
        }
    }

    fn points(frame: &WindowFrame) -> Vec<u8> {
        frame.bgrx.iter().step_by(4).copied().collect()
    }

    #[test]
    fn a_part_of_the_frame_is_cut_by_its_place_on_the_screen() {
        let part = frame().cut(rect(11, 21, 13, 23));
        let part = part.unwrap_or_else(|| unreachable!());
        assert_eq!((part.rect, part.width), (rect(11, 21, 13, 23), 2));
        assert_eq!(points(&part), [5, 6, 9, 10]);
        // Место, которое выходит за край окна, берётся до края, а чужого места на кадре нет.
        let edge = frame().cut(rect(0, 0, 11, 21));
        let edge = edge.unwrap_or_else(|| unreachable!());
        assert_eq!((edge.rect, points(&edge)), (rect(10, 20, 11, 21), vec![0]));
        assert!(frame().cut(rect(14, 20, 20, 23)).is_none());
    }

    #[test]
    fn a_covered_place_shows_nothing_and_the_rest_stays() {
        let mut all = frame();
        all.cover(rect(12, 0, 100, 22));
        assert_eq!(
            points(&all),
            [0, 1, 0x70, 0x70, 4, 5, 0x70, 0x70, 8, 9, 10, 11]
        );
    }
}
