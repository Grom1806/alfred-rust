//! Приёмы рисования: удачно нарисованная вещь ложится в другую картину без мозга.
//!
//! Мозг пишет сцену строками, вещь это блок `thing … end`. Части вещи стоят внутри её рамки
//! (0..1000), цвета названы по имени, свет один на сцену, поэтому место, размер, цвета и свет уже
//! роли. [`Sketches::learn`] проверяет, что в блоке не осталось ничего, кроме ролей, а
//! [`Sketches::expand`] разворачивает строку `thing … use=приём` в обычный блок до разбора сцены.
//!
//! Вещь сначала на пробе. Приёмом она становится, когда зритель узнал её и на другом рисунке, а
//! не узнанная забывается ([`Sketches::judged`]).

use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

mod part;

use part::{Part, colour, number};

/// Больше частей у одной вещи не бывает.
const MAX_PARTS: usize = 80;
/// Приёмов в книге и вариантов одной вещи.
const MAX_KEPT: usize = 200;
const MAX_ALIKE: usize = 3;
/// Рамка другой формы сплющила бы вещь.
const MAX_STRETCH: f32 = 1.6;
/// Мельче этого (в единицах листа 1000×560) часть не видна, рисовать её незачем.
const VISIBLE: f32 = 1.5;

/// Как мозгу пользоваться приёмами; список имён идёт следом.
pub const USE_SYSTEM: &str = "\
You already know how to draw the things listed below. To place one, write only its header line with \
`use=<name>`, no parts and no `end`, for example `thing tree 100 200 120 200 use=tree main=#204020`. Give the \
frame and the colours that fit this picture; colours you leave out are chosen for you. Keep the \
frame close to the shape given as width:height. Draw everything else as usual.";

/// Почему вещь не стала приёмом.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flaw {
    /// Такой вещи в сцене нет или она нарисована приёмом.
    Absent,
    /// Строка не разобралась, частей нет или слишком много.
    Parts,
    /// Цвет не назван в заголовке: при другой палитре он остался бы прежним.
    Colour,
    /// Часть далеко за рамкой: она привязана к соседям.
    Outside,
}

/// Одна вещь с ролями.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Sketch {
    /// Имя для мозга, без пробелов.
    title: String,
    /// Как вещь звалась в сцене.
    name: String,
    /// Ширина к высоте на листе.
    ratio: f32,
    light: Option<String>,
    /// Цвета первого рисунка.
    colours: Vec<(String, [u8; 3])>,
    parts: Vec<Part>,
    /// Узнана и на другом рисунке.
    proven: bool,
    used: u64,
}

/// Развёрнутая сцена.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Expanded {
    /// Та же сцена, где вместо `use=` стоят части.
    pub scene: String,
    /// Приёмы, которые легли в рисунок: о них потом спросить зрителя.
    pub used: Vec<String>,
    /// Вещи, которые приём нарисовать не смог: их рисует мозг. Из сцены они убраны.
    pub missing: Vec<String>,
}

/// Приёмы рисования. Хранение на стороне вызывающего: книга сериализуется целиком.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Sketches {
    kept: Vec<Sketch>,
    clock: u64,
}

/// Заголовок вещи.
struct Header<'a> {
    name: String,
    frame: [f32; 4],
    colours: Vec<(&'a str, [u8; 3])>,
    method: Option<&'a str>,
    flip: bool,
}

fn header(line: &str) -> Option<Header<'_>> {
    let words: Vec<&str> = line.strip_prefix("thing ")?.split_whitespace().collect();
    let at = words.iter().position(|w| number(w).is_some())?;
    let mut frame = [0.0_f32; 4];
    for (n, slot) in frame.iter_mut().enumerate() {
        *slot = number(words.get(at + n)?)?;
    }
    if at == 0 || frame[2] <= 0.0 || frame[3] <= 0.0 {
        return None;
    }
    let mut out = Header {
        name: words[..at].join(" "),
        frame,
        colours: Vec::new(),
        method: None,
        flip: false,
    };
    for word in &words[at + 4..] {
        match word.split_once('=') {
            Some(("use", title)) => out.method = Some(title),
            // Негодное слово разбор рисунка тоже пропускает.
            Some((name, value)) => out.colours.extend(colour(value).map(|c| (name, c))),
            None => out.flip |= *word == "flip",
        }
    }
    Some(out)
}

/// Строка верхнего уровня: блок перед ней кончился, даже если `end` забыт.
fn outer(line: &str) -> bool {
    let word = line.split_whitespace().next().unwrap_or_default();
    matches!(word, "thing" | "again" | "light" | "layer" | "end")
}

/// Пустая строка, ограда ответа или пояснение: в рисунке их нет.
fn blank(line: &str) -> bool {
    line.is_empty() || line.starts_with("```") || line.starts_with("//")
}

fn light_of(scene: &str) -> Option<&str> {
    let mut lines = scene.lines().map(str::trim);
    lines.find_map(|l| l.strip_prefix("light ")).map(str::trim)
}

