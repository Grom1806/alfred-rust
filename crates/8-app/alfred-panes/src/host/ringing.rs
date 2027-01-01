//! Звонок в комнате: карточка будильника и таймер своего окна. Сам звук играет Альфред, окна только
//! говорят ему, что хозяин отозвался.

use super::room::{Room, Shown, tell};
use crate::line::{Say, Which};

/// Звенит ли таймер этого окна.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Rings {
    #[default]
    No,
    Yes,
    /// Звенит, а хозяин нажал в этом окне. Сказать об этом рано: до кадра нажатие ещё не досталось
    /// кнопке, а погашенный таймер ставит на место «Стоп» уже «Пустить».
    Pressed,
}

impl Shown {
    /// Сказать Альфреду всё, что накопилось в окне.
    pub(super) fn speak(&mut self) {
        for say in self.body.says() {
            self.pass(&say);
        }
    }

    /// Сказать Альфреду одно.
    pub(super) fn pass(&mut self, say: &Say) {
        match say {
            Say::Rang(_) => self.rings = Rings::Yes,
            Say::Heard => self.rings = Rings::No,
            _ => {}
        }
        tell(say);
    }

    /// В окне нажали. Пока звенит его таймер, этого довольно, куда бы ни пришлось нажатие.
    pub(super) fn pressed(&mut self) {
        if self.rings == Rings::Yes {
            self.rings = Rings::Pressed;
        }
    }

    /// Кадр нарисован, и нажатие досталось тому, на что нажали.
    pub(super) fn drawn(&mut self) {
        if self.rings == Rings::Pressed {
            // Нажали «Стоп», и окно говорит об этом само.
            self.speak();
        }
        if self.rings == Rings::Pressed {
            self.hush();
            tell(&Say::Heard);
        }
    }

    /// Окно уходит, а таймер в нём ещё звенит: значит, его закрыл хозяин, рукой или словами.
    pub(super) fn left(&mut self) {
        if self.rings != Rings::No {
            self.pass(&Say::Heard);
        }
    }

    /// Звонок погашен или отзвенел.
    fn hush(&mut self) {
        self.rings = Rings::No;
        self.body.hushed();
        self.pane.stale();
    }
}

impl Room {
    /// Вышло время в своём окне: вместо карточки вперёд выходит само окно. `false`: его уже закрыли,
    /// и карточка нужна.
    pub(super) fn rise(&mut self, missed: bool) -> bool {
        let mut is_here = false;
        for shown in self.shown.iter_mut().filter(|s| s.rings != Rings::No) {
            is_here = true;
            if missed {
                shown.hush();
            } else {
                shown.pane.window.lift();
                shown.pane.stale();
            }
        }
        if is_here {
            tell(&Say::Opened(Which::Ring));
            tell(&Say::Closed(Which::Ring));
        }
        is_here
    }

    /// Звонок погашен: таймеры своих окон успокаиваются.
    pub(super) fn hush(&mut self) {
        let rings = |shown: &&mut Shown| shown.rings != Rings::No;
        self.shown.iter_mut().filter(rings).for_each(Shown::hush);
    }
}
