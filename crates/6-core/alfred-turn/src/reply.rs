//! Русский текст ответа по итогу действия.

use alfred_domain::{
    ActionKind, ActionOutcome, AppId, FailReason, Proof, Seek, SettingCmd, SoundOut,
};
use alfred_exec::{Detail, WaitReport};
use alfred_intent::AppCatalog;

use crate::{reply_ui, reply_world};

mod apps;
mod ask;
mod deed;
mod phrases;

use apps::{
    app_command_text, close_text, edit_text, focus_text, front_text, maximize_text, menu_text,
    minimize_text, open_text, press_text, type_text,
};
pub(crate) use ask::{ask_fix, ask_text, may_be_foreign};
pub(crate) use deed::quoted;
pub use phrases::STILL_DOING;
pub(crate) use phrases::{
    ASK_THE_REST, CHECK_FAILED, DENIED, DRAFT_BROKEN, DRAFT_EMPTY, ERROR_READ_ONLY, HIS_CONSENT,
    IN_CIRCLE, LOOKING_UP, NEEDS_WORD, NO_PLAN, NOT_ALL, NOT_NAMED, NOT_SEEN, NOTE_BROKEN,
    NOTE_CUT, OWNER_LEFT, PAGE_READ_ONLY, PDF_NO_ANSWER, PDF_NOT_NAMED, PDF_READ_ONLY,
    PDF_TOO_LONG, REMINDER_KEPT, SITE_READ_ONLY, SITE_TOO_LONG, STALE_SCREEN, STEP_LOST,
    STILL_THINKING, TOO_LONG, denied, drafted, not_all_read, page_refused, page_unanswered,
    would_not_read,
};

/// Название программы для хозяина. Неизвестная программа называется своим именем.
///
/// Название берётся из каталога (встроенные по-русски, остальные — как в меню «Пуск»).
pub(crate) fn display_name<'a>(app: &'a AppId, names: &'a AppCatalog) -> &'a str {
    names.display(app).unwrap_or_else(|| app.as_str())
}

/// Ответ на итог действия над программой.
pub(crate) fn outcome_text(
    outcome: &ActionOutcome,
    kind: &ActionKind,
    names: &AppCatalog,
) -> String {
    let name = kind.app().map_or("", |a| display_name(a, names));
    match kind {
        ActionKind::Press { target, .. } => press_text(outcome, target.as_str(), name),
        ActionKind::TypeText { .. } => type_text(outcome),
        // Снимок окна ничего не говорит: его смотрит мозг. А не снят, дальше тишина.
        ActionKind::LookImage => match outcome {
            ActionOutcome::Failed(_) => "Посмотреть на это окно не могу.".to_owned(),
            _ => String::new(),
        },
        ActionKind::ClickPoint { .. } | ActionKind::ClickNumber { .. } => match outcome {
            ActionOutcome::Done { evidence } if evidence.proof == Proof::Focused => {
                "Поставил курсор.".to_owned()
            }
            ActionOutcome::Done { .. } => "Нажал.".to_owned(),
            ActionOutcome::Failed(FailReason::WaitingForOwner) => {
                "Программа спрашивает, без вас не отвечаю. Скажите, какую кнопку нажать.".to_owned()
            }
            ActionOutcome::Failed(_) => "Не вижу, куда нажать.".to_owned(),
            _ => String::new(),
        },
        ActionKind::EditText { edit } => edit_text(outcome, edit),
        ActionKind::AppCommand { .. } => app_command_text(outcome),
        ActionKind::MenuSelect { .. } => menu_text(outcome, name),
        ActionKind::Toggle { .. }
        | ActionKind::Select { .. }
        | ActionKind::Expand { .. }
        | ActionKind::SetValue { .. }
        | ActionKind::ReadValue { .. }
        | ActionKind::Scroll { .. }
        | ActionKind::Drag { .. }
        | ActionKind::Mouse { .. }
        | ActionKind::Key { .. } => reply_ui::text(outcome, kind).unwrap_or_default(),
        ActionKind::OpenApp { .. } => open_text(outcome, name),
        ActionKind::CloseApp { .. } => close_text(outcome, name),
        ActionKind::MinimizeApp { .. } => minimize_text(outcome, name),
        ActionKind::MaximizeApp { .. } => maximize_text(outcome, name),
        ActionKind::FocusApp { .. } => focus_text(outcome, name),
        ActionKind::FrontWindow { op } => front_text(outcome, *op),
        ActionKind::SetSetting(cmd) => setting_text(outcome, cmd),
        ActionKind::UndoLast => undo_text(outcome),
        ActionKind::OpenSite { .. }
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
        | ActionKind::Timers { .. }
        | ActionKind::Wait { .. }
        | ActionKind::System { .. }
        | ActionKind::OwnPlayer { .. }
        | ActionKind::OwnWindow { .. }
        | ActionKind::Timer { .. } => reply_world::text(outcome, kind, None).unwrap_or_default(),
    }
}

