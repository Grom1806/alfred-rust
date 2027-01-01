//! Переход по вкладкам и закрытие открытой, когда полосы не видно (полный экран, браузер о себе не рассказывает):
//! клавишами браузера, а где мы, говорит заголовок окна.

use std::time::Duration;

use alfred_desktop::{Desktop, DesktopError};
use alfred_domain::{ActionOutcome, FailReason, TabPlace};

use super::{CHANGED, LAST, NO_STRIP, Strip, TYPED, told};
use crate::hands::cancelled_after;
use crate::open_app::fail;
use crate::screen::page::page_title;
use crate::tab_close::{WHOLE, fit};
use crate::{CancelToken, Clock, IntentLog};

/// Соседние по месту вкладки. `ctrl+tab` здесь не годится: в части браузеров он ходит по недавним и
/// качается между двумя.
const RIGHT: &str = "ctrl+pagedown";
const LEFT: &str = "ctrl+pageup";
/// Последняя вкладка, сколько бы их ни было.
const END: &str = "ctrl+9";
/// Закрыть открытую вкладку: одинаково во всех браузерах.
const CLOSE: &str = "ctrl+w";
/// Дальше этого места своих клавиш у вкладок нет.
const NUMBERED: usize = 8;
/// Больше вкладок не перебираем.
const MAX_STEPS: usize = 60;
/// Столько шагов без нового заголовка с самого начала: вкладка в окне, похоже, одна.
const SAME: usize = 3;
/// Столько ждём новый заголовок. Не сменился: у соседней вкладки он такой же.
const TITLE_WAIT: Duration = Duration::from_millis(400);

