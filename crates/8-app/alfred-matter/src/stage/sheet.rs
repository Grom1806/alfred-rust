//! Чистый лист: как он смыкается из капель, растёт под новые слова и расходится.

use crate::flow::{LONG_AGO, Manner};
use crate::form::Rect;
use crate::math::lerp;

/// Чистый лист, который смыкается из капель или расходится на них.
#[derive(Clone, Copy, Debug)]
pub struct Sheet {
    /// Место.
    pub window: Rect,
    /// Начало, разброс, полёт, рост капли.
    pub clock: [f32; 4],
    /// Расходится.
    pub leaving: bool,
    /// Лист уже стоял, ждут своих точек только новые слова.
    pub written: bool,
    /// Когда станет сплошным.
    pub(super) whole_at: f32,
    /// Растёт под новые слова: с какого места, до какого и с какой секунды.
    pub(super) grows: Option<(Rect, Rect, f32)>,
    /// Во сколько раз увеличить его точки: на экране другого масштаба они посчитаны в прежнем.
    pub(super) dots: f32,
}

impl Sheet {
    /// Новый лист: капли пойдут вслед за точками.
    pub(super) fn closing(window: Rect, time: f32, manner: &Manner) -> Self {
        let flight = manner.flight * 1.02;
        Self {
            window,
            clock: [time, manner.spread, flight, manner.drop],
            leaving: false,
            written: false,
            whole_at: time + manner.spread + flight + manner.drop * 1.5,
            grows: None,
            dots: 1.0,
        }
    }

    /// Тот же лист `stood`, который дорастает до `window` под новые слова.
    pub(super) fn rewritten(stood: Option<Self>, window: Rect, time: f32, manner: &Manner) -> Self {
        Self {
            window: stood.map_or(window, |sheet| sheet.window),
            clock: [
                time - LONG_AGO,
                LONG_AGO + manner.spread,
                manner.flight,
                manner.drop,
            ],
            leaving: false,
            written: true,
            whole_at: time + manner.whole(),
            grows: stood.map(|sheet| (sheet.window, window, time)),
            dots: 1.0,
        }
    }

    /// Отъехать на место `window` того же размера: слова на нём прежние.
    pub(super) fn slide(&mut self, window: Rect, time: f32) {
        self.grows = Some((self.window, window, time));
    }

    /// Он же, когда уходит.
    pub(super) fn opening(self, time: f32, manner: &Manner) -> Self {
        Self {
            clock: [time, manner.spread, manner.flight, 0.30],
            leaving: true,
            written: false,
            grows: None,
            ..self
        }
    }

    /// Сомкнулся ли он хотя бы почти. Лист, который не успел, уже и не сомкнётся: сплошным он только
    /// мелькнул бы.
    pub(super) fn has_closed(&self, time: f32) -> bool {
        self.written || time > self.whole_at - self.clock[3]
    }

    /// Рост, до которого он дорастает.
    pub fn full_height(&self) -> f32 {
        self.grows.map_or(self.window.h, |(_, to, _)| to.h)
    }

    /// Дорасти ещё немного. Ответ: где теперь стоят буквы, если лист сдвинулся; они едут вместе с
    /// его верхним краем.
    pub(super) fn stretch(&mut self, time: f32) -> Option<Rect> {
        const TAKES: f32 = 0.35;
        let (from, to, since) = self.grows?;
        let part = ((time - since) / TAKES).min(1.0);
        let part = part * part * (3.0 - 2.0 * part);
        self.window = Rect {
            x: lerp(from.x, to.x, part),
            y: lerp(from.y, to.y, part),
            w: lerp(from.w, to.w, part),
            h: lerp(from.h, to.h, part),
        };
        if part >= 1.0 {
            self.window = to;
            self.grows = None;
        }
        let Rect { x, y, .. } = self.window;
        Some(Rect { x, y, ..to })
    }
}
