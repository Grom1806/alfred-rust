//! Вопросы программы поверх своего листа: что на них можно ответить.

use alfred_desktop::{Desktop, UiElement, UiHands, UiQuery, UiRole, normalize};
use alfred_domain::{Reversibility, WindowRef, command_risk};
use alfred_lessons::obstacle::declines;
use alfred_lessons::only_ok;
use alfred_windows::WindowsDesktop;

use super::{CLOSE_WAIT, DISCARD, OwnSheet, TAB_WAIT, title};

/// Вопросов подряд, которые убираются за раз: один диалог часто открывает другой.
const LAYERS: usize = 3;
/// «Нет» в вопросе о сохранении.
const NO: &[&str] = &["нет", "no", "nein"];
/// Начала слов, по которым виден вопрос о сохранении.
const SAVING: &[&str] = &["сохран", "save", "saving", "speicher"];

/// Говорит ли надпись о сохранении.
fn about_saving(text: &str) -> bool {
    normalize(text)
        .split(|c: char| !c.is_alphabetic())
        .any(|word| SAVING.iter().any(|s| word.starts_with(s)))
}

impl OwnSheet {
    /// Диалог именно этого листа: система отдаёт за него впереди само окно.
    pub(super) fn own_dialog(&self, desktop: &WindowsDesktop) -> Option<WindowRef> {
        let dialog = desktop.front_dialog().ok().flatten()?;
        (dialog != self.window
            && dialog.pid == self.window.pid
            && desktop.foreground().ok().flatten() == Some(self.window))
        .then_some(dialog)
    }

    /// Подписи кнопок вопроса, который программа задала поверх этого листа. Прочитано не всё —
    /// подписей нет, и отвечать нечем.
    pub(crate) fn question(&self, desktop: &WindowsDesktop) -> Option<Vec<String>> {
        let dialog = self.own_dialog(desktop)?;
        let found = desktop.find(dialog, &UiQuery::new("", Some(UiRole::Button)));
        Some(match found {
            Ok(all) if !desktop.partial(dialog) => all.iter().map(|b| b.name.to_string()).collect(),
            _ => Vec::new(),
        })
    }

    /// Ответить на вопрос поверх листа: «Отмена» нажимается сразу, остальное только у простого
    /// сообщения ([`Self::acknowledge`]).
    pub(crate) fn answer(&self, desktop: &WindowsDesktop, label: &str) -> bool {
        if !declines(label) {
            return self.acknowledge(desktop);
        }
        let Some(dialog) = self.own_dialog(desktop) else {
            return false;
        };
        let query = UiQuery::new(label, Some(UiRole::Button));
        let mut found = desktop.find(dialog, &query).unwrap_or_default();
        found.retain(|e| *e.name == *label);
        let [only] = found.as_slice() else {
            return false;
        };
        !alfred_windows::owner_came() && desktop.invoke(dialog, only, CLOSE_WAIT).is_ok()
    }

    /// Закрыть сообщение своей программы, у которого одна кнопка «ОК». `true`: было и закрыто.
    pub(crate) fn acknowledge(&self, desktop: &WindowsDesktop) -> bool {
        let Some(dialog) = self.own_dialog(desktop) else {
            return false;
        };
        let Ok(all) = desktop.find(dialog, &UiQuery::new("", None)) else {
            return false;
        };
        // Флажок, поле, список или ссылка значат выбор, а не сообщение; слова об удалении, оплате
        // или отправке тоже не наши. Прочитано не всё — рядом могла быть «Отмена».
        let plain = |e: &UiElement| {
            // Пункт меню — это «Система» в заголовке самого окна.
            matches!(
                e.role,
                UiRole::Button | UiRole::Text | UiRole::Other | UiRole::MenuItem
            ) && command_risk(&e.name) == Reversibility::Reversible
        };
        if desktop.partial(dialog)
            || command_risk(&title(desktop, dialog)) != Reversibility::Reversible
            || !all.iter().all(plain)
        {
            return false;
        }
        let mut buttons: Vec<UiElement> = all;
        buttons.retain(|e| e.role == UiRole::Button);
        let names: Vec<Box<str>> = buttons.iter().map(|b| normalize(&b.name).into()).collect();
        let Some(at) = only_ok(&names) else {
            return false;
        };
        let ok = buttons.swap_remove(at);
        !alfred_windows::owner_came() && desktop.invoke(dialog, &ok, CLOSE_WAIT).is_ok()
    }

    /// Убрать вопросы и окна, которые программа оставила поверх листа, ничего в них не выбирая:
    /// «Отмена», «ОК» у простого сообщения, иначе Escape. Чужое окно не трогается.
    pub(crate) fn dismiss(&self, desktop: &WindowsDesktop) {
        for _ in 0..LAYERS {
            if alfred_windows::owner_came() || self.own_dialog(desktop).is_none() {
                return;
            }
            let labels = self.question(desktop).unwrap_or_default();
            let cancel = labels.iter().find(|l| declines(l));
            let gone = cancel.is_some_and(|label| self.answer(desktop, label))
                || self.acknowledge(desktop);
            if !gone && self.own_dialog(desktop).is_some() && !alfred_windows::owner_came() {
                let _ = desktop.send_sequence(self.window, "escape");
            }
            std::thread::sleep(TAB_WAIT);
        }
    }

    /// Кнопки «не сохранять» в окне.
    pub(super) fn discard(desktop: &WindowsDesktop, window: WindowRef) -> Vec<UiElement> {
        DISCARD
            .iter()
            .flat_map(|word| {
                let query = UiQuery::new(word, Some(UiRole::Button));
                let mut found = desktop.find(window, &query).unwrap_or_default();
                found.retain(|e| normalize(&e.name) == *query.name);
                found
            })
            .collect()
    }

    /// «Нет» в вопросе, сохранить ли лист. Что вопрос о своём листе, доказывает вызывающий; здесь
    /// он обязан говорить о сохранении и быть прочитан целиком: в другом вопросе «Нет» может
    /// значить что угодно.
    pub(super) fn not_saving(desktop: &WindowsDesktop, dialog: WindowRef) -> Option<UiElement> {
        let all = desktop.find(dialog, &UiQuery::new("", None)).ok()?;
        let button = |e: &UiElement| e.role == UiRole::Button;
        let asked = all.iter().any(|e| !button(e) && about_saving(&e.name))
            || about_saving(&title(desktop, dialog));
        if !asked || desktop.partial(dialog) {
            return None;
        }
        let mut no = all
            .into_iter()
            .filter(|e| button(e) && NO.contains(&&*normalize(&e.name)));
        let only = no.next()?;
        no.next().is_none().then_some(only)
    }
}
