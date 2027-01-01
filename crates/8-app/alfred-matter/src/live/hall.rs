//! Место показа на экране: где картина, где лист при ней и где субтитры.

use super::cast::Room;
use crate::form::{Rect, View};
use crate::sketch::Reach;

/// Где идёт показ.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    /// Объяснение: посередине внизу, перед глазами.
    Centre,
    /// Дело: справа внизу, в стороне от окна, с которым Альфред работает.
    Corner,
    /// Мысль собеседника: справа от того, кто занимает это место.
    Beside(Rect),
}

/// Рабочая часть экрана и место показа на ней.
#[derive(Clone, Copy, Debug)]
pub struct Hall {
    /// Экран без панели задач, в единицах Windows.
    pub free: Rect,
    /// Масштаб экрана: буквы стоят точно по его точкам, иначе они станут мыльными.
    pub scale: f32,
    /// Где на нём показ.
    pub place: Place,
}

/// Столько места внизу держится для субтитров обычной величины.
const SPEECH: f32 = 112.0;
/// Ближе к краю экрана ничего не стоит.
const EDGE: f32 = 36.0;
/// Сцена дела стоит дальше от края: подпись к вещи выступает за её место на 40, и край экрана её
/// резал.
const ASIDE: f32 = 52.0;
/// Между картиной и листом.
const GAP: f32 = 26.0;
/// Крупнее настоящей величины картина не бывает: точек на неё не хватит.
const LARGEST: f32 = 2.4;

/// Место, которое картина занимает с самого начала, даже если в ней пока одна чашка: иначе с каждой
/// новой вещью она бы прыгала.
const WIDE: [f32; 4] = [-158.0, 0.0, 158.0, 292.0];

impl Hall {
    /// Во сколько раз буквы показа крупнее обычных: на высоком экране крупнее и сама картина.
    pub fn zoom(&self) -> f32 {
        let Self { free, scale, .. } = *self;
        Room { free, scale }.zoom()
    }

    /// Это дело в углу: его сцена маленькая, короткая и речь не ждёт.
    pub fn is_aside(&self) -> bool {
        self.place == Place::Corner
    }

    /// Высота места для субтитров.
    fn below(&self) -> f32 {
        SPEECH * self.zoom()
    }

    /// Всё место показа вместе с листом, без субтитров.
    fn whole(&self) -> Rect {
        let Rect { x, y, w, h } = self.free;
        let below = self.below();
        match self.place {
            Place::Centre => {
                let high = (h * 0.54).max(240.0).min(h - below - EDGE);
                let wide = (w * 0.9).min(high * 2.3);
                Rect {
                    x: x + (w - wide) / 2.0,
                    y: y + h - below - high,
                    w: wide,
                    h: high,
                }
            }
            Place::Corner => {
                let high = (h * 0.38).clamp(180.0, 520.0);
                let wide = (w * 0.5).min(high * 1.5);
                Rect {
                    x: x + w - ASIDE - wide,
                    y: y + h - below - high,
                    w: wide,
                    h: high,
                }
            }
            Place::Beside(taken) => {
                let from = taken.x + taken.w + GAP;
                let high = (h * 0.5).max(240.0).min(h - below - EDGE);
                Rect {
                    x: from,
                    y: y + h - below - high,
                    w: (x + w - EDGE - from).min(high * 1.5),
                    h: high,
                }
            }
        }
    }

    /// Место картины: справа от неё лист шириной `sheet`, если он есть, а сверху `low` единиц
    /// занимает крупная надпись.
    pub fn picture(&self, sheet: Option<f32>, low: f32) -> Rect {
        let Rect { x, y, w, h } = self.whole();
        // Лист при собеседнике ложится с другой стороны от него.
        let beside = match self.place {
            Place::Beside(_) => 0.0,
            _ => sheet.map_or(0.0, |wide| wide + GAP),
        };
        Rect {
            x,
            y: y + low,
            w: (w - beside).max(120.0),
            h: (h - low).max(120.0),
        }
    }

    /// Ширина листа. С картиной и без неё она одна: когда картина приходит, лист только отъезжает.
    pub fn sheet_width(&self) -> f32 {
        (self.free.w * 0.4).min(460.0 * self.zoom())
    }

    /// Выше этого лист не бывает: прочитанные строки уходят.
    pub fn sheet_height(&self) -> f32 {
        self.whole().h.max(self.free.h * 0.66)
    }

    /// Место листа размером `size`; `beside`: рядом с картиной, а не посередине.
    pub fn sheet(&self, [wide, high]: [f32; 2], beside: bool) -> Rect {
        let Rect { x, y, w, h } = self.whole();
        let right = match self.place {
            Place::Beside(taken) => taken.x - GAP - wide,
            _ if beside => x + w - wide,
            _ => x + (w - wide) / 2.0,
        };
        // Небольшой лист стоит чуть выше середины, большой растёт вверх.
        let down = y + (h - high) * if high < h { 0.42 } else { 1.0 };
        let snap = |v: f32| (v * self.scale).round() / self.scale;
        Rect {
            x: snap(right.max(self.free.x + 12.0)),
            y: snap(down.max(self.free.y + 12.0)),
            w: wide,
            h: high,
        }
    }

