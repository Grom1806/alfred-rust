//! Рисунок объектами: по строке на объект, снизу вверх. Так его пишет мозг.
//!
//! ```text
//! light left
//! layer фон
//! band 0 0 1000 300 #20305a #f0a070 8
//! rect 0 300 1000 260 #305030
//! oval 700 120 40 40 #ffe0a0
//! poly #403020 100,400 200,300 300,400
//! blob #205020 100,400 150,330 220,340 260,400
//! line #101010 3 100,400 200,420
//! curve #101010 3 100,400 150,380 200,420
//! ready "звезда" 500 60 30 30 #ffffff
//! thing ель 100 200 120 200 main=#103010 shade=#081808
//! poly main 500,0 1000,1000 0,1000
//! curve shade 30 500,0 520,1000
//! end
//! again ель 300 220 80 140 flip main=#204020
//! ```
//!
//! Внутри вещи (`thing`) точки и толщины считаются от её рамки, тоже 0..1000, а цвета зовутся по
//! именам: место, размер и краски вещи меняются, не трогая её частей. `again` ставит её ещё раз.
//!
//! Негодная строка пропускается и считается: одна опечатка не губит рисунок. Ответ чужой, поэтому
//! всё в нём ограничено: число объектов, точек, вложенность.

use std::collections::BTreeMap;

use crate::scene::{Pt, Rgb};

/// Лист, в единицах которого мозг пишет координаты.
pub const SHEET: (f32, f32) = (1000.0, 560.0);
/// То же целыми числами: пропорции листа с красками.
pub const SHEET_PX: (usize, usize) = (1000, 560);
/// Объектов в рисунке, не больше.
const MAX_OBJECTS: usize = 700;
/// Точек у одного объекта, не больше.
const MAX_PTS: usize = 200;
/// Строк в ответе, не больше.
const MAX_LINES: usize = 1500;
/// Разных вещей в ответе, не больше.
const MAX_THINGS: usize = 60;
/// Именованных цветов у вещи, не больше.
const MAX_NAMES: usize = 12;
/// Единиц в рамке вещи.
const BOX: f32 = 1000.0;
/// Полос в переходе цвета.
const MAX_BANDS: usize = 16;
/// Дальше этого от листа координата не осмысленна.
const FAR: f32 = 4000.0;

/// Что рисуем.
#[derive(Debug, Clone, PartialEq)]
pub enum Form {
    /// Прямоугольник по осям: левый верхний и правый нижний углы.
    Rect(Pt, Pt),
    /// Овал по осям: рамка.
    Oval(Pt, Pt),
    /// Любая замкнутая форма.
    Closed(Vec<Pt>),
    /// Линия такой толщины.
    Open(Vec<Pt>, f32),
    /// Готовая фигура программы, в рамке.
    Ready(Box<str>, Pt, Pt),
}

/// Один объект.
#[derive(Debug, Clone, PartialEq)]
pub struct Object {
    /// Форма.
    pub form: Form,
    /// Цвет.
    pub color: Rgb,
    /// Номер слоя в [`Picture::layers`].
    pub layer: usize,
}

/// Рисунок: объекты снизу вверх.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Picture {
    /// Объекты по порядку.
    pub objects: Vec<Object>,
    /// Имена слоёв и вещей: по ним ищут, что поправить.
    pub layers: Vec<Box<str>>,
    /// Откуда свет, как его назвал мозг.
    pub light: Box<str>,
    /// Сколько строк не разобрано.
    pub skipped: usize,
}

/// Где стоит вещь и какие у неё краски.
#[derive(Clone)]
struct Place {
    x: f32,
    y: f32,
    sx: f32,
    sy: f32,
    flip: bool,
    names: Vec<(Box<str>, Rgb)>,
}

impl Place {
    /// Сам лист: точки как есть, цвета только кодом.
    const HOME: Self = Self {
        x: 0.0,
        y: 0.0,
        sx: 1.0,
        sy: 1.0,
        flip: false,
        names: Vec::new(),
    };

    fn put(&self, p: Pt) -> Pt {
        let x = if self.flip { BOX - p.x } else { p.x };
        Pt::new(self.x + x * self.sx, self.y + p.y * self.sy)
    }

