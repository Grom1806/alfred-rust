//! Вид окна: короткая запись, а не код.
//!
//! Хозяин меняет готовые окна словами: «тёмный», «точки крупнее», «узор волной». Каждое слово
//! меняет одно поле записи, а из записи получаются краски всего окна. Цвета считаются в OKLCH: там
//! светлота, сочность и оттенок меняются порознь и одинаково на глаз, поэтому буквы читаются на
//! любом листе.

use serde::{Deserialize, Serialize};

use crate::face::Kind;
use crate::kit::Ink;

const PAPER: Ink = Ink::hex(0xF4_FAF6);
const INK: Ink = Ink::hex(0x10_312A);
const SOFT: Ink = Ink::hex(0x5B_7D72);
const LINE: Ink = Ink::hex(0xC9_DFD5);
const MINT: Ink = Ink::hex(0xDD_F0E7);
const PALE: Ink = Ink::hex(0xA3_C6B8);
const RAIL: Ink = Ink::hex(0x9D_BDAF);
const LIVE: Ink = Ink::hex(0xE2_491F);
const ACCENT: Ink = Ink::hex(0xC9_3A15);

/// Каким бывает лист.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tone {
    /// Светлый лист, тёмные буквы.
    #[default]
    Light,
    /// Тёмный лист, светлые буквы.
    Dark,
    /// Лист сам цветной.
    Color,
}

/// Форма точек.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Shape {
    /// Круглые.
    #[default]
    Round,
    /// Квадратные.
    Square,
    /// Ромбами.
    Diamond,
}

/// Где в плеере стоит узор записи.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lay {
    /// Слева от кнопок.
    #[default]
    Left,
    /// Справа от кнопок.
    Right,
    /// Над кнопками.
    Top,
    /// Почти всё окно, под ним одна строка.
    Only,
}

/// Часть плеера, которую можно убрать.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Part {
    /// Название.
    Name,
    /// Время.
    Time,
    /// Перемотка на 15 секунд.
    Hops,
    /// Звезда избранного.
    Star,
    /// Скорость.
    Speed,
    /// Громкость.
    Volume,
    /// Таймер сна.
    Sleep,
    /// Список записей.
    List,
}

/// Запись о виде. Чего в ней нет, то обычное.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Look {
    /// Оттенок листа, градусы.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hue: Option<f32>,
    /// Сочность: 0 серый, 1 обычный, 2 яркий.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rich: Option<f32>,
    /// Светлый, тёмный или цветной лист.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tone: Option<Tone>,
    /// Светлота листа, от 0 до 1.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub light: Option<f32>,
    /// Оттенок живой точки, градусы.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub live: Option<f32>,
    /// Во сколько раз точки крупнее обычных.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grain: Option<f32>,
    /// Форма точек.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shape: Option<Shape>,
    /// Во сколько раз буквы крупнее обычных.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<f32>,
    /// Узор записи в плеере.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub face: Option<Kind>,
    /// Где он стоит.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lay: Option<Lay>,
    /// Во сколько раз он крупнее обычного.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wide: Option<f32>,
    /// Чего в плеере не показывать.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hide: Option<Vec<Part>>,
}

impl Look {
    /// Прежний вид с новыми словами поверх.
    #[must_use]
    pub fn with(mut self, news: &Self) -> Self {
        fn put<T: Clone>(into: &mut Option<T>, new: Option<&T>) {
            if let Some(new) = new {
                *into = Some(new.clone());
            }
        }
        put(&mut self.hue, news.hue.as_ref());
        put(&mut self.rich, news.rich.as_ref());
        put(&mut self.tone, news.tone.as_ref());
        put(&mut self.light, news.light.as_ref());
        put(&mut self.live, news.live.as_ref());
        put(&mut self.grain, news.grain.as_ref());
        put(&mut self.shape, news.shape.as_ref());
        put(&mut self.text, news.text.as_ref());
        put(&mut self.face, news.face.as_ref());
        put(&mut self.lay, news.lay.as_ref());
        put(&mut self.wide, news.wide.as_ref());
        put(&mut self.hide, news.hide.as_ref());
        self
    }

    /// Спрятана ли эта часть плеера.
    pub fn hides(&self, part: Part) -> bool {
        self.hide.as_ref().is_some_and(|all| all.contains(&part))
    }

    fn painted(&self) -> bool {
        self.hue.is_some() || self.rich.is_some() || self.tone.is_some() || self.light.is_some()
    }

    /// Краски окна.
    pub fn palette(&self) -> Palette {
        let mut made = Palette {
            grain: self.grain.unwrap_or(1.0).clamp(0.6, 1.3),
            text: self.text.unwrap_or(1.0).clamp(0.9, 1.2),
            shape: self.shape.unwrap_or_default() as u8,
            ..Palette::default()
        };
        if self.painted() {
            for role in [
                &mut made.paper,
                &mut made.ink,
                &mut made.soft,
                &mut made.line,
                &mut made.mint,
                &mut made.pale,
                &mut made.rail,
            ] {
                *role = self.tinted(*role);
            }
        }
        if self.painted() || self.live.is_some() {
            made.live = self.spark(false);
            made.accent = self.spark(true);
        }
        made
    }

