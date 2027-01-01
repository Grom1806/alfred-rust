//! Процесса с окнами больше нет: ушёл сам, упал или завис. Что было на экране, просят у нового, а упал
//! трижды подряд, больше не поднимают.

use std::mem;
use std::sync::Arc;
use std::time::Instant;

use super::super::line::{self, Pane};
use super::{
    Again, Ask, Asked, End, FORGOTTEN, Line, MAX_FALLS, NO_WINDOWS, NOT_OPENED, PAUSE, Room, Sight,
};

impl Room {
    /// Процесс кончился. Всё, что он успел сказать, уже разобрано.
    pub(in super::super) fn over(&mut self, end: End, now: Instant) {
        let mut asked = mem::take(&mut self.asked);
        let is_useful = mem::take(&mut self.useful);
        match end {
            // Ушёл, не показав ничего из того, о чём просили: это тоже падение.
            End::Left if is_useful || asked.is_empty() => {
                self.lose(&mut asked);
                let shown = self.windows.iter().filter(|w| w.sight == Sight::Shown);
                let shown: Vec<Pane> = shown.map(|w| w.pane.clone()).collect();
                for pane in shown {
                    self.closed_one(&pane, &asked);
                }
            }
            End::Refused => return self.give_up(),
            End::Left | End::Fell => {
                self.falls.retain(|at| now - *at < FORGOTTEN);
                if self.falls.len() == MAX_FALLS {
                    return self.give_up();
                }
                self.falls.push(now);
                self.raise_at = self.started.map(|at| at + PAUSE);
                self.lose(&mut asked);
            }
        }
        self.reopen(asked);
    }

    /// Просить у нового процесса то, что было на экране и что прежний показать не успел.
    fn reopen(&mut self, asked: Asked) {
        let mut lines = Vec::new();
        for mut window in mem::take(&mut self.windows) {
            let was_asked = asked.iter().any(|(ask, _)| ask.opens(window.id));
            let is_queued = self.queue.iter().any(|line| line.opens(window.id));
            if window.sight == Sight::Shown {
                window.sight = Sight::Lost;
                if window.pane == Pane::Code {
                    window.sight = Sight::New;
                } else if was_asked || is_queued {
                    // Просили уже другое: прежнее не вернётся.
                    window.sight = Sight::New;
                    self.tell_closed(window.pane.clone());
                }
            }
            if is_queued {
                self.windows.push(window);
                continue;
            }
            let text = match &window.again {
                Again::Never => None,
                // Слышал: с того же места, а не с начала.
                Again::Line(_) if window.pane == Pane::Player && window.sight == Sight::Lost => {
                    Some(Arc::new(line::player(None, "", self.playing)))
                }
                Again::Line(line) => Some(Arc::clone(line)),
                Again::Mine(known) => Some(Arc::new(known.line())),
            };
            if let Some(text) = text {
                let ask = Some(Ask::Open(window.id));
                lines.push(Line { text, ask });
                self.windows.push(window);
                continue;
            }
            let is_unseen = was_asked && window.pane == Pane::Code && self.codes.is_some();
            self.gone(&window);
            if is_unseen {
                self.fail(Some(Pane::Code), NOT_OPENED);
            }
        }
        // Сначала вид: окно откроется сразу в нём.
        let looks = asked.into_iter().filter_map(|(ask, _)| match ask {
            Ask::Look(pane, text) => Some(Line {
                text: Arc::clone(&text),
                ask: Some(Ask::Look(pane, text)),
            }),
            Ask::Open(_) | Ask::Do(_) => None,
        });
        let first: Vec<Line> = looks.chain(lines).collect();
        for line in first.into_iter().rev() {
            self.queue.push_front(line);
        }
    }

    /// Больше не поднимаем: всё, что просили, закрыто, и хозяин об этом узнаёт. Следующая просьба
    /// попробует снова.
    fn give_up(&mut self) {
        self.queue.clear();
        self.raise_at = None;
        let mut windows = self.windows.iter().peekable();
        let is_ring = windows.peek().is_some() && windows.all(|w| w.pane == Pane::Ring);
        for mut window in mem::take(&mut self.windows) {
            if window.pane == Pane::Code {
                window.sight = Sight::Lost;
            }
            self.gone(&window);
        }
        if !is_ring {
            self.fail(None, NO_WINDOWS);
        }
    }
}
