//! Что сейчас собрано и где это стоит на экране.
//!
//! Экран меряется в единицах Windows (96 на дюйм), y вниз. Тот же расчёт места точки сделан в
//! шейдере; здесь он нужен один раз на перетекание, чтобы решить, какая точка куда полетит.

use std::f32::consts::TAU;
use std::sync::Arc;

use crate::cloud::{Dot, Kind, PAPER, flag};
use crate::dice::Dice;
use crate::math::{Place, V3};
use crate::rig::{Age, Senses, moves_by_itself, plays_until, settle, shows_all_in};
use crate::scene::{Figure, MAX_PARTS};
use crate::sketch::Picture;

/// Прямоугольник на экране.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    /// Левый край.
    pub x: f32,
    /// Верхний край.
    pub y: f32,
    /// Ширина.
    pub w: f32,
    /// Высота.
    pub h: f32,
}

impl Rect {
    /// Середина.
    pub fn middle(&self) -> [f32; 2] {
        [self.x + self.w / 2.0, self.y + self.h / 2.0]
    }

    /// Толщина пены, которая его обнимает. Вокруг большого окна она толще: одна и та же смотрелась
    /// бы там ниткой.
    pub fn foam(&self) -> f32 {
        11.5 * ((self.w + self.h) / 800.0).sqrt().clamp(1.0, 1.8)
    }
}

/// Как видна картина показа.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct View {
    /// Середина её низа на экране.
    pub foot: [f32; 2],
    /// Во сколько раз увеличена.
    pub grow: f32,
    /// Каким боком повёрнута, в градусах.
    pub yaw: f32,
}

/// Картина показа: она растёт по частям, и место её меняется вместе с ней.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Guest {
    /// С какой части фигуры она начинается: раньше идут части собеседника, если он здесь.
    pub from: usize,
    /// Как она видна сейчас.
    pub view: View,
    /// Крупная надпись над ней: где середина её низа.
    pub big: Option<[f32; 2]>,
}

/// Часть, буквами которой стоит крупная надпись.
pub const BIG: u8 = 70;

/// Откуда зритель смотрит на фигуру: чем меньше, тем сильнее перспектива.
pub(crate) const EYE: f32 = 1700.0;

/// Собранное.
#[derive(Clone, Debug)]
pub enum Form {
    /// Материя убрана за нижний край экрана, видеть нечего.
    Away {
        /// Где она ждёт.
        at: [f32; 2],
    },
    /// Фигура по описанию.
    Figure {
        /// Описание.
        figure: Arc<Figure>,
        /// Её рост и ширина в собственных единицах.
        size: [f32; 2],
        /// Где стоят ноги.
        foot: [f32; 2],
        /// Во сколько раз увеличена.
        grow: f32,
        /// Сколько места она занимает на экране, пока движется.
        taken: Rect,
        /// Лист рядом с ней: слова собеседника.
        page: Option<Rect>,
        /// Растущая картина, если идёт показ.
        guest: Option<Guest>,
    },
    /// Волна голоса.
    Wave {
        /// Место волны.
        room: Rect,
    },
    /// Обхват настоящего окна.
    Rope {
        /// Где окно сейчас.
        window: Rect,
        /// Насколько крепко держит, от 0 до 1.
        grip: f32,
    },
    /// Чистое окно.
    Page {
        /// Место.
        window: Rect,
    },
}

/// Места всего собранного в одну секунду, в том виде, в каком их ждёт видеокарта.
#[derive(Clone, Copy, Debug)]
pub struct Setting {
    /// Места частей.
    pub places: [Place; MAX_PARTS],
    /// Середина перспективы, её глубина и масштаб точек.
    pub camera: [f32; 4],
    /// Середина и размер волны.
    pub wave: [f32; 4],
    /// Окно для обхвата.
    pub window: [f32; 4],
    /// Толщина обхвата, бег по кругу, хватка, скругление.
    pub rope: [f32; 4],
}

impl Default for Setting {
    fn default() -> Self {
        Self {
            places: [Place::HERE; MAX_PARTS],
            camera: [0.0, 0.0, EYE, 1.0],
            wave: [0.0, 0.0, 1.0, 1.0],
            window: [0.0, 0.0, 1.0, 1.0],
            rope: [1.0, 0.0, 0.0, 1.0],
        }
    }
}

/// Перевернуть y и поставить на экран.
fn stand([x, y]: [f32; 2], grow: f32) -> Place {
    Place::at([x, y, 0.0]).of(&Place::grow([grow, -grow, grow]))
}

