//! Помощник с правами администратора глазами рук: чем он ответил на просьбу.

use alfred_admin_close::client;
use alfred_admin_close::protocol::{Answer, Ask};
use alfred_desktop::{ADMIN_GUARD, ADMIN_WORKING, AdminHelp};
use alfred_domain::WindowRef;

/// Спросить помощника об окне программы администратора. Обычные окна Альфред закрывает сам.
pub(crate) fn help(window: WindowRef, ask: Ask) -> AdminHelp {
    if !crate::sys::is_elevated(window.pid) {
        return AdminHelp::None;
    }
    match client::ask(ask) {
        // Окна уже нет: это увидит обычная проверка.
        Some(Answer::Asked | Answer::Gone) => AdminHelp::Asked,
        Some(Answer::Stopped) => AdminHelp::Stopped,
        Some(Answer::Protected) => AdminHelp::Refused(ADMIN_GUARD),
        Some(Answer::Working) => AdminHelp::Refused(ADMIN_WORKING),
        Some(Answer::Alive | Answer::NotMine | Answer::Denied | Answer::Failed) | None => {
            AdminHelp::None
        }
    }
}