/// Цвет, который следовал за главным: тот же оттенок, темнее или светлее. `None`: он сам по себе,
/// как коричневый ствол у зелёной кроны.
fn follows(main: [u8; 3], other: [u8; 3], new: [u8; 3]) -> Option<[u8; 3]> {
    let sum = |c: [u8; 3]| c.iter().map(|x| f32::from(*x)).sum::<f32>();
    let (a, b) = (sum(main), sum(other));
    if a < 1.0 || b < 1.0 {
        return None;
    }
    let near = |(x, y): (&u8, &u8)| (f32::from(*x) / a - f32::from(*y) / b).abs() < 0.12;
    if !main.iter().zip(&other).all(near) {
        return None;
    }
    let shift = |c: u8| {
        let c = f32::from(c);
        let next = if b <= a {
            c * b / a
        } else {
            // Светлее: к белому на ту же долю пути.
            c + (255.0 - c) * (b - a) / (765.0 - a).max(1.0)
        };
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let byte = next.clamp(0.0, 255.0).round() as u8;
        byte
    };
    Some(new.map(shift))
}

impl Sketch {
    /// Блок в этой рамке. `None`: рамка другой формы, свет, которого вещь не знает, или готовой
    /// фигуры в этой программе нет.
    fn draw(
        &self,
        head: &Header<'_>,
        light: Option<&str>,
        ready: &dyn Fn(&str) -> bool,
    ) -> Option<String> {
        let ratio = head.frame[2] / head.frame[3];
        let stretch = (ratio / self.ratio).max(self.ratio / ratio);
        if stretch > MAX_STRETCH {
            return None;
        }
        // Свет с другой стороны: вещь отражается. Иначе тени легли бы неверно.
        let turned = match (self.light.as_deref(), light) {
            (Some("left"), Some("right")) | (Some("right"), Some("left")) => true,
            (a, b) if a == b => false,
            _ if self.colours.len() < 2 => false,
            _ => return None,
        };
        // У вещи с тенями отражение по просьбе перенесло бы и тень.
        if head.flip && self.light.is_some() && self.colours.len() > 1 {
            return None;
        }
        let mirror = turned || head.flip;

        let said = |name: &str| head.colours.iter().find(|c| c.0 == name).map(|c| c.1);
        let main = self.colours.first();
        let mut out = format!("thing {}", head.name);
        for n in head.frame {
            let _ = write!(out, " {n}");
        }
        for (name, old) in &self.colours {
            let moved = main.and_then(|(m, was)| follows(*was, *old, said(m)?));
            let [r, g, b] = said(name).or(moved).unwrap_or(*old);
            let _ = write!(out, " {name}=#{r:02x}{g:02x}{b:02x}");
        }
        for part in &self.parts {
            if part.ready().is_some_and(|name| mirror || !ready(name)) {
                return None;
            }
            let (w, h) = part.size();
            let seen = (w * head.frame[2]).max(h * head.frame[3]) / 1000.0;
            if seen >= VISIBLE {
                let _ = write!(out, "\n{}", part.written(mirror));
            }
        }
        Some(out)
    }
}

impl Sketches {
    /// Сколько приёмов, вместе с пробными.
    #[must_use]
    pub fn len(&self) -> usize {
        self.kept.len()
    }