impl Form {
    /// Фигура, которая в своих единицах `[рост, ширина]`, стоит ногами на `foot`.
    pub fn figure(figure: Arc<Figure>, size: [f32; 2], foot: [f32; 2], grow: f32) -> Self {
        let [h, w] = size.map(|side| side * grow);
        let taken = Rect {
            x: foot[0] - w / 2.0,
            y: foot[1] - h,
            w,
            h,
        };
        Self::Figure {
            figure,
            size,
            foot,
            grow,
            taken,
            page: None,
            guest: None,
        }
    }

    /// Место для показа `taken`: собирать на нём ещё нечего, картина вырастет сама и встанет как
    /// `view`.
    pub fn show(taken: Rect, view: View) -> Self {
        Self::Figure {
            figure: Arc::new(Picture::default().figure()),
            size: [taken.h, taken.w].map(|side| side / view.grow.max(0.01)),
            foot: view.foot,
            grow: view.grow,
            taken,
            page: None,
            guest: Some(Guest {
                view,
                ..Guest::default()
            }),
        }
    }

    /// Растущая картина, если идёт показ.
    pub fn guest(&self) -> Option<&Guest> {
        match self {
            Self::Figure { guest, .. } => guest.as_ref(),
            _ => None,
        }
    }

    /// Она же, чтобы подвинуть.
    pub(crate) fn guest_mut(&mut self) -> Option<&mut Guest> {
        match self {
            Self::Figure { guest, .. } => guest.as_mut(),
            _ => None,
        }
    }

    /// То же самое, но рядом с фигурой растёт картина: её части начинаются с номера `from`.
    #[must_use]
    pub(crate) fn with_guest(mut self, from: usize, view: View) -> Self {
        if let Self::Figure { guest, .. } = &mut self {
            guest.get_or_insert(Guest {
                from,
                view,
                big: None,
            });
        }
        self
    }

    /// То же самое, но с частями `drawn`: картина выросла или сдвинулась.
    #[must_use]
    pub fn redrawn(mut self, drawn: Arc<Figure>) -> Self {
        if let Self::Figure { figure, .. } = &mut self {
            *figure = drawn;
        }
        self
    }

    /// Главное место: откуда смотрит камера.
    fn view(&self) -> Option<View> {
        match self {
            Self::Figure {
                figure,
                foot,
                grow,
                guest,
                ..
            } => {
                let own = View {
                    foot: *foot,
                    grow: *grow,
                    yaw: figure.facing[0],
                };
                let alone = guest.filter(|guest| guest.from == 0);
                Some(alone.map_or(own, |guest| guest.view))
            }
            _ => None,
        }
    }

    /// Расставить всё так, как оно стоит в возрасте `age`.
    pub fn settle(&self, age: Age, senses: Senses, out: &mut Setting) {
        let camera = |[x, y]: [f32; 2], grow: f32| [x, y, EYE, grow];
        match self {
            Self::Away { at } => {
                out.places[0] = stand(*at, 1.0);
                out.camera = camera(*at, 1.0);
            }
            Self::Figure {
                figure,
                foot,
                grow,
                page,
                guest,
                ..
            } => {
                let [yaw, pitch] = figure.facing;
                let ground = |View { foot, grow, yaw }| {
                    stand(foot, grow)
                        .of(&Place::turn([pitch, 0.0, 0.0]))
                        .of(&Place::turn([0.0, yaw, 0.0]))
                };
                let own = ground(View {
                    foot: *foot,
                    grow: *grow,
                    yaw,
                });
                let beside = guest.map(|guest| (guest.from, ground(guest.view)));
                settle(figure, &own, beside, age, senses, &mut out.places);
                if let Some(window) = page {
                    out.places[usize::from(PAPER)] = stand(window.middle(), 1.0);
                }
                if let Some(at) = guest.and_then(|guest| guest.big) {
                    out.places[usize::from(BIG)] = stand(at, 1.0);
                }
                let view = self.view().unwrap_or_default();
                out.camera = camera(view.foot, view.grow);
            }
            Self::Wave { room } => {
                let [x, y] = room.middle();
                out.wave = [x, y, room.w, room.h];
                out.camera = camera([x, y], 1.0);
            }
            Self::Rope { window, grip } => {
                out.window = [window.x, window.y, window.w, window.h];
                let breath = 1.0 + 0.05 * (age.seen * 3.0).sin();
                out.rope = [window.foam() * breath, age.seen * 0.045, *grip, 14.0];
                out.camera = camera(window.middle(), 1.0);
            }
            Self::Page { window } => {
                out.places[usize::from(PAPER)] = stand(window.middle(), 1.0);
                out.camera = camera(window.middle(), 1.0);
            }
        }
    }