/// Ответ на итог с подробностью исполнителя: найденные файлы, вспомненное, имя файла.
/// Действия над программами подробностей не имеют и говорят как [`outcome_text`].
pub(crate) fn spoken(
    outcome: &ActionOutcome,
    kind: &ActionKind,
    names: &AppCatalog,
    detail: Option<&Detail>,
) -> String {
    if let Some(Detail::Form(end)) = detail {
        return reply_world::form_told(end);
    }
    if let ActionOutcome::Failed(FailReason::LaunchFailed { detail }) = outcome
        && detail == alfred_exec::RISKY_FOUND
    {
        if let ActionKind::Key { key } = kind {
            let name = if key.is_enter() {
                "Enter"
            } else {
                "Пробел"
            };
            return format!("{name} не нажал: здесь он может отправить или запустить.");
        }
        return "Похожая кнопка тратит деньги, отправляет или удаляет. Назовите её целиком."
            .to_owned();
    }
    if let ActionOutcome::Failed(FailReason::LaunchFailed { detail }) = outcome
        && detail == alfred_exec::GAME
    {
        return "Похоже, во весь экран открыта игра. В игры ничего не ввожу.".to_owned();
    }
    if let ActionOutcome::Failed(FailReason::LaunchFailed { detail }) = outcome
        && detail.ends_with(alfred_desktop::ELEVATED)
    {
        if matches!(kind, ActionKind::CloseApp { .. }) {
            return "Эта программа запущена от администратора, и Windows не даёт мне её закрыть. \
                    Закройте её сами или один раз запустите в моей папке файл «Дать Альфреду \
                    закрывать окна администратора»."
                .to_owned();
        }
        return "Эта программа работает с правами администратора, Windows не даёт мне в ней \
                нажимать. Здесь нужна ваша рука."
            .to_owned();
    }
    if let ActionOutcome::Failed(FailReason::LaunchFailed { detail }) = outcome
        && let Some(why) = alfred_exec::owner_reason(detail)
    {
        return format!("Остановился: {why}.");
    }
    if let Some(Detail::Waiting(WaitReport::Restored(what))) = detail {
        return format!("Вернул {what}.");
    }
    let text = reply_world::text(outcome, kind, detail)
        .unwrap_or_else(|| outcome_text(outcome, kind, names));
    match detail {
        // Хозяин должен знать, что взято одно из нескольких.
        Some(Detail::Windows(n)) => {
            format!("{} Окон {n}, взял последнее.", text.trim_end())
        }
        Some(Detail::ForceStopped) => format!(
            "{} Программа зависла, пришлось остановить её: несохранённое в ней пропало.",
            text.trim_end()
        ),
        Some(Detail::NewSheet) if outcome.is_success() => format!(
            "{} Это новый лист: в окне был прежний текст.",
            text.trim_end()
        ),
        _ => text,
    }
}

/// Размер курсора и текста мы сверяем по записи в Windows, а не по экрану: часть сборок
/// показывает новое только после входа.
const AFTER_LOGIN: &str = "Если на экране не видно, сменится после нового входа в Windows.";

