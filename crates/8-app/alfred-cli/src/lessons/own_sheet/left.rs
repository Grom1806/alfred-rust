//! Лист, оставшийся от прерванного урока: закрыть его, когда хозяин снова ушёл.

use std::time::Duration;

use alfred_desktop::{ContentLimits, Desktop, UiHands, UiQuery};
use alfred_domain::WindowRef;
use alfred_lessons::{Passed, only_typed, whole_document};
use alfred_windows::WindowsDesktop;

use super::{CAME_BACK, OwnSheet, close_passed, editor_text};

/// Больше этого в окне с одним редактором не бывает.
const LIMITS: ContentLimits = ContentLimits { max_items: 500 };
/// Дольше этого окно не разбираем.
const READ_WAIT: Duration = Duration::from_secs(3);

/// Окна программы, которую открыли, а лист доказать не успели: вернулся хозяин.
pub(crate) struct Unproven {
    pub(super) windows: Vec<WindowRef>,
    pub(super) passed: Passed<WindowRef>,
}

impl Unproven {
    /// Попросить их закрыться, если документ в них не сменился. На вопросы программы ответит хозяин.
    pub(crate) fn close(self, desktop: &WindowsDesktop) {
        close_passed(desktop, &self.windows, &self.passed);
    }
}

impl OwnSheet {
    /// Поле с фокусом и есть весь лист. Чего-то не прочитать: нет.
    fn all_in_focus(&self, desktop: &WindowsDesktop) -> bool {
        let Ok(Some((focus, area))) = desktop.focused_field(self.window) else {
            return false;
        };
        let Ok(controls) = desktop.find(self.window, &UiQuery::new("", None)) else {
            return false;
        };
        !desktop.partial(self.window)
            && desktop
                .content(self.window, LIMITS, READ_WAIT)
                .is_ok_and(|c| whole_document(focus, area, &controls, &c))
    }

    /// Запомнить, что на листе стоит сейчас: до ввода хозяина весь текст на нём сделан Альфредом, в
    /// том числе изменённый кнопками.
    pub(crate) fn note_text(&self, desktop: &WindowsDesktop, stop: &dyn Fn() -> bool) {
        let Some(text) = editor_text(desktop) else {
            return;
        };
        // Сверка после чтения: хозяин мог успеть написать своё.
        if text.trim().is_empty() || stop() || !self.in_front(desktop) {
            return;
        }
        let mut typed = self.typed.borrow_mut();
        if !only_typed(&text, &typed) {
            typed.push(text.into());
        }
    }

    /// Закрыть лист прошлого урока. Окон программы хозяин не трогал, значит всё на листе сделал
    /// Альфред, в том числе последней, не дочитанной командой. Трогал: он мог писать на нём своё, и
    /// текст обязан читаться, быть всем содержимым окна и состоять только из сделанного Альфредом.
    /// Не доказано: лист отдаётся обратно с причиной и остаётся хозяину.
    pub(crate) fn close_left(
        self,
        desktop: &WindowsDesktop,
        stop: &dyn Fn() -> bool,
    ) -> Result<(), (Box<Self>, &'static str)> {
        // Окна уже нет: его закрыл хозяин.
        if desktop.observe(self.window).is_err() {
            return Ok(());
        }
        self.dismiss(desktop);
        let ours = self.come_back(desktop, stop, false).and_then(|()| {
            if self.guard.untouched() {
                Ok(())
            } else if !self.all_in_focus(desktop) {
                Err("вы трогали учебное окно, а весь ли в нём лист, не видно")
            } else if editor_text(desktop).is_some_and(|t| only_typed(&t, &self.typed.borrow())) {
                Ok(())
            } else {
                Err("на учебном листе не только моё")
            }
        });
        if let Err(why) = ours {
            return Err((Box::new(self), why));
        }
        if stop() {
            return Err((Box::new(self), CAME_BACK));
        }
        // Хозяин вернулся посреди уборки: лист остаётся за нами до следующего раза.
        self.close_or_keep(desktop).map_or(Ok(()), |own| {
            let why = if stop() {
                CAME_BACK
            } else {
                "учебный лист не закрылся"
            };
            Err((Box::new(own), why))
        })
    }
}