    /// Цвет кодом или именем краски этой вещи.
    fn color(&self, word: Option<&str>) -> Option<Rgb> {
        let word = word?;
        color(Some(word)).or_else(|| self.names.iter().find(|n| *n.0 == *word).map(|n| n.1))
    }

    /// `x y w h [flip] [имя=#цвет …]`. Краски, которых здесь нет, берутся из `old`.
    fn read<'a>(
        mut words: impl Iterator<Item = &'a str>,
        old: Vec<(Box<str>, Rgb)>,
    ) -> Option<Self> {
        let mut n = || number(words.next());
        let (x, y, w, h) = (n()?, n()?, n()?, n()?);
        if w <= 0.0 || h <= 0.0 {
            return None;
        }
        let mut out = Self {
            x,
            y,
            sx: w / BOX,
            sy: h / BOX,
            flip: false,
            names: old,
        };
        for word in words {
            if word == "flip" {
                out.flip = true;
            } else if let Some((name, code)) = word.split_once('=')
                && let Some(c) = color(Some(code))
            {
                if let Some(old) = out.names.iter_mut().find(|o| *o.0 == *name) {
                    old.1 = c;
                } else if out.names.len() < MAX_NAMES {
                    out.names.push((name.into(), c));
                }
            }
        }
        Some(out)
    }
}

/// Имя из одного или нескольких слов до первого числа и остаток строки.
fn named(rest: &str) -> Option<(&str, &str)> {
    let mut from = 0;
    for word in rest.split_whitespace() {
        let at = from + rest[from..].find(word)?;
        if number(Some(word)).is_some() {
            let name = rest[..at].trim();
            return (!name.is_empty()).then_some((name, &rest[at..]));
        }
        from = at + word.len();
    }
    None
}

/// Вещь: её краски и строки частей.
type Thing<'a> = (Vec<(Box<str>, Rgb)>, Vec<&'a str>);

fn number(word: Option<&str>) -> Option<f32> {
    let v: f32 = word?.trim_end_matches(',').parse().ok()?;
    (v.is_finite() && v.abs() <= FAR).then_some(v)
}

fn color(word: Option<&str>) -> Option<Rgb> {
    let hex = word?.strip_prefix('#')?;
    if !hex.is_ascii() {
        return None;
    }
    let part = |i: usize, n: usize| u8::from_str_radix(hex.get(i..i + n)?, 16).ok();
    match hex.len() {
        6 => Some(Rgb(part(0, 2)?, part(2, 2)?, part(4, 2)?)),
        3 => Some(Rgb(part(0, 1)? * 17, part(1, 1)? * 17, part(2, 1)? * 17)),
        _ => None,
    }
}

fn points<'a>(words: impl Iterator<Item = &'a str>, at: &Place) -> Option<Vec<Pt>> {
    let mut out = Vec::new();
    for word in words.take(MAX_PTS) {
        let (x, y) = word.split_once(',')?;
        out.push(at.put(Pt::new(number(Some(x))?, number(Some(y))?)));
    }
    Some(out)
}

/// Плавная кривая через все точки (Catmull–Rom), ломаной.
fn smooth(pts: &[Pt], closed: bool) -> Vec<Pt> {
    let n = pts.len();
    if n < 3 {
        return pts.to_vec();
    }
    let at = |i: isize| {
        let n = n as isize;
        let i = if closed {
            i.rem_euclid(n)
        } else {
            i.clamp(0, n - 1)
        };
        pts[i as usize]
    };
    let last = if closed { n } else { n - 1 };
    let mut out = vec![pts[0]];
    for i in 0..last as isize {
        let (a, b, c, d) = (at(i - 1), at(i), at(i + 1), at(i + 2));
        let long = (c.x - b.x).hypot(c.y - b.y);
        let steps = ((long / 9.0).ceil() as usize).clamp(2, 14);
        for k in 1..=steps {
            let t = k as f32 / steps as f32;
            let mix = |a: f32, b: f32, c: f32, d: f32| {
                0.5 * (2.0 * b
                    + (c - a) * t
                    + (2.0 * a - 5.0 * b + 4.0 * c - d) * t * t
                    + (3.0 * b - a - 3.0 * c + d) * t * t * t)
            };
            out.push(Pt::new(mix(a.x, b.x, c.x, d.x), mix(a.y, b.y, c.y, d.y)));
        }
    }
    out
}

