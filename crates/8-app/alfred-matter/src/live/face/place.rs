//! Где материя на экране: какой экран занять и как на него перейти.

use super::super::carry::Grasp;
use super::super::cast::Room;
use super::super::line::Wish;
use super::{Face, Job, LiveOptions};
use crate::form::Rect;
use crate::layer::ShowError;
use crate::sys::{Screen, screen_in_use, screen_under, screens};

impl Face<'_> {
    /// Встать на экран, где сейчас работают. Перебираться туда посреди показа можно только ради
    /// нового дела: прежнее с экрана исчезает сразу.
    pub(super) fn settle_in(&mut self) -> Result<(), ShowError> {
        if let Some(there) = self.lands.take() {
            // Слой ещё накрывает всю дорогу окна, а точки уже там, где оно встало. Это не всегда
            // тот экран, куда его везли: окно может и не поддаться.
            let under = |hug: &Grasp| screen_under(&screens(), hug.seen()).copied();
            self.go_over(self.hug.as_ref().and_then(under).unwrap_or(there))?;
        } else if let Ok(there) = place_for(self.options)
            && there != self.layer.screen
        {
            // Пока Windows переключает экраны, их может не быть ни одного: это не повод уходить.
            self.begin_anew(there)?;
        }
        if self.layer.stage.is_empty() {
            self.layer.rewind();
            self.layer.ask_soon();
        }
        Ok(())
    }

    /// Закрытое окно сжалось в точку, и на экране уже пусто. Тянуться точкам оттуда незачем: дальше
    /// они придут, как всегда, из-за края.
    pub(super) fn forget_bare(&mut self) -> Result<(), ShowError> {
        if self.show.is_bare(self.layer.now) {
            self.begin_anew(self.layer.screen)?;
        }
        Ok(())
    }

    pub(super) fn begin_anew(&mut self, screen: Screen) -> Result<(), ShowError> {
        self.layer.start_over(screen)?;
        self.drop_show();
        self.shown = Wish::Rest;
        self.written = None;
        if !matches!(self.job, Job::Nothing) {
            self.job = Job::Useless;
        }
        Ok(())
    }

    /// Накрыть слоем всю дорогу окна с места `from` на место `to`. То, что уже на экране, на нём и
    /// остаётся. `false`: столько экранов видеокарта разом не держит.
    pub(super) fn cover(&mut self, from: [i32; 4], to: [i32; 4]) -> Result<bool, ShowError> {
        if self.options.window.is_some() {
            return Ok(true);
        }
        let all = screens();
        let (Some(old), Some(new)) = (screen_under(&all, from), screen_under(&all, to)) else {
            return Ok(false);
        };
        let is_empty = self.layer.stage.is_empty();
        let now = self.layer.screen;
        let parts = if is_empty { &[*old][..] } else { &[*old, now] };
        let Some(whole) = Screen::spanning(parts, new) else {
            return Ok(false);
        };
        if is_empty {
            self.begin_anew(whole)?;
            // Точки придут из-под того экрана, на котором окно стоит.
            let rect = |edges: [i32; 4]| whole.rect(edges.map(|edge| edge as f32));
            let (from, below) = (rect(from), rect(old.edges()));
            let at = [from.middle()[0], below.y + below.h + 70.0];
            self.layer.stage.wait_at(at);
            self.layer.ask_soon();
        } else if whole != now {
            self.go_over(whole)?;
        }
        self.lands = Some(*new);
        Ok(true)
    }

    fn go_over(&mut self, screen: Screen) -> Result<(), ShowError> {
        self.show.hush();
        self.layer.move_to(screen)
    }

    pub(super) fn room(&self) -> Room {
        let screen = &self.layer.screen;
        let [w, h] = screen.units();
        let whole = Rect {
            x: 0.0,
            y: 0.0,
            w,
            h,
        };
        let clear = self.options.window.is_none();
        Room {
            free: if clear { screen.free() } else { whole },
            scale: screen.scale,
        }
    }
}

/// Экран для показа: названный, а иначе тот, где окно, с которым сейчас работают.
pub(super) fn place_for(options: &LiveOptions) -> Result<Screen, ShowError> {
    let all = screens();
    let number = options
        .screen
        .or_else(|| screen_in_use(&all))
        .unwrap_or_default();
    let mut screen = *all.get(number).ok_or(ShowError::NoScreen(number))?;
    if let Some(size) = options.window {
        screen.size = size;
    }
    Ok(screen)
}
