//! Свойства выделенного объекта: поля панели рядом с холстом как пары «подпись: значение».
//!
//! Ширина, высота, положение, шрифт: так размер проверяется числом, а не по картинке.
//! Механизм общий: берутся поля ввода, списки и счётчики окна. Подпись — имя поля или связь
//! `LabeledBy` от программы, а если их нет, ближайшая надпись слева или над полем, между
//! которой и полем нет другого поля. Расстояния считаются от высоты самого поля, поэтому не
//! зависят от масштаба экрана. Пароли не читаются, многострочное значение — это уже текст
//! документа и не берётся, длинное обрезается с пометкой. Значения — чужой текст: `Debug` их
//! не показывает.

use std::fmt;

use crate::{ContentCut, UiRect, clip_name};

/// Длиннее значение обрезается и помечается.
pub const VALUE_CHARS: usize = 80;
/// Дальше по строке слева подпись не относится к полю: столько высот поля.
const LEFT_HEIGHTS: i32 = 10;
/// То же для подписи сверху.
const ABOVE_HEIGHTS: i32 = 2;
/// Подпись может заезжать на поле (рамки соседей касаются): на такую долю высоты.
const OVERLAP_PART: i32 = 5;

/// Одно свойство.
#[derive(Clone, PartialEq, Eq)]
pub struct Property {
    /// Подпись поля без двоеточия.
    pub label: Box<str>,
    /// Значение как показано в поле, не длиннее [`VALUE_CHARS`] символов.
    pub value: Box<str>,
    /// Значение обрезано: сравнивать его целиком нельзя.
    pub clipped: bool,
    /// Где поле на экране.
    pub rect: UiRect,
}

impl fmt::Debug for Property {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Property")
            .field("label_len", &self.label.chars().count())
            .field("value_len", &self.value.chars().count())
            .field("clipped", &self.clipped)
            .field("rect", &self.rect)
            .finish()
    }
}

/// Пределы одного чтения.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PropertyLimits {
    /// Больше полей не читать.
    pub max_fields: usize,
}

/// Свойства, прочитанные из окна, в порядке программы.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Properties {
    /// Пары «подпись: значение».
    pub items: Vec<Property>,
    /// Чем обрезано; `None` — прочитано всё.
    pub cut: Option<ContentCut>,
}

/// Поле окна до подбора подписи.
#[derive(Clone)]
pub struct RawField {
    /// Где поле.
    pub rect: UiRect,
    /// Имя поля или имя его `LabeledBy` (пустое — подпись ищется по месту).
    pub name: Box<str>,
    /// Значение поля. Пустое — не читалось (пароль, предел), но место поле занимает.
    pub value: Box<str>,
}

/// Подобрать подписи и отсеять лишнее: пустые и многострочные значения, поля без подписи и
/// повторы (список с полем внутри отдаёт одно и то же дважды). `fields` — все поля окна, в том
/// числе без значения: они не дают соседу взять чужую подпись. `texts` — надписи окна.
pub fn pair_properties(fields: &[RawField], texts: &[(UiRect, Box<str>)]) -> Vec<Property> {
    let mut out: Vec<Property> = Vec::new();
    for field in fields {
        let value = field.value.trim();
        if value.is_empty() || value.contains(['\n', '\r']) {
            continue;
        }
        let own = tidy(&field.name);
        let label = if own.is_empty() {
            label_by_place(field.rect, fields, texts).map_or("", tidy)
        } else {
            own
        };
        if label.is_empty() {
            continue;
        }
        let (value, clipped) = match value.char_indices().nth(VALUE_CHARS) {
            Some((end, _)) => (&value[..end], true),
            None => (value, false),
        };
        let repeat = out
            .iter()
            .any(|p| &*p.value == value && overlaps(p.rect, field.rect));
        if !repeat {
            out.push(Property {
                label: clip_name(label),
                value: value.into(),
                clipped,
                rect: field.rect,
            });
        }
    }
    out
}

/// Подпись без пробелов и двоеточия на конце.
fn tidy(label: &str) -> &str {
    label.trim().trim_end_matches([':', '：']).trim_end()
}

const fn overlaps(a: UiRect, b: UiRect) -> bool {
    a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom
}

/// Общая часть двух отрезков; не больше нуля — не пересекаются.
fn shared(a: (i32, i32), b: (i32, i32)) -> i32 {
    a.1.min(b.1) - a.0.max(b.0)
}

