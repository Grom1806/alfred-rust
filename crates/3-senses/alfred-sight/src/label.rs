//! Подписи к увиденному: имена объектов от самой программы и прочитанный текст.
//!
//! Зрение знает место и цвет, программа знает имя. Здесь они сходятся по месту. Слова подписи
//! чужие: `Debug` показывает только их длину.

use std::fmt;

use alfred_desktop::UiRect;

use crate::segment::{Canvas, Form};

/// Доля общей площади, при которой подпись и объект считаются одним и тем же.
const SAME: f64 = 0.5;

/// Подпись с местом на экране.
#[derive(Clone, PartialEq, Eq)]
pub struct Label {
    /// Место в пикселях экрана.
    pub rect: UiRect,
    /// Имя объекта или строка текста. Чужой текст.
    pub text: Box<str>,
    /// Объект выделен в программе.
    pub selected: bool,
}

impl fmt::Debug for Label {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Label")
            .field("rect", &self.rect)
            .field("text_len", &self.text.chars().count())
            .field("selected", &self.selected)
            .finish()
    }
}

fn area(r: &UiRect) -> f64 {
    if r.is_empty() {
        0.0
    } else {
        f64::from(r.right - r.left) * f64::from(r.bottom - r.top)
    }
}

fn common(a: &UiRect, b: &UiRect) -> f64 {
    area(&UiRect {
        left: a.left.max(b.left),
        top: a.top.max(b.top),
        right: a.right.min(b.right),
        bottom: a.bottom.min(b.bottom),
    })
}

/// Подписи, разложенные по объектам холста.
pub(crate) struct Matched<'a> {
    /// Для каждого объекта его подпись.
    pub(crate) names: Vec<Option<&'a Label>>,
    /// Объект целиком накрыт подписью и отдельно не нужен (буквы прочитанной строки).
    pub(crate) covered: Vec<bool>,
    /// Подписи без своего объекта.
    pub(crate) alone: Vec<&'a Label>,
}

/// Разложить подписи: на листе, но не сам лист.
pub(crate) fn matched<'a>(canvas: &Canvas, labels: &'a [Label]) -> Matched<'a> {
    let mut out = Matched {
        names: vec![None; canvas.items.len()],
        covered: vec![false; canvas.items.len()],
        alone: Vec::new(),
    };
    let sheet = area(&canvas.sheet);
    for (at, label) in labels.iter().enumerate() {
        let size = area(&label.rect);
        let on_sheet = common(&label.rect, &canvas.sheet);
        if size <= 0.0 || on_sheet < size / 2.0 || on_sheet > sheet * 0.9 {
            continue;
        }
        // Те же слова на том же месте уже сказаны: имя от программы и прочитанная строка.
        let said = labels[..at].iter().any(|old| {
            common(&old.rect, &label.rect) > size * SAME
                && old
                    .text
                    .to_lowercase()
                    .contains(&*label.text.to_lowercase())
        });
        if said {
            continue;
        }
        let best = canvas
            .items
            .iter()
            .enumerate()
            .filter(|(n, _)| out.names[*n].is_none())
            .map(|(n, i)| {
                let both = common(&label.rect, &i.rect);
                (n, both / (size + area(&i.rect) - both))
            })
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .filter(|(_, same)| *same >= SAME);
        if let Some((n, _)) = best {
            out.names[n] = Some(label);
            continue;
        }
        for (n, i) in canvas.items.iter().enumerate() {
            if i.form == Form::Text && common(&label.rect, &i.rect) > area(&i.rect) * SAME {
                out.covered[n] = true;
            }
        }
        out.alone.push(label);
    }
    out
}