    /// Пуста ли книга.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.kept.is_empty()
    }

    /// Запомнить на пробу вещь `name` из сцены, в которой зритель её узнал. Отдаёт имя приёма.
    ///
    /// # Errors
    /// [`Flaw`]: вещь держится не только на ролях.
    pub fn learn(&mut self, scene: &str, name: &str) -> Result<String, Flaw> {
        let lines: Vec<&str> = scene.lines().map(str::trim).collect();
        let found = lines.iter().enumerate().filter_map(|(at, l)| {
            let head = header(l).filter(|h| h.name == name && h.method.is_none() && !h.flip)?;
            Some((at, head))
        });
        // Описана не раз: крупная нарисована подробнее.
        let area = |h: &Header<'_>| h.frame[2] * h.frame[3];
        let (at, head) = found
            .max_by(|a, b| area(&a.1).total_cmp(&area(&b.1)))
            .ok_or(Flaw::Absent)?;
        let body = lines[at + 1..].iter().take_while(|l| !outer(l));
        let mut parts = Vec::new();
        for line in body.filter(|l| !blank(l)) {
            parts.push(Part::parse(line).ok_or(Flaw::Parts)?);
        }
        if parts.is_empty() || parts.len() > MAX_PARTS {
            return Err(Flaw::Parts);
        }
        let named = |c: &str| head.colours.iter().any(|(n, _)| *n == c);
        if !parts.iter().all(|p| p.colours().all(named)) {
            return Err(Flaw::Colour);
        }
        if !parts.iter().all(Part::inside) {
            return Err(Flaw::Outside);
        }
        self.clock += 1;
        let sketch = Sketch {
            title: String::new(),
            name: name.to_owned(),
            ratio: head.frame[2] / head.frame[3],
            light: light_of(scene).map(str::to_owned),
            colours: head
                .colours
                .iter()
                .map(|(n, c)| ((*n).to_owned(), *c))
                .collect(),
            parts,
            proven: false,
            used: self.clock,
        };
        if let Some(old) = self
            .kept
            .iter()
            .find(|k| k.name == name && k.parts == sketch.parts)
        {
            return Ok(old.title.clone());
        }
        self.room(name);
        let base = name.split_whitespace().collect::<Vec<_>>().join("-");
        let free = |t: &String| !self.kept.iter().any(|k| k.title == *t);
        let title = std::iter::once(base.clone())
            .chain((2..=MAX_KEPT + 1).map(|n| format!("{base}-{n}")))
            .find(free)
            .unwrap_or(base);
        self.kept.push(Sketch {
            title: title.clone(),
            ..sketch
        });
        Ok(title)
    }

    /// Освободить место: сначала уходят пробные, потом давно не нужные.
    fn room(&mut self, name: &str) {
        let weakest = |kept: &[Sketch], same: bool| {
            (0..kept.len())
                .filter(|i| !same || kept[*i].name == name)
                .min_by_key(|i| (kept[*i].proven, kept[*i].used))
        };
        let alike = self.kept.iter().filter(|k| k.name == name).count();
        let gone = if alike >= MAX_ALIKE {
            weakest(&self.kept, true)
        } else if self.kept.len() >= MAX_KEPT {
            weakest(&self.kept, false)
        } else {
            None
        };
        if let Some(i) = gone {
            self.kept.swap_remove(i);
        }
    }

    /// Имена приёмов для мозга, по строке, свежие первыми: «ель 3:5 main shade». Пробные только
    /// на учёбе (`trial`): в рисунок хозяина идёт лишь доказанное.
    #[must_use]
    pub fn titles(&self, trial: bool, limit: usize) -> Vec<String> {
        let mut all: Vec<&Sketch> = self.kept.iter().filter(|k| k.proven || trial).collect();
        all.sort_by_key(|k| std::cmp::Reverse(k.used));
        all.iter()
            .take(limit)
            .map(|k| {
                let (w, h) = if k.ratio >= 1.0 {
                    (k.ratio * 10.0, 10.0)
                } else {
                    (10.0, 10.0 / k.ratio)
                };
                let colours: Vec<&str> = k.colours.iter().map(|c| &*c.0).collect();
                format!("{} {w:.0}:{h:.0} {}", k.title, colours.join(" "))
            })
            .collect()
    }

    /// Развернуть приёмы в сцене. `ready`: есть ли в этой программе такая готовая фигура.
    #[must_use]
    pub fn expand(&self, scene: &str, trial: bool, ready: &dyn Fn(&str) -> bool) -> Expanded {
        let light = light_of(scene);
        let mut out = Expanded::default();
        // Приём стоит одной строкой, следующие фигуры уже на листе. Но если мозг всё же дописал
        // части и `end`, они лишние.
        let lines: Vec<&str> = scene.lines().map(str::trim).collect();
        let mut at = 0;
        while let Some(line) = lines.get(at) {
            at += 1;
            let asked = header(line).and_then(|h| h.method.map(|m| (h, m)));
            if let Some((head, title)) = asked {
                let next = lines[at..].iter().position(|l| outer(l));
                if let Some(end) = next.map(|n| at + n).filter(|n| lines[*n] == "end") {
                    at = end + 1;
                }
                let known = |k: &&Sketch| k.title == title && (k.proven || trial);
                let method = self.kept.iter().find(known);
                if let Some(block) = method.and_then(|k| k.draw(&head, light, ready)) {
                    out.scene.push_str(&block);
                    out.scene.push_str("\nend\n");
                    if !out.used.iter().any(|u| u == title) {
                        out.used.push(title.to_owned());
                    }
                } else {
                    out.missing.push(head.name);
                }
                continue;
            }
            // Копия вещи, которой в сцене не оказалось, тоже не рисуется.
            let copy = line.strip_prefix("again ");
            let lost = copy.is_some_and(|c| {
                let of = |m: &String| c.strip_prefix(&**m).is_some_and(|r| r.starts_with(' '));
                out.missing.iter().any(of)
            });
            if !lost && !blank(line) {
                out.scene.push_str(line);
                out.scene.push('\n');
            }
        }
        out
    }

    /// Что сказал зритель о приёме на новом рисунке: узнанный доказан, не узнанный забыт.
    pub fn judged(&mut self, title: &str, recognised: bool) {
        self.clock += 1;
        let now = self.clock;
        self.kept.retain(|k| recognised || k.title != title);
        if let Some(k) = self.kept.iter_mut().find(|k| k.title == title) {
            k.proven = true;
            k.used = now;
        }
    }
}

#[cfg(test)]
mod tests;