/// Что сказать, когда настройка поставлена: коротко и по делу.
fn setting_done(cmd: &SettingCmd) -> String {
    match cmd {
        SettingCmd::DarkMode(true) => "Тёмная тема.".to_owned(),
        SettingCmd::DarkMode(false) => "Светлая тема.".to_owned(),
        SettingCmd::CursorSize(n) => format!("Курсор {n}. {AFTER_LOGIN}"),
        SettingCmd::CursorStep(d) if *d > 0 => format!("Курсор больше. {AFTER_LOGIN}"),
        SettingCmd::CursorStep(_) => format!("Курсор меньше. {AFTER_LOGIN}"),
        SettingCmd::TextScale(n) => format!("Текст {n} процентов. {AFTER_LOGIN}"),
        SettingCmd::TextStep(d) if *d > 0 => format!("Текст крупнее. {AFTER_LOGIN}"),
        SettingCmd::TextStep(_) => format!("Текст мельче. {AFTER_LOGIN}"),
        SettingCmd::MouseSpeed(n) => format!("Скорость мыши {n}."),
        SettingCmd::MouseStep(d) if *d > 0 => "Мышь быстрее.".to_owned(),
        SettingCmd::MouseStep(_) => "Мышь медленнее.".to_owned(),
        SettingCmd::Volume(n) => format!("Громкость {n}."),
        SettingCmd::VolumeStep(d) if *d > 0 => "Громче.".to_owned(),
        SettingCmd::VolumeStep(_) => "Тише.".to_owned(),
        SettingCmd::Mute(true) => "Звук выключен.".to_owned(),
        SettingCmd::Mute(false) => "Звук включён.".to_owned(),
        SettingCmd::Playing(true) => "Продолжаю.".to_owned(),
        SettingCmd::Playing(false) => "Поставил на паузу.".to_owned(),
        SettingCmd::Track(true) => "Включил следующее.".to_owned(),
        SettingCmd::Track(false) => "Включил предыдущее.".to_owned(),
        SettingCmd::Seek(Seek::By(by)) if *by > 0 => "Перемотал вперёд.".to_owned(),
        SettingCmd::Seek(Seek::By(_)) => "Отмотал назад.".to_owned(),
        SettingCmd::Seek(Seek::To(0)) => "Перемотал в начало.".to_owned(),
        SettingCmd::Seek(Seek::Share(50)) => "Перемотал на середину.".to_owned(),
        SettingCmd::Seek(Seek::To(_) | Seek::Share(_)) => "Перемотал.".to_owned(),
        SettingCmd::Mic(true) => "Микрофон снова слышат все программы.".to_owned(),
        SettingCmd::Mic(false) => {
            "Микрофон выключил остальным программам, а сам вас слышу.".to_owned()
        }
        SettingCmd::Output(SoundOut::Headphones) => "Звук в наушниках.".to_owned(),
        SettingCmd::Output(SoundOut::Speakers) => "Звук в колонках.".to_owned(),
        SettingCmd::Wifi(true) => "Wi-Fi включён.".to_owned(),
        SettingCmd::Wifi(false) => "Wi-Fi выключен.".to_owned(),
        SettingCmd::Bluetooth(true) => "Bluetooth включён.".to_owned(),
        SettingCmd::Bluetooth(false) => "Bluetooth выключен.".to_owned(),
        SettingCmd::Brightness(n) => format!("Яркость {n}."),
        SettingCmd::BrightnessStep(d) if *d > 0 => "Ярче.".to_owned(),
        SettingCmd::BrightnessStep(_) => "Темнее.".to_owned(),
        SettingCmd::Wallpaper(_) => "Обои поменял.".to_owned(),
    }
}

fn setting_text(outcome: &ActionOutcome, cmd: &SettingCmd) -> String {
    match outcome {
        ActionOutcome::Done { .. } => setting_done(cmd),
        // Ничего не изменилось: честно говорим, а не повторяем «готово».
        ActionOutcome::AlreadyDone { .. } => "Уже так.".to_owned(),
        ActionOutcome::Cancelled { .. } => "Остановил.".to_owned(),
        ActionOutcome::Unknown => "Не уверен, поменялось ли: проверить не удалось.".to_owned(),
        // Экран ноутбука и многие мониторы не отвечают на DDC/CI: честно говорим, что делать.
        _ if matches!(
            cmd,
            SettingCmd::Brightness(_) | SettingCmd::BrightnessStep(_)
        ) =>
        {
            "Яркость этого экрана кодом не меняется: он не отвечает на команды монитора. \
             Скажите «открой настройки яркости»."
                .to_owned()
        }
        _ if matches!(cmd, SettingCmd::Playing(_)) => {
            "Не вижу, что играет: плеер не отвечает Windows.".to_owned()
        }
        ActionOutcome::Failed(FailReason::LaunchFailed { detail })
            if matches!(cmd, SettingCmd::Seek(_)) && detail.ends_with(alfred_exec::SHORTER) =>
        {
            "Столько в этом ролике нет.".to_owned()
        }
        _ if matches!(cmd, SettingCmd::Seek(_)) => {
            "Перемотать не вышло: плеер не отвечает или этого не умеет.".to_owned()
        }
        _ if matches!(cmd, SettingCmd::Track(_)) => {
            "Плеер не переключил: дальше, наверное, ничего нет.".to_owned()
        }
        _ if matches!(cmd, SettingCmd::Mic(_)) => {
            "Микрофон сейчас никто, кроме меня, не слушает.".to_owned()
        }
        _ if matches!(cmd, SettingCmd::Output(_)) => {
            "Не переключил: такого устройства нет или их несколько. Скажите «открой настройки звука»."
                .to_owned()
        }
        _ if matches!(cmd, SettingCmd::Wifi(_) | SettingCmd::Bluetooth(_)) => {
            "Не удалось: радиомодуль не отвечает или выключен переключателем на корпусе.".to_owned()
        }
        _ => "Не удалось поменять настройку.".to_owned(),
    }
}