fn blend(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let f = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * t).round() as u8;
    Rgb(f(a.0, b.0), f(a.1, b.1), f(a.2, b.2))
}

/// Рамка по углу и размерам; отрицательный размер и нулевая рамка негодны.
fn frame(x: f32, y: f32, w: f32, h: f32, at: &Place) -> Option<(Pt, Pt)> {
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let (a, b) = (at.put(Pt::new(x, y)), at.put(Pt::new(x + w, y + h)));
    Some((
        Pt::new(a.x.min(b.x), a.y.min(b.y)),
        Pt::new(a.x.max(b.x), a.y.max(b.y)),
    ))
}

impl Picture {
    /// Разобрать ответ мозга. `None`: рисунка в нём нет.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let mut out = Self::default();
        let mut things: BTreeMap<&str, Thing<'_>> = BTreeMap::new();
        // Вещь, внутри которой стоим. Без `Place` её строки только пропускаются.
        let mut inside: Option<(&str, Option<Place>)> = None;
        for line in text.lines().map(str::trim).take(MAX_LINES) {
            if line.is_empty() || line.starts_with("```") || line.starts_with("//") {
                continue;
            }
            let (word, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
            let rest = rest.trim();
            let ok = match word {
                "end" => {
                    inside = None;
                    true
                }
                "light" => {
                    out.light = rest.chars().take(20).collect();
                    true
                }
                "layer" => {
                    inside = None;
                    out.name_layer(rest);
                    true
                }
                "thing" => {
                    let begun = named(rest).and_then(|(name, tail)| {
                        Some((name, Place::read(tail.split_whitespace(), Vec::new())?))
                    });
                    let ok = begun.is_some();
                    inside = Some(begun.map_or(("", None), |(name, at)| {
                        out.name_layer(name);
                        if things.len() < MAX_THINGS {
                            things.insert(name, (at.names.clone(), Vec::new()));
                        }
                        (name, Some(at))
                    }));
                    ok
                }
                "again" => {
                    inside = None;
                    out.again(rest, &things).is_some()
                }
                _ => match &inside {
                    Some((name, Some(at))) => {
                        if let Some(thing) = things.get_mut(name) {
                            thing.1.push(line);
                        }
                        out.add(line, at).is_some()
                    }
                    Some((_, None)) => false,
                    None => out.add(line, &Place::HOME).is_some(),
                },
            };
            out.skipped += usize::from(!ok);
        }
        (!out.objects.is_empty()).then_some(out)
    }

    /// Правка к уже нарисованному `base`: только новые объекты, но вещи из него можно ставить
    /// снова по имени. `None`: новых объектов нет.
    #[must_use]
    pub fn parse_over(base: &str, fix: &str) -> Option<Self> {
        let old = Self::parse(base).map_or(0, |p| p.objects.len());
        // `layer` закрывает вещь, если первый ответ оборвался внутри неё.
        let mut all = Self::parse(&format!("{base}\nlayer правка\n{fix}"))?;
        all.objects.drain(..old.min(all.objects.len()));
        (!all.objects.is_empty()).then_some(all)
    }

    /// Рисовать только красками `colors`: каждый цвет меняется на ближайшую.
    pub fn use_only(&mut self, colors: &[Rgb]) {
        for o in &mut self.objects {
            if let Some(c) = colors.iter().min_by_key(|c| c.dist2(o.color)) {
                o.color = *c;
            }
        }
    }

    fn name_layer(&mut self, name: &str) {
        self.layers.push(name.chars().take(40).collect());
    }

    /// `ИМЯ x y w h [flip] [краски]`: ещё одна такая же вещь.
    fn again(&mut self, rest: &str, things: &BTreeMap<&str, Thing<'_>>) -> Option<()> {
        let (name, tail) = named(rest)?;
        let (names, lines) = things.get(name)?;
        let at = Place::read(tail.split_whitespace(), names.clone())?;
        self.name_layer(name);
        for line in lines {
            if self.add(line, &at).is_none() {
                self.skipped += 1;
            }
        }
        Some(())
    }

    fn push(&mut self, form: Form, color: Rgb) -> Option<()> {
        if self.objects.len() >= MAX_OBJECTS {
            return None;
        }
        self.objects.push(Object {
            form,
            color,
            layer: self.layers.len().saturating_sub(1),
        });
        Some(())
    }