/// Ближайшая надпись слева в той же строке или прямо над полем, не отделённая другим полем.
/// При равном расстоянии выигрывает левая.
fn label_by_place<'a>(
    field: UiRect,
    fields: &[RawField],
    texts: &'a [(UiRect, Box<str>)],
) -> Option<&'a str> {
    let height = field.bottom - field.top;
    let slack = height / OVERLAP_PART;
    let row = |r: UiRect| (r.top, r.bottom);
    let column = |r: UiRect| (r.left, r.right);
    let others = || {
        fields
            .iter()
            .map(|f| f.rect)
            .filter(|r| !overlaps(*r, field))
    };
    let left = texts.iter().filter_map(|(r, t)| {
        let gap = field.left - r.right;
        let same_row = shared(row(*r), row(field)) * 2 >= (r.bottom - r.top).min(height);
        let fits = same_row && (-slack..=height.saturating_mul(LEFT_HEIGHTS)).contains(&gap);
        let taken = || {
            others()
                .any(|o| o.right > r.right && o.left < field.left && shared(row(o), row(field)) > 0)
        };
        (fits && !taken()).then_some((gap, 0, t))
    });
    let above = texts.iter().filter_map(|(r, t)| {
        let gap = field.top - r.bottom;
        let fits = shared(column(*r), column(field)) > 0
            && (-slack..=height.saturating_mul(ABOVE_HEIGHTS)).contains(&gap);
        let taken = || {
            others().any(|o| {
                o.bottom > r.bottom && o.top < field.top && shared(column(o), column(field)) > 0
            })
        };
        (fits && !taken()).then_some((gap, 1, t))
    });
    left.chain(above)
        .min_by_key(|(gap, side, _)| (*gap, *side))
        .map(|(_, _, t)| &**t)
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn rect(left: i32, top: i32, width: i32) -> UiRect {
        UiRect {
            left,
            top,
            right: left + width,
            bottom: top + 20,
        }
    }

    fn field(r: UiRect, name: &str, value: &str) -> RawField {
        RawField {
            rect: r,
            name: name.into(),
            value: value.into(),
        }
    }

    #[test]
    fn label_comes_from_name_then_left_then_above() {
        let texts = [
            (rect(0, 0, 60), "Высота:".into()),
            (rect(300, 70, 60), "Шрифт".into()),
            (rect(0, 100, 60), "Ширина".into()),
        ];
        let fields = [
            field(rect(70, 0, 50), "", "5 см"),
            field(rect(300, 100, 100), "", "Arial"),
            field(rect(70, 100, 50), "Положение X", "2 см"),
        ];
        let got: Vec<(Box<str>, Box<str>)> = pair_properties(&fields, &texts)
            .into_iter()
            .map(|p| (p.label, p.value))
            .collect();
        let want = [
            ("Высота", "5 см"),
            ("Шрифт", "Arial"),
            ("Положение X", "2 см"),
        ];
        assert_eq!(got, want.map(|(l, v)| (l.into(), v.into())));
    }

    #[test]
    fn second_field_in_a_row_does_not_take_the_first_label() {
        let texts = [(rect(0, 0, 60), "Высота".into())];
        let fields = [
            field(rect(70, 0, 50), "", "5 см"),
            field(rect(130, 0, 50), "", "7 см"),
        ];
        let got = pair_properties(&fields, &texts);
        assert_eq!(got.len(), 1);
        assert_eq!(&*got[0].value, "5 см");
    }

    #[test]
    fn multiline_unlabelled_and_repeated_fields_are_dropped_long_ones_clipped() {
        let long = "а".repeat(VALUE_CHARS + 1);
        let fields = [
            field(rect(0, 0, 80), "Заметки", "строка\nещё строка"),
            field(rect(0, 40, 80), "", "без подписи"),
            field(rect(0, 80, 80), "Кегль", "12"),
            field(rect(2, 80, 60), "Кегль", "12"),
            field(rect(0, 120, 80), "Формула", &long),
        ];
        let got = pair_properties(&fields, &[]);
        assert_eq!(got.len(), 2);
        assert!(got[1].clipped && got[1].value.chars().count() == VALUE_CHARS);
        assert!(!format!("{got:?}").contains("Кегль"));
    }
}