impl<D: Desktop, C: Clock, L: IntentLog> Strip<'_, D, C, L> {
    fn title(&self) -> Result<Box<str>, DesktopError> {
        let title = self.ex.desktop.window_title(self.window)?;
        title.ok_or(DesktopError::WindowGone)
    }

    /// Нажать и вернуть заголовок после этого.
    fn press(&self, chord: &str) -> Result<Box<str>, DesktopError> {
        let before = self.title()?;
        self.hands.send_sequence(self.window, chord)?;
        let until = self.ex.clock.now().saturating_add(TITLE_WAIT);
        loop {
            let now = self.title()?;
            if now != before || self.ex.clock.now() >= until {
                return Ok(now);
            }
            self.ex.clock.sleep(self.ex.cfg.poll_every);
        }
    }

    /// Перейти на вкладку по её месту.
    pub(super) fn step_to(&self, place: TabPlace) -> ActionOutcome {
        let chord = match place {
            TabPlace::At(n) if (1..=NUMBERED).contains(&n) => format!("ctrl+{n}"),
            TabPlace::At(_) => return told(NO_STRIP.to_owned()),
            TabPlace::Last => END.to_owned(),
            TabPlace::Next => RIGHT.to_owned(),
            TabPlace::Previous => LEFT.to_owned(),
        };
        if !self.hands.can_send_sequence(&chord) {
            return told(NO_STRIP.to_owned());
        }
        match self.title().and_then(|was| Ok((was, self.press(&chord)?))) {
            Ok((was, now)) if was != now => self.ok(),
            // Та же вкладка или соседняя с тем же заголовком: отсюда не видно.
            Ok(_) => ActionOutcome::Unknown,
            Err(e) => fail(&e),
        }
    }

    /// Закрыть открытую вкладку. Кнопок не видно, поэтому клавишами, а закрылась ли она, говорит заголовок.
    pub(super) fn close_unseen(&self, owner: bool) -> ActionOutcome {
        let keys = [RIGHT, LEFT, CLOSE];
        if !keys.iter().all(|k| self.hands.can_send_sequence(k)) {
            return told(NO_STRIP.to_owned());
        }
        self.try_close(owner).unwrap_or_else(|e| fail(&e))
    }

    fn try_close(&self, owner: bool) -> Result<ActionOutcome, DesktopError> {
        // С последней вкладкой закроется окно. Последняя ли она, видно по соседней: сходить и вернуться.
        let was = self.title()?;
        let last = self.press(RIGHT)? == was;
        // И без нового заголовка шаг мог быть: у соседней он бывает такой же.
        if self.press(LEFT)? != was {
            return Ok(told(CHANGED.to_owned()));
        }
        if last && !owner {
            return Ok(told(LAST.to_owned()));
        }
        if last && self.half_written() {
            return Ok(told(TYPED.to_owned()));
        }
        self.hands.send_sequence(self.window, CLOSE)?;
        let until = self.deadline();
        loop {
            match self.title() {
                Ok(now) if now == was => {}
                // Окна нет: вкладка была последней.
                Ok(_) | Err(DesktopError::WindowGone) => break,
                Err(e) => return Err(e),
            }
            // Спрашивает «покинуть страницу?» или у соседней такой же заголовок: отсюда не видно.
            if self.ex.clock.now() >= until {
                return Ok(ActionOutcome::Unknown);
            }
            self.ex.clock.sleep(self.ex.cfg.poll_every);
        }
        if !last {
            self.closed(1);
        }
        Ok(self.ok())
    }

    /// Обойти вкладки окна по кругу и остаться на той, что подходит к словам просьбы. Не нашлась:
    /// вернуться на прежнюю. Мозгу нужна единственная наверняка, поэтому для него круг полный.
    pub(super) fn walk_to(&self, query: &str, owner: bool, cancel: &CancelToken) -> ActionOutcome {
        if ![RIGHT, LEFT]
            .iter()
            .all(|k| self.hands.can_send_sequence(k))
        {
            return told(NO_STRIP.to_owned());
        }
        self.walk(query, owner, cancel).unwrap_or_else(|e| fail(&e))
    }

    fn walk(
        &self,
        query: &str,
        owner: bool,
        cancel: &CancelToken,
    ) -> Result<ActionOutcome, DesktopError> {
        let start = self.title()?;
        let rate = |title: &str| fit(page_title(title), query);
        let mut fits = vec![rate(&start)];
        let mut last = start.clone();
        let (mut whole, mut same) = (false, 0);
        while fits.len() < MAX_STEPS {
            if cancel.is_cancelled() {
                self.back(fits.len() - 1)?;
                return Ok(cancelled_after());
            }
            let title = self.press(RIGHT)?;
            same = if title == last { same + 1 } else { 0 };
            // Вкладка в окне одна: заголовок не меняется вовсе. Одинаковых в начале могло быть и много,
            // поэтому шаги отыгрываются. Одинаковые посреди круга («Новая вкладка») его не кончают.
            let alone = same == SAME && fits.len() == SAME;
            if alone {
                self.back(SAME)?;
                fits.truncate(1);
            }
            if alone || title == start && same == 0 {
                whole = true;
                break;
            }
            let fit = rate(&title);
            last = title;
            fits.push(fit);
            if owner && fit >= WHOLE {
                return Ok(self.ok());
            }
        }
        // Стоим на первой, если круг замкнулся, иначе на последней из пройденных.
        let here = if whole { 0 } else { fits.len() - 1 };
        let top = fits.iter().copied().max().unwrap_or_default();
        let hits = fits.iter().filter(|f| **f == top).count();
        let refused = match (top, hits) {
            (0, _) => Some(ActionOutcome::Failed(FailReason::NotFound)),
            _ if owner => None,
            // Круг не замкнулся: такая же могла быть дальше.
            (..WHOLE, _) => Some(ActionOutcome::Failed(FailReason::NotFound)),
            _ if !whole => Some(ActionOutcome::Unknown),
            (_, 1) => None,
            (_, candidates) => Some(ActionOutcome::Ambiguous { candidates }),
        };
        if let Some(refused) = refused {
            self.back(here)?;
            return Ok(refused);
        }
        let goal = fits.iter().position(|f| *f == top).unwrap_or_default();
        if here == 0 {
            for _ in 0..goal {
                self.press(RIGHT)?;
            }
        } else {
            self.back(here - goal)?;
        }
        // Пока шли, вкладки могли сдвинуться.
        Ok(if rate(&self.title()?) == top {
            self.ok()
        } else {
            ActionOutcome::Unknown
        })
    }

    fn back(&self, steps: usize) -> Result<(), DesktopError> {
        for _ in 0..steps {
            self.press(LEFT)?;
        }
        Ok(())
    }
}
