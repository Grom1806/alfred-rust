//! Взгляд на всё дело, начатый раньше вопроса: пока мозг смотрит на экран и пишет «готово»,
//! проверяющий уже судит о том же окне. Ответ годится, только если спросили ровно о том же, а окно
//! с тех пор стоит: иначе он пропадает, и окно снимают заново.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

use alfred_desktop::WindowFrame;
use alfred_domain::WindowRef;
use alfred_turn::{CancelToken, Looked};

/// Как часто проверять «стоп», пока ответа нет.
const TICK: Duration = Duration::from_millis(50);
/// Кадров на то, чтобы окно замерло; не замерло, значит, дело ещё идёт.
const GLANCES: u32 = 6;

/// О чём взгляд: окно, просьба и сделанные шаги.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Question {
    pub(super) window: WindowRef,
    pub(super) task: String,
    pub(super) steps: String,
}

impl Question {
    pub(super) fn new(window: WindowRef, task: &str, steps: &str) -> Self {
        Self {
            window,
            task: task.to_owned(),
            steps: steps.to_owned(),
        }
    }
}

/// Идущий взгляд. Отпущенный кончается сам.
pub(super) struct Ahead {
    about: Question,
    /// Кадр, по которому судят: приходит раньше ответа.
    frame: Receiver<WindowFrame>,
    answer: Receiver<Looked>,
    stop: CancelToken,
}

impl Ahead {
    /// Начать в своём потоке. `look` снимает окно, отдаёт кадр и спрашивает о нём; `None`: взгляд
    /// не вышел.
    pub(super) fn start(
        about: Question,
        look: impl FnOnce(&Question, &Sender<WindowFrame>, &CancelToken) -> Option<Looked>
        + Send
        + 'static,
    ) -> Option<Self> {
        let (frames, frame) = mpsc::channel();
        let (answers, answer) = mpsc::channel();
        let stop = CancelToken::new();
        let (theirs, asked) = (stop.clone(), about.clone());
        std::thread::Builder::new()
            .name("look-ahead".into())
            .spawn(move || {
                if let Some(looked) = look(&asked, &frames, &theirs) {
                    let _ = answers.send(looked);
                }
            })
            .ok()?;
        Some(Self {
            about,
            frame,
            answer,
            stop,
        })
    }

    pub(super) fn is_about(&self, asked: &Question) -> bool {
        self.about == *asked
    }

    /// Ответ, если спросили о том же и кадр `now` не отличается от того, по которому судили.
    pub(super) fn answer(
        self,
        asked: &Question,
        now: impl FnOnce() -> Option<WindowFrame>,
        cancel: &CancelToken,
    ) -> Option<Looked> {
        // Мозг успел раньше, чем окно замерло: тогда снимок сейчас не хуже.
        let before = self
            .is_about(asked)
            .then(|| self.frame.try_recv().ok())
            .flatten()?;
        if !now()?.is_still(&before) {
            return None;
        }
        loop {
            match self.answer.recv_timeout(TICK) {
                Ok(looked) => return Some(looked),
                Err(RecvTimeoutError::Timeout) if !cancel.is_cancelled() => {}
                Err(_) => return None,
            }
        }
    }
}

impl Drop for Ahead {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

/// Кадр замершего окна: два подряд через `pause` без перемен.
pub(super) fn settled(
    pause: Duration,
    mut shoot: impl FnMut() -> Option<WindowFrame>,
    stop: &CancelToken,
) -> Option<WindowFrame> {
    let mut before: Option<WindowFrame> = None;
    for _ in 0..GLANCES {
        std::thread::sleep(pause);
        if stop.is_cancelled() {
            return None;
        }
        let frame = shoot()?;
        if before.is_some_and(|b| frame.is_still(&b)) {
            return Some(frame);
        }
        before = Some(frame);
    }
    None
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use alfred_desktop::UiRect;

    use super::*;

    /// Окно 40x1, закрашенное до `dark`.
    fn frame(dark: usize) -> WindowFrame {
        let mut bgrx = vec![255; 40 * 4];
        bgrx[..dark * 4].fill(0);
        WindowFrame {
            rect: UiRect {
                left: 0,
                top: 0,
                right: 40,
                bottom: 1,
            },
            width: 40,
            bgrx,
        }
    }

    fn asked(steps: &str) -> Question {
        Question::new(WindowRef::NONE, "напиши раз", steps)
    }

    /// Ответ взгляда, который снял окно закрашенным до 20 и думал `time` мс.
    fn answered(time: u64, steps: &str, now: usize, cancel: &CancelToken) -> Option<Looked> {
        let ahead = Ahead::start(asked("type раз"), move |_, frames, _| {
            frames.send(frame(20)).ok()?;
            std::thread::sleep(Duration::from_millis(time));
            Some(Looked::Ok)
        })?;
        std::thread::sleep(Duration::from_millis(30));
        ahead.answer(&asked(steps), || Some(frame(now)), cancel)
    }

    #[test]
    fn an_early_answer_counts_only_for_the_same_question_and_the_same_window() {
        let go = CancelToken::new();
        assert_eq!(answered(0, "type раз", 20, &go), Some(Looked::Ok));
        // Мозг кончил раньше: ответа дожидаются. Мигнул только курсор.
        assert_eq!(answered(120, "type раз", 21, &go), Some(Looked::Ok));
        assert_eq!(answered(0, "type раз\npress Далее", 20, &go), None);
        assert_eq!(answered(0, "type раз", 35, &go), None);
        let stop = CancelToken::new();
        stop.cancel();
        let began = Instant::now();
        assert_eq!(answered(5_000, "type раз", 20, &stop), None);
        assert!(began.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn a_dropped_look_is_told_to_stop_and_a_moving_window_is_not_shown() {
        let (told, heard) = mpsc::channel();
        let ahead = Ahead::start(asked("type раз"), move |_, _, stop| {
            while !stop.is_cancelled() {
                std::thread::sleep(Duration::from_millis(5));
            }
            told.send(()).ok()?;
            None
        });
        drop(ahead);
        assert!(heard.recv_timeout(Duration::from_secs(5)).is_ok());

        let go = CancelToken::new();
        let film = |still_from: usize| {
            let mut n = 0;
            let shoot = move || {
                n += 1;
                Some(frame(if n < still_from { 10 * (n % 3) } else { 40 }))
            };
            settled(Duration::from_millis(1), shoot, &go)
        };
        assert!(film(3).is_some_and(|f| f == frame(40)));
        assert!(film(100).is_none());
    }
}
