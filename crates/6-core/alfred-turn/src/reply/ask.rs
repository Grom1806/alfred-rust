//! Вопрос о согласии перед действием.

use super::deed::{deed, quoted};
use super::display_name;
use crate::reply_world::file_of;
use crate::{reply_ui, reply_world};
use alfred_domain::{ActionKind, AppCmd, Reversibility};
use alfred_intent::AppCatalog;

/// Тот же вопрос, когда судья просьбы промолчал ([`crate::judge`]): хозяин слышит, чьё это может быть.
pub(crate) fn may_be_foreign(ask: &str) -> String {
    const YES: &str = "Скажите «да».";
    ask.strip_suffix(YES).map_or_else(
        || ask.to_owned(),
        |ask| format!("{ask}Об этом мог попросить и прочитанный текст. {YES}"),
    )
}

/// То же о файле, который эта просьба уже прочитала: мозг исправляет его, а не пишет новый.
pub(crate) fn ask_fix(file: &str) -> String {
    format!(
        "Исправить текст файла {}? Скажите «да».",
        quoted(file_of(file))
    )
}

/// Вопрос о согласии.
pub(crate) fn ask_text(kind: &ActionKind, names: &AppCatalog) -> String {
    if let Some(deed) = deed(kind, names) {
        return format!("{deed}? Скажите «да».");
    }
    let money = if kind.reversibility() == Reversibility::SpendsMoney {
        " Это трата денег."
    } else {
        ""
    };
    match kind {
        ActionKind::Press { target, .. } => {
            return format!("Нажать «{}»?{money} Скажите «да».", target.as_str());
        }
        ActionKind::AppCommand { cmd } => {
            return format!(
                "Выполнить в программе команду «{}»?{money} Скажите «да».",
                command_name(cmd)
            );
        }
        ActionKind::MenuSelect { path, .. } => {
            return format!("Выбрать в меню «{}»? Скажите «да».", path.as_str());
        }
        _ => {}
    }
    if let Some(ask) = reply_ui::ask(kind).or_else(|| reply_world::ask(kind)) {
        return ask;
    }
    let name = kind.app().map_or("", |a| display_name(a, names));
    let verb = match kind {
        ActionKind::OpenApp { .. } => "Открыть",
        ActionKind::CloseApp { .. } => "Закрыть",
        ActionKind::MinimizeApp { .. } => "Свернуть",
        ActionKind::MaximizeApp { .. } => "Развернуть",
        ActionKind::FocusApp { .. } => "Переключиться на",
        // Окно впереди «да» не просит: закрытие мягкое, программа спросит сама.
        // Настройки обратимы и данных не меняют: защита их не спрашивает.
        ActionKind::Press { .. }
        | ActionKind::ClickPoint { .. }
        | ActionKind::ClickNumber { .. }
        | ActionKind::LookImage
        | ActionKind::TypeText { .. }
        | ActionKind::EditText { .. }
        | ActionKind::AppCommand { .. }
        | ActionKind::MenuSelect { .. }
        | ActionKind::Toggle { .. }
        | ActionKind::Select { .. }
        | ActionKind::Expand { .. }
        | ActionKind::SetValue { .. }
        | ActionKind::ReadValue { .. }
        | ActionKind::Scroll { .. }
        | ActionKind::Drag { .. }
        | ActionKind::Mouse { .. }
        | ActionKind::Key { .. }
        | ActionKind::SetSetting(_)
        | ActionKind::UndoLast
        | ActionKind::OpenSite { .. }
        | ActionKind::WebSearch { .. }
        | ActionKind::OpenResult { .. }
        | ActionKind::ReadPage
        | ActionKind::WebBack
        | ActionKind::WebScroll { .. }
        | ActionKind::UseBrowser { .. }
        | ActionKind::WebTab { .. }
        | ActionKind::FindOnPage { .. }
        | ActionKind::WebApp { .. }
        | ActionKind::ClickText { .. }
        | ActionKind::FindFile { .. }
        | ActionKind::OpenFile { .. }
        | ActionKind::CopyFile { .. }
        | ActionKind::MoveFile { .. }
        | ActionKind::RenameFile { .. }
        | ActionKind::DeleteFile { .. }
        | ActionKind::RunFile { .. }
        | ActionKind::FindPackage { .. }
        | ActionKind::InstallPackage { .. }
        | ActionKind::FindInstalled { .. }
        | ActionKind::RemovePackage { .. }
        | ActionKind::RestoreFile { .. }
        | ActionKind::CreateFolder { .. }
        | ActionKind::SortFiles { .. }
        | ActionKind::EachFile { .. }
        | ActionKind::AskFolder { .. }
        | ActionKind::WriteFile { .. }
        | ActionKind::Pdf { .. }
        | ActionKind::Remember { .. }
        | ActionKind::Recall { .. }
        | ActionKind::Forget { .. }
        | ActionKind::Remind { .. }
        | ActionKind::RemindAt { .. }
        | ActionKind::Draw { .. }
        | ActionKind::FrontWindow { .. }
        | ActionKind::Timers { .. }
        | ActionKind::Wait { .. }
        | ActionKind::System { .. }
        | ActionKind::OwnPlayer { .. }
        | ActionKind::OwnWindow { .. }
        | ActionKind::Timer { .. } => return String::new(),
    };
    format!("{verb} {name}? Скажите «да».")
}

/// Команда по-русски: мозг называет её коротким английским именем (`go_line`).
fn command_name(cmd: &AppCmd) -> String {
    let book = alfred_app_commands::builtin();
    let own = cmd.app.as_deref().and_then(|app| book.by_app(app));
    own.into_iter()
        .chain(book.packs())
        .find_map(|pack| pack.command(&cmd.command)?.phrases.first())
        .map_or_else(|| cmd.command.replace('_', " "), ToString::to_string)
}