    /// Место волны голоса, пока показывать нечего: над субтитрами.
    pub fn voice(&self) -> Rect {
        let Rect { x, y, w, h } = self.free;
        let size = [(w * 0.92).min(700.0), (h * 0.17).clamp(80.0, 140.0)];
        Rect {
            x: x + (w - size[0]) / 2.0,
            y: y + h - self.below() - size[1],
            w: size[0],
            h: size[1],
        }
    }

    /// Середина субтитров. У дела они под его сценой, а не посередине экрана: смотреть нужно в одно
    /// место.
    pub fn speech(&self) -> [f32; 2] {
        let Rect { x, y, w, h } = self.free;
        let across = match self.place {
            Place::Corner => {
                let whole = self.whole();
                whole.x + whole.w / 2.0
            }
            _ => x + w / 2.0,
        };
        [across, y + h - self.below() / 2.0]
    }

    /// Сколько знаков помещается в одной строке субтитров.
    pub fn line(&self) -> usize {
        match self.place {
            Place::Corner => 44,
            _ => 72,
        }
    }

    /// Середина низа крупной надписи высотой `high`.
    pub fn big(&self, room: Rect, high: f32) -> [f32; 2] {
        [room.x + room.w / 2.0, self.whole().y + high]
    }

    /// Поставить картину с углами `reach` в `room`. `end`: больше ничего не придёт, и она занимает
    /// всё место.
    pub fn fit(&self, room: Rect, reach: Option<Reach>, margins: Margins, end: bool) -> View {
        let [mut x0, mut y0, mut x1, mut y1] = WIDE;
        if let Some(Reach { low, high }) = reach {
            if end {
                [x0, y0, x1, y1] = [low[0], low[1], high[0], high[1]];
                let side = (x1 - x0) * 0.04 + margins.side;
                [x0, x1] = [x0 - side, x1 + side];
                [y0, y1] = [y0 - margins.under, y1 + margins.over];
            } else {
                [x0, x1] = [x0.min(low[0]), x1.max(high[0])];
                [y0, y1] = [y0.min(low[1]), y1.max(high[1])];
            }
        }
        let (wide, high) = ((x1 - x0).max(60.0), (y1 - y0).max(60.0));
        let grow = (room.w / wide).min(room.h / high).min(LARGEST);
        // Невысокая картина стоит чуть выше низа, а не лежит на субтитрах.
        let spare = room.h - high * grow;
        View {
            foot: [
                room.x + room.w / 2.0 - f32::midpoint(x0, x1) * grow,
                room.y + room.h - spare * 0.4 + y0 * grow,
            ],
            grow,
            yaw: 0.0,
        }
    }
}

/// Сколько места вокруг картины нужно подписям, в её единицах.
#[derive(Clone, Copy, Debug, Default)]
pub struct Margins {
    /// Слева и справа.
    pub side: f32,
    /// Сверху.
    pub over: f32,
    /// Снизу.
    pub under: f32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_a_sheet_and_words_never_overlap() {
        for [w, h] in [
            [2560.0, 1392.0],
            [1920.0, 1032.0],
            [1280.0, 680.0],
            [960.0, 600.0],
        ] {
            let (x, y) = (0.0, 0.0);
            let hall = Hall {
                free: Rect { x, y, w, h },
                scale: 1.0,
                place: Place::Centre,
            };
            let wide = hall.sheet_width();
            let room = hall.picture(Some(wide), 0.0);
            let sheet = hall.sheet([wide, room.h * 0.8], true);
            assert!(room.w > 200.0 && room.x + room.w <= sheet.x, "{w}x{h}");
            assert!(sheet.x + sheet.w <= w && sheet.y >= 0.0, "{w}x{h}");
            assert!(room.y + room.h < hall.speech()[1] - 30.0, "{w}x{h}");
            // Картина целиком в своём месте, и пока она растёт, и когда выросла.
            for end in [false, true] {
                let reach = Reach {
                    low: [-150.0, -10.0],
                    high: [150.0, 240.0],
                };
                let view = hall.fit(room, Some(reach), Margins::default(), end);
                let left = view.foot[0] + reach.low[0] * view.grow;
                let top = view.foot[1] - reach.high[1] * view.grow;
                assert!(left >= room.x - 1.0 && top >= room.y - 1.0, "{w}x{h}");
            }
            // Дело в углу: подпись выступает за место картины на 40, и край экрана её не режет.
            let place = Place::Corner;
            let corner = Hall { place, ..hall };
            let room = corner.picture(None, 0.0);
            assert!(room.x + room.w + 40.0 < w && room.y > 0.0, "{w}x{h}");
            assert!(room.y + room.h < corner.speech()[1] - 30.0, "{w}x{h}");
        }
    }
}
