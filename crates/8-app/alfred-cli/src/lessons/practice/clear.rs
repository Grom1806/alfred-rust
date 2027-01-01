//! Убрать с дороги то, что мешает уроку: зависание, оставшийся диалог, незаконченный ввод. Что
//! делать, решает [`Doctor`]; здесь его ответы исполняются в настоящем окне.

use std::time::Duration;

use alfred_desktop::{Desktop, UiHands};
use alfred_lessons::obstacle::{Act, Dialog, Doctor, Kind, Look, classify};

use super::LiveSheet;
use crate::lessons::own_sheet::asked;

impl LiveSheet<'_> {
    /// Приготовить программу к следующему шагу. Ошибка называет препятствие; чужое не трогается.
    pub(super) fn clear_way(&mut self) -> Result<(), Kind> {
        let mut doctor = Doctor::default();
        loop {
            if (self.stop)() {
                return Err(Kind::Foreign);
            }
            let look = self.look();
            let seen = classify(&look).unwrap_or(Kind::LostSheet);
            let done = match doctor.treat(&look, &mut self.cures) {
                Act::Proceed => return Ok(()),
                Act::Wait(ms) => {
                    std::thread::sleep(Duration::from_millis(u64::from(ms)));
                    true
                }
                Act::Press(label) => {
                    // Поле или ячейка после закрытого вопроса остаются в правке.
                    self.editing = true;
                    self.own.answer(self.desktop, &label)
                }
                Act::Key(key) => {
                    self.editing = false;
                    self.desktop.send_sequence(self.own.window, key).is_ok()
                }
                // Вкладки убирает сам лист в конце урока.
                Act::CloseOwnTabs | Act::GiveUp(_) => false,
            };
            if !done {
                return Err(seen);
            }
            std::thread::sleep(super::REST);
        }
    }

    /// Что видно сейчас. Зависшее окно не читается: спрашивать его нечем.
    fn look(&mut self) -> Look {
        let window = self.own.window;
        self.blind = None;
        if !alfred_windows::wait_until_responsive(window.handle, 1) {
            // Впереди у зависшего окна система держит свою замену: это ещё не чужое окно. Ждать
            // можно и так, а вернувшегося хозяина видит `stop`.
            return Look {
                responsive: false,
                ..Look::clear()
            };
        }
        let front = self.desktop.foreground().ok().flatten() == Some(window);
        // Вопрос внутри самого окна по кнопкам не разобрать: отвечать нечем, но он есть.
        let question = self.own.question(self.desktop);
        // Не прочитали: дальше нельзя, как и с вопросом, но в отчёте это другая причина.
        let unseen = question.is_none()
            && asked(self.desktop).unwrap_or_else(|e| {
                self.blind = Some(e.to_string());
                true
            });
        let dialogs: Vec<Dialog> = question
            .or_else(|| unseen.then(Vec::new))
            .map(|buttons| Dialog { own: true, buttons })
            .into_iter()
            .collect();
        Look {
            own_front: front && (!dialogs.is_empty() || self.own.in_front(self.desktop)),
            editing: self.editing,
            dialogs,
            ..Look::clear()
        }
    }
}
