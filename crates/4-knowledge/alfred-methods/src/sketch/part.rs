//! Одна часть вещи: фигура внутри рамки 0..1000.

use serde::{Deserialize, Serialize};

/// За рамку часть выходит не дальше этого.
const EDGE: f32 = 250.0;
const MAX_POINTS: usize = 200;

/// Цвет `#rrggbb` или `#rgb`.
pub(super) fn colour(text: &str) -> Option<[u8; 3]> {
    let hex = text.strip_prefix('#')?;
    let n = u32::from_str_radix(hex, 16).ok()?;
    let [_, r, g, b] = match hex.len() {
        6 => n.to_be_bytes(),
        3 => (((n & 0xf00) << 8 | (n & 0xf0) << 4 | n & 0xf) * 0x11).to_be_bytes(),
        _ => return None,
    };
    Some([r, g, b])
}

/// Число; запятая после него лишняя, но не мешает.
pub(super) fn number(text: &str) -> Option<f32> {
    let n: f32 = text.trim_end_matches(',').parse().ok()?;
    n.is_finite().then_some(n)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Form {
    /// Рамка `x y w h` и слова после неё: цвета и число полос.
    Box([f32; 4]),
    /// Середина и полуоси.
    Oval([f32; 4]),
    /// Точки; у линий перед ними толщина.
    Points(Option<f32>, Vec<[f32; 2]>),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct Part {
    /// `rect`, `oval`, `band`, `poly`, `blob`, `line`, `curve`, `ready`.
    word: String,
    /// Готовая фигура программы.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    figure: Option<String>,
    form: Form,
    colours: Vec<String>,
    /// Число полос.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    bands: Option<u16>,
}

impl Part {
    pub(super) fn parse(line: &str) -> Option<Self> {
        let (word, mut rest) = line.trim().split_once(' ')?;
        let mut figure = None;
        if word == "ready" {
            let (name, tail) = rest.trim().strip_prefix('"')?.split_once('"')?;
            if name.is_empty() {
                return None;
            }
            figure = Some(name.to_owned());
            rest = tail;
        }
        let words: Vec<&str> = rest.split_whitespace().collect();
        let four = || -> Option<[f32; 4]> {
            let all: Option<Vec<f32>> = words.get(..4)?.iter().map(|w| number(w)).collect();
            let all: [f32; 4] = all?.try_into().ok()?;
            (all[2] > 0.0 && all[3] > 0.0).then_some(all)
        };
        let points = |from: usize| -> Option<Vec<[f32; 2]>> {
            let list = words.get(from..).filter(|l| l.len() <= MAX_POINTS)?;
            list.iter()
                .map(|p| {
                    let (x, y) = p.split_once(',')?;
                    Some([number(x)?, number(y)?])
                })
                .collect()
        };
        let (form, colours, bands) = match (word, words.len()) {
            ("rect" | "ready", 5) | ("band", 6) => (Form::Box(four()?), &words[4..], None),
            ("oval", 5) => (Form::Oval(four()?), &words[4..], None),
            ("band", 7) => {
                let count = words[6].parse().ok().filter(|n| (1..=64).contains(n))?;
                (Form::Box(four()?), &words[4..6], Some(count))
            }
            ("poly" | "blob", 4..) => (Form::Points(None, points(1)?), &words[..1], None),
            ("line" | "curve", 4..) => {
                let width = number(words[1]).filter(|w| *w > 0.0)?;
                (Form::Points(Some(width), points(2)?), &words[..1], None)
            }
            _ => return None,
        };
        Some(Self {
            word: word.to_owned(),
            figure,
            form,
            colours: colours.iter().map(|c| (*c).to_owned()).collect(),
            bands,
        })
    }

    pub(super) fn colours(&self) -> impl Iterator<Item = &str> {
        self.colours.iter().map(String::as_str)
    }

    pub(super) fn ready(&self) -> Option<&str> {
        self.figure.as_deref()
    }

    /// Левый верхний и правый нижний углы.
    fn bounds(&self) -> [f32; 4] {
        match &self.form {
            Form::Box([x, y, w, h]) => [*x, *y, x + w, y + h],
            Form::Oval([x, y, rx, ry]) => [x - rx, y - ry, x + rx, y + ry],
            Form::Points(_, list) => list.iter().fold(
                [f32::MAX, f32::MAX, f32::MIN, f32::MIN],
                |[a, b, c, d], [x, y]| [a.min(*x), b.min(*y), c.max(*x), d.max(*y)],
            ),
        }
    }

    pub(super) fn inside(&self) -> bool {
        let [a, b, c, d] = self.bounds();
        a >= -EDGE && b >= -EDGE && c <= 1000.0 + EDGE && d <= 1000.0 + EDGE
    }

    pub(super) fn size(&self) -> (f32, f32) {
        let [a, b, c, d] = self.bounds();
        (c - a, d - b)
    }

    /// Строка части, отражённая слева направо, если `mirror`.
    pub(super) fn written(&self, mirror: bool) -> String {
        let flip = |x: f32| if mirror { 1000.0 - x } else { x };
        let mut out = vec![self.word.clone()];
        if let Some(name) = &self.figure {
            out.push(format!("\"{name}\""));
        }
        let colours = self.colours.iter().cloned();
        match &self.form {
            Form::Box([x, y, w, h]) => {
                let left = if mirror { flip(x + w) } else { *x };
                out.extend([left, *y, *w, *h].map(|n| n.to_string()));
                out.extend(colours);
                out.extend(self.bands.map(|n| n.to_string()));
            }
            Form::Oval([x, y, rx, ry]) => {
                out.extend([flip(*x), *y, *rx, *ry].map(|n| n.to_string()));
                out.extend(colours);
            }
            Form::Points(width, list) => {
                out.extend(colours);
                out.extend(width.map(|w| w.to_string()));
                out.extend(list.iter().map(|[x, y]| format!("{},{y}", flip(*x))));
            }
        }
        out.join(" ")
    }
}