/// Вернулось не всё, что сделала просьба: нажатое и открытое само не откатывается.
pub(crate) const PART_BACK: &str =
    "Вернул, что смог. Остальное из той просьбы само не откатывается.";

fn undo_text(outcome: &ActionOutcome) -> String {
    match outcome {
        ActionOutcome::Done { evidence } if evidence.proof == Proof::PartBack => {
            PART_BACK.to_owned()
        }
        ActionOutcome::Done { evidence } if evidence.proof == Proof::CopyKept => {
            "Вернул как было. То, что закрыл или убрал, на случай ваших правок сохранил копией: \
             файл zakryto в папке %LOCALAPPDATA%\\alfred\\alfred-excel-undo, лежит месяц."
                .to_owned()
        }
        ActionOutcome::Done { .. } | ActionOutcome::AlreadyDone { .. } => {
            "Вернул как было.".to_owned()
        }
        ActionOutcome::Failed(FailReason::NotFound) => "Возвращать нечего.".to_owned(),
        ActionOutcome::Cancelled { .. } => "Остановил.".to_owned(),
        ActionOutcome::Unknown => "Не уверен, вернулось ли: проверить не удалось.".to_owned(),
        ActionOutcome::Failed(FailReason::LaunchFailed { detail }) => {
            format!("Не удалось вернуть: {detail}.")
        }
        _ => "Не удалось вернуть.".to_owned(),
    }
}

/// Оговорка о том, что по ходу речи уже сделано: «Блокнот уже открыл».
///
/// Говорит только о том, что действительно сделано (`Done`): если окно уже было открыто
/// или запуск не удался, менять нечего и оговорка не нужна.
pub(crate) fn early_note(
    kind: &ActionKind,
    outcome: &ActionOutcome,
    names: &AppCatalog,
) -> Option<String> {
    if !matches!(outcome, ActionOutcome::Done { .. }) {
        return None;
    }
    let name = display_name(kind.app()?, names);
    Some(match kind {
        ActionKind::OpenApp { .. } => format!("{name} уже открыл"),
        ActionKind::CloseApp { .. } => format!("{name} уже закрыл"),
        ActionKind::MinimizeApp { .. } => format!("{name} уже свернул"),
        ActionKind::MaximizeApp { .. } => format!("{name} уже развернул"),
        ActionKind::FocusApp { .. } => format!("Уже переключился на {name}"),
        // Окно впереди по ходу речи не стартует (`allows_early_start`); имени программы нет.
        // Руки внутри программ по ходу речи не стартуют, оговаривать нечего. Звук стартует, но
        // его ответ («Громкость 30.») говорит финал сам.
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
        // Сайты, файлы, память и дела по ходу речи не стартуют (`allows_early_start`).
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
        | ActionKind::Timer { .. } => return None,
    })
}

/// Ответ, когда на месте раньше исполненного действия финал просит другое:
/// «Блокнот уже открыл, открываю Калькулятор.»
pub(crate) fn corrected_text(
    note: &str,
    outcome: &ActionOutcome,
    kind: &ActionKind,
    names: &AppCatalog,
) -> String {
    if let (ActionKind::OpenApp { app }, ActionOutcome::Done { .. }) = (kind, outcome) {
        return format!("{note}, открываю {}.", display_name(app, names));
    }
    format!("{note}. {}", outcome_text(outcome, kind, names))
}

#[cfg(test)]
mod tests;