    /// Чистый лист, если он здесь есть: сам по себе или рядом с фигурой.
    pub fn sheet(&self) -> Option<Rect> {
        match self {
            Self::Page { window } => Some(*window),
            Self::Figure { page, .. } => *page,
            _ => None,
        }
    }

    /// То же самое, но лист стоит на месте `place`.
    #[must_use]
    pub fn with_sheet(mut self, place: Option<Rect>) -> Self {
        match (&mut self, place) {
            (Self::Figure { page, .. }, place) => *page = place,
            (Self::Page { window }, Some(place)) => *window = place,
            _ => {}
        }
        self
    }

    /// Середина: к ней и от неё течёт поток.
    pub fn middle(&self) -> [f32; 2] {
        match self {
            Self::Away { at } => *at,
            // Одни строки без картины: середина у листа.
            Self::Figure {
                figure,
                page: Some(window),
                ..
            } if figure.parts.is_empty() => window.middle(),
            Self::Figure { size, .. } => {
                let View { foot, grow, .. } = self.view().unwrap_or_default();
                [foot[0], foot[1] - size[0] * grow / 2.0]
            }
            Self::Wave { room } => room.middle(),
            Self::Rope { window, .. } | Self::Page { window } => window.middle(),
        }
    }

    /// Высота и половина большей стороны.
    pub fn extent(&self) -> (f32, f32) {
        match self {
            Self::Away { .. } => (30.0, 40.0),
            Self::Figure {
                figure,
                page: Some(window),
                ..
            } if figure.parts.is_empty() => (window.h, window.w.max(window.h) / 2.0),
            Self::Figure { size, .. } => {
                let grow = self.view().unwrap_or_default().grow;
                (size[0] * grow, size[0].max(size[1]) * grow * 0.55)
            }
            Self::Wave { room } => (room.h, room.w / 2.0),
            Self::Rope { window, .. } => (window.h + 30.0, window.w.max(window.h) * 0.56),
            Self::Page { window } => (window.h, window.w.max(window.h) / 2.0),
        }
    }

    /// Насколько сборка идёт снизу вверх, а не вдоль потока: фигура растёт с ног, волна течёт.
    pub fn rises(&self) -> f32 {
        match self {
            Self::Figure { .. } => 0.65,
            Self::Page { .. } => 0.25,
            Self::Rope { .. } => 1.0,
            Self::Away { .. } | Self::Wave { .. } => 0.0,
        }
    }

    /// Шевелится ли оно само. Если нет, новые кадры не нужны.
    pub fn lives(&self) -> bool {
        match self {
            Self::Away { .. } | Self::Page { .. } => false,
            Self::Figure { figure, .. } => moves_by_itself(figure),
            Self::Wave { .. } | Self::Rope { .. } => true,
        }
    }

    /// Сколько секунд после сборки фигура ещё занята делом: открывает дверь, ведёт лупу.
    pub fn busy_for(&self) -> f32 {
        match self {
            Self::Figure { figure, .. } => plays_until(figure),
            _ => 0.0,
        }
    }
}

/// Где на экране точка `dot` при расстановке `setting`.
pub fn seen_at(dot: &Dot, setting: &Setting) -> [f32; 2] {
    if dot.kind == Kind::Wave as u8 {
        let [x, y, w, _] = setting.wave;
        return [x + dot.pos[0] * w / 2.0, y - dot.pos[1].cos() * 10.0];
    }
    if dot.kind == Kind::Rope as u8 {
        let [x, y, w, h] = setting.window;
        let around = (dot.pos[0] + setting.rope[1]).rem_euclid(1.0) * 2.0 * (w + h);
        return if around < w {
            [x + around, y]
        } else if around < w + h {
            [x + w, y + around - w]
        } else if around < 2.0 * w + h {
            [x + 2.0 * w + h - around, y + h]
        } else {
            [x, y + 2.0 * (w + h) - around]
        };
    }
    let place = &setting.places[usize::from(dot.part).min(MAX_PARTS - 1)];
    let [x, y, z] = place.point(dot.pos);
    let [cx, cy, deep, _] = setting.camera;
    let near = deep / (deep - z);
    [cx + (x - cx) * near, cy + (y - cy) * near]
}