    fn add(&mut self, line: &str, at: &Place) -> Option<()> {
        // Имя готовой фигуры в кавычках: в нём бывают пробелы.
        if let Some(rest) = line.strip_prefix("ready ") {
            let (name, rest) = rest.trim_start().strip_prefix('"')?.split_once('"')?;
            let mut w = rest.split_whitespace();
            let mut n = || number(w.next());
            let (x, y, wide, high) = (n()?, n()?, n()?, n()?);
            let c = at.color(w.next())?;
            let (a, b) = frame(x, y, wide, high, at)?;
            return self.push(Form::Ready(name.into(), a, b), c);
        }
        let mut words = line.split_whitespace();
        match words.next()? {
            "rect" => {
                let mut n = || number(words.next());
                let (x, y, w, h) = (n()?, n()?, n()?, n()?);
                let c = at.color(words.next())?;
                let (a, b) = frame(x, y, w, h, at)?;
                self.push(Form::Rect(a, b), c)
            }
            "oval" => {
                let mut n = || number(words.next());
                let (x, y, rx, ry) = (n()?, n()?, n()?, n()?);
                let c = at.color(words.next())?;
                let (a, b) = frame(x - rx, y - ry, rx * 2.0, ry * 2.0, at)?;
                self.push(Form::Oval(a, b), c)
            }
            "band" => {
                let mut n = || number(words.next());
                let (x, y, w, h) = (n()?, n()?, n()?, n()?);
                let (from, to) = (at.color(words.next())?, at.color(words.next())?);
                let count = words
                    .next()
                    .map_or(Some(8), |v| v.parse::<usize>().ok())?
                    .clamp(2, MAX_BANDS);
                let part = h / count as f32;
                for i in 0..count {
                    let t = i as f32 / (count - 1) as f32;
                    // Каждая полоса тянется до низа: щели между соседними невозможны.
                    let top = part * i as f32;
                    let (a, b) = frame(x, y + top, w, h - top, at)?;
                    self.push(Form::Rect(a, b), blend(from, to, t))?;
                }
                Some(())
            }
            kind @ ("poly" | "blob") => {
                let c = at.color(words.next())?;
                let pts = points(words, at).filter(|p| p.len() >= 3)?;
                let pts = if kind == "blob" {
                    smooth(&pts, true)
                } else {
                    pts
                };
                self.push(Form::Closed(pts), c)
            }
            kind @ ("line" | "curve") => {
                let c = at.color(words.next())?;
                let width =
                    number(words.next()).filter(|w| *w > 0.0)? * f32::midpoint(at.sx, at.sy);
                let pts = points(words, at).filter(|p| p.len() >= 2)?;
                let pts = if kind == "curve" {
                    smooth(&pts, false)
                } else {
                    pts
                };
                self.push(Form::Open(pts, width), c)
            }
            _ => None,
        }
    }

    /// Цвета рисунка без повторов.
    #[must_use]
    pub fn colors(&self) -> Vec<Rgb> {
        let mut out = Vec::new();
        for o in &self.objects {
            if !out.contains(&o.color) {
                out.push(o.color);
            }
        }
        out
    }

    /// Свести число цветов к `most`: самые близкие сливаются, редкий уступает частому.
    pub fn limit_colors(&mut self, most: usize) {
        loop {
            let mut count: Vec<(Rgb, usize)> = Vec::new();
            for o in &self.objects {
                match count.iter_mut().find(|c| c.0 == o.color) {
                    Some(c) => c.1 += 1,
                    None => count.push((o.color, 1)),
                }
            }
            if count.len() <= most.max(1) {
                return;
            }
            let mut best: Option<(u32, Rgb, Rgb)> = None;
            for (i, a) in count.iter().enumerate() {
                for b in &count[i + 1..] {
                    let d = a.0.dist2(b.0);
                    if best.is_none_or(|(least, ..)| d < least) {
                        let (keep, drop) = if a.1 >= b.1 { (a.0, b.0) } else { (b.0, a.0) };
                        best = Some((d, keep, drop));
                    }
                }
            }
            let Some((_, keep, drop)) = best else { return };
            for o in &mut self.objects {
                if o.color == drop {
                    o.color = keep;
                }
            }
        }
    }
}