    /// Светлота листа. На среднем по светлоте листе не читаются ни белые буквы, ни тёмные, поэтому
    /// цветной лист отходит в ту сторону, где читаются.
    fn ground(&self) -> f32 {
        match self.tone.unwrap_or_default() {
            Tone::Light => self.light.unwrap_or(0.98).clamp(0.9, 1.0),
            Tone::Dark => self.light.unwrap_or(0.29).clamp(0.14, 0.36),
            Tone::Color => {
                let light = self.light.unwrap_or(0.5).clamp(0.3, 0.9);
                match light {
                    l if l <= 0.54 || l >= 0.66 => l,
                    l if l < 0.6 => 0.54,
                    _ => 0.66,
                }
            }
        }
    }

    /// Обычная краска в этом виде: светлое остаётся листом, тёмное чернилами.
    fn tinted(&self, ink: Ink) -> Ink {
        // Доля 0 это лист, 1 это чернила; между ними черты и бледные точки.
        const LIFT_DARK: Curve = &[
            [0.0, 0.0],
            [0.065, 0.075],
            [0.138, 0.165],
            [0.26, 0.33],
            [0.6, 0.7],
            [1.0, 1.0],
        ];
        const LIFT_COLOR: Curve = &[
            [0.0, 0.0],
            [0.065, 0.11],
            [0.138, 0.22],
            [0.26, 0.44],
            [0.6, 0.8],
            [1.0, 1.0],
        ];
        const RICH_LIGHT: Curve = &[
            [0.0, 0.008],
            [0.065, 0.025],
            [0.138, 0.03],
            [0.26, 0.045],
            [0.6, 0.043],
            [1.0, 0.043],
        ];
        const RICH_DARK: Curve = &[
            [0.0, 0.045],
            [0.065, 0.048],
            [0.138, 0.05],
            [0.26, 0.055],
            [0.6, 0.045],
            [1.0, 0.008],
        ];
        const RICH_COLOR: Curve = &[
            [0.0, 0.17],
            [0.065, 0.17],
            [0.138, 0.16],
            [0.26, 0.13],
            [0.6, 0.05],
            [1.0, 0.012],
        ];
        let share = ((0.98 - Lch::of(ink).light) / 0.69).clamp(0.0, 1.0);
        let ground = self.ground();
        let rich = self.rich.unwrap_or(1.0);
        let (light, chroma) = match self.tone.unwrap_or_default() {
            Tone::Light => (
                ground - (ground - 0.29) * share,
                along(RICH_LIGHT, share) * rich,
            ),
            Tone::Dark => (
                ground + (0.975 - ground) * along(LIFT_DARK, share),
                along(RICH_DARK, share) * rich,
            ),
            Tone::Color => {
                let far = if ground >= 0.6 { 0.24 } else { 0.985 };
                (
                    ground + (far - ground) * along(LIFT_COLOR, share),
                    along(RICH_COLOR, share) * rich.min(1.25),
                )
            }
        };
        let hue = self.hue.unwrap_or(165.0);
        Lch { light, chroma, hue }.ink()
    }

    /// Живая точка: красная, пока лист сам не стал тёплым. `words`: та же краска для букв, она
    /// плотнее, чтобы читалась.
    fn spark(&self, words: bool) -> Ink {
        let hue = self.hue.unwrap_or(165.0);
        let warm = hue > 5.0 && hue < 66.0 && self.rich.unwrap_or(1.0) > 1.1;
        let own = self.live;
        let tone = self.tone.unwrap_or_default();
        if tone == Tone::Color {
            let day = self.ground() >= 0.6;
            let (light, chroma, usual) = match (day, own.is_some()) {
                (true, false) => (0.5, 0.2, 29.0),
                (false, false) => (0.9, 0.15, 96.0),
                (true, true) => (0.5, 0.19, 29.0),
                (false, true) => (0.86, 0.15, 96.0),
            };
            let hue = own.unwrap_or(usual);
            return Lch { light, chroma, hue }.ink();
        }
        let hue = own.unwrap_or(if warm { 192.0 } else { 34.6 });
        let chroma = if own.is_some() || !warm { 0.195 } else { 0.1 };
        let (light, chroma) = match (tone, words) {
            (Tone::Dark, true) => (0.75, chroma * 0.85),
            (Tone::Dark, false) => (0.66, chroma),
            (_, true) => (0.52, chroma * 0.95),
            (_, false) => (0.614, chroma),
        };
        Lch { light, chroma, hue }.ink()
    }
}

/// Ломаная: по первому числу находится второе.
type Curve = &'static [[f32; 2]];

fn along(curve: Curve, t: f32) -> f32 {
    for pair in curve.windows(2) {
        if let [[from, a], [to, b]] = *pair
            && t <= to
        {
            return a + (b - a) * ((t - from) / (to - from)).max(0.0);
        }
    }
    curve.last().map_or(0.0, |[_, last]| *last)
}