/// Всё место, которое фигура из точек `dots` займёт на экране, пока движется: лупа, например,
/// опускается ниже листков, на которых стоит.
pub fn sweep(form: &Form, dots: &[Dot]) -> Rect {
    /// Столько точек хватает, чтобы края разошлись с настоящими на несколько точек экрана.
    const PROBES: usize = 4000;
    const STEP: f32 = 0.1;
    let shown = |dot: &&Dot| dot.flags & flag::MUTE == 0;
    let every = (dots.iter().filter(shown).count() / PROBES).max(1);
    let probes: Vec<&Dot> = dots.iter().filter(shown).step_by(every).collect();
    let long = match form {
        Form::Figure { figure, .. } => shows_all_in(figure),
        _ => 0.0,
    };
    let mut setting = Setting::default();
    let (mut low, mut high) = ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]);
    for step in 0..=(long / STEP) as usize {
        let time = step as f32 * STEP;
        let age = Age {
            seen: time,
            whole: time,
        };
        form.settle(age, Senses::default(), &mut setting);
        for at in probes.iter().map(|dot| seen_at(dot, &setting)) {
            low = [low[0].min(at[0]), low[1].min(at[1])];
            high = [high[0].max(at[0]), high[1].max(at[1])];
        }
    }
    Rect {
        x: low[0],
        y: low[1],
        w: high[0] - low[0],
        h: high[1] - low[1],
    }
}

/// Точки, которые ждут за краем экрана: плотный невидимый комок.
pub fn waiting(total: usize) -> Vec<Dot> {
    let mut dice = Dice::new(1);
    (0..total)
        .map(|_| {
            let (sin, cos) = (dice.roll() * TAU).sin_cos();
            let far = dice.roll().sqrt() * 24.0;
            let pos: V3 = [far * cos, far * sin, dice.swing() * 12.0];
            Dot {
                pos,
                normal: [0, 0, 127],
                open: 127,
                ink: [222, 240, 232],
                gap: 24,
                mark: 24,
                flags: flag::MUTE,
                ..Dot::default()
            }
        })
        .collect()
}

/// Силуэт собранного на экране размером `screen`: прямоугольники, которые вместе закрывают видимые
/// точки. Нажатие между ними достаётся программе под материей.
pub fn silhouette(dots: &[Dot], setting: &Setting, screen: [f32; 2], cell: f32) -> Vec<Rect> {
    // Одинокая точка ещё не поверхность: ячейке нужно хотя бы несколько.
    const FEW: u16 = 3;
    let [columns, rows] = screen.map(|side| (side / cell).ceil().max(1.0) as usize);
    let mut cells = vec![0_u16; columns * rows];
    for dot in dots.iter().filter(|dot| dot.flags & flag::MUTE == 0) {
        let [x, y] = seen_at(dot, setting).map(|v| v / cell);
        // За краем экрана нажимать некому.
        if x >= 0.0 && y >= 0.0 && x < columns as f32 && y < rows as f32 {
            let count = &mut cells[y as usize * columns + x as usize];
            *count = count.saturating_add(1);
        }
    }
    let mut strips = Vec::new();
    for (row, line) in cells.chunks(columns).enumerate() {
        // Соседние ячейки одного ряда сливаются в полосу.
        let mut column = 0;
        for run in line.chunk_by(|a, b| (*a < FEW) == (*b < FEW)) {
            if run[0] >= FEW {
                strips.push(Rect {
                    x: column as f32 * cell,
                    y: row as f32 * cell,
                    w: run.len() as f32 * cell,
                    h: cell,
                });
            }
            column += run.len();
        }
    }
    strips
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silhouette_leaves_holes_open() {
        // Кольцо из точек: середина не принадлежит материи, нажатие проходит насквозь.
        let dots: Vec<Dot> = (0..4000)
            .map(|i| {
                let (sin, cos) = (i as f32 * 0.01).sin_cos();
                Dot {
                    pos: [cos * 100.0, sin * 100.0, 0.0],
                    ..Dot::default()
                }
            })
            .collect();
        let mut setting = Setting::default();
        setting.places[0] = stand([500.0, 400.0], 1.0);
        setting.camera = [500.0, 400.0, EYE, 1.0];
        let parts = silhouette(&dots, &setting, [580.0, 800.0], 12.0);
        let hit = |x: f32, y: f32| {
            parts
                .iter()
                .any(|r| (r.x..r.x + r.w).contains(&x) && (r.y..r.y + r.h).contains(&y))
        };
        assert!(hit(402.0, 400.0) && hit(500.0, 302.0));
        assert!(!hit(500.0, 400.0) && !hit(360.0, 400.0));
        // Правый край кольца за экраном: там нажимать некому.
        assert!(!hit(598.0, 400.0));
        assert!(parts.len() < 120, "{}", parts.len());
    }
}