/// Готовые краски окна.
#[derive(Clone, Debug, PartialEq)]
pub struct Palette {
    /// Лист.
    pub paper: Ink,
    /// Чернила: буквы и точки.
    pub ink: Ink,
    /// Второстепенные слова.
    pub soft: Ink,
    /// Черты и полоски.
    pub line: Ink,
    /// Подсветка под указателем.
    pub mint: Ink,
    /// Точки, до которых запись ещё не дошла.
    pub pale: Ink,
    /// Точки ползунка впереди.
    pub rail: Ink,
    /// Живая точка.
    pub live: Ink,
    /// Живая краска для букв.
    pub accent: Ink,
    /// Во сколько раз точки крупнее.
    pub grain: f32,
    /// Во сколько раз буквы крупнее.
    pub text: f32,
    /// Форма точек, как её ждёт видеокарта.
    pub shape: u8,
}

impl Default for Palette {
    fn default() -> Self {
        Self {
            paper: PAPER,
            ink: INK,
            soft: SOFT,
            line: LINE,
            mint: MINT,
            pale: PALE,
            rail: RAIL,
            live: LIVE,
            accent: ACCENT,
            grain: 1.0,
            text: 1.0,
            shape: 0,
        }
    }
}

impl Palette {
    /// Во сколько раз крупнее точка такого размера: мелкие растут по просьбе хозяина целиком, а
    /// большая живая точка почти нет, иначе закроет соседей.
    pub(crate) fn grain_of(&self, r: f32) -> f32 {
        match r {
            r if r < 4.0 => self.grain,
            r if r > 9.0 => 1.0,
            r => self.grain + (1.0 - self.grain) * (r - 4.0) / 5.0,
        }
    }
}

/// Цвет в OKLCH.
#[derive(Clone, Copy, Debug)]
struct Lch {
    light: f32,
    chroma: f32,
    hue: f32,
}

impl Lch {
    fn of(ink: Ink) -> Self {
        let line = |v: u8| {
            let v = f32::from(v) / 255.0;
            if v <= 0.040_45 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        let [r, g, b, _] = ink.0;
        let (r, g, b) = (line(r), line(g), line(b));
        let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
        let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
        let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
        let a = 1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s;
        let b = 0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s;
        Self {
            light: 0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
            chroma: a.hypot(b),
            hue: b.atan2(a).to_degrees().rem_euclid(360.0),
        }
    }

    /// Краска экрана. Чего экран не покажет, становится менее сочным, но того же оттенка.
    fn ink(self) -> Ink {
        const TRIES: usize = 22;
        let light = self.light.clamp(0.0, 1.0);
        let (sin, cos) = self.hue.to_radians().sin_cos();
        let mut chroma = self.chroma;
        let mut shown = [0.0; 3];
        for _ in 0..TRIES {
            let (a, b) = (cos * chroma, sin * chroma);
            let l = (light + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
            let m = (light - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
            let s = (light - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
            shown = [
                4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s,
                -1.268_438 * l + 2.609_757_4 * m - 0.341_319_4 * s,
                -0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s,
            ];
            if shown.iter().all(|v| (-0.002..1.002).contains(v)) {
                break;
            }
            chroma *= 0.88;
        }
        let byte = |v: f32| {
            let v = v.clamp(0.0, 1.0);
            let v = if v <= 0.003_130_8 {
                v * 12.92
            } else {
                1.055 * v.powf(1.0 / 2.4) - 0.055
            };
            (v.clamp(0.0, 1.0) * 255.0).round() as u8
        };
        let [r, g, b] = shown.map(byte);
        Ink([r, g, b, 255])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contrast(a: Ink, b: Ink) -> f32 {
        let shine = |ink: Ink| {
            let line = |v: u8| {
                let v = f32::from(v) / 255.0;
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * line(ink.0[0]) + 0.7152 * line(ink.0[1]) + 0.0722 * line(ink.0[2])
        };
        let (a, b) = (shine(a), shine(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn letters_are_readable_on_every_sheet() {
        for tone in [Tone::Light, Tone::Dark, Tone::Color] {
            for hue in (0..360).step_by(20) {
                for light in [0.2_f32, 0.38, 0.5, 0.6, 0.7, 0.9] {
                    let look = Look {
                        hue: Some(hue as f32),
                        rich: Some(1.2),
                        tone: Some(tone),
                        light: Some(light),
                        ..Look::default()
                    };
                    let made = look.palette();
                    let words = contrast(made.paper, made.ink);
                    assert!(words > 4.5, "{tone:?} {hue} {light}: {words}");
                }
            }
        }
    }

    #[test]
    fn a_word_changes_only_its_own_part_of_the_look() {
        let dark = Look {
            tone: Some(Tone::Dark),
            ..Look::default()
        };
        let bigger = Look {
            grain: Some(1.2),
            ..Look::default()
        };
        let both = dark.clone().with(&bigger);
        assert_eq!(both.tone, Some(Tone::Dark));
        assert_eq!(both.grain, Some(1.2));
        assert_eq!(Look::default().palette(), Palette::default());
        // Запись переживает запись на диск и обратно.
        let line = serde_json::to_string(&both).unwrap();
        assert_eq!(serde_json::from_str::<Look>(&line).unwrap(), both);
    }
}
