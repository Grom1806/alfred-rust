//! Ответы о программах и руках внутри них: нажатия, ввод, меню, окна.

use super::STILL_THINKING;
use alfred_domain::{ActionOutcome, FailReason, FrontOp, Proof, TextEdit};

/// Общее для всех действий: отмена, неопределённость, несколько окон, нет программы.
/// `None` — итог особый для действия.
fn common_text(outcome: &ActionOutcome, name: &str, verb_past: &str) -> Option<String> {
    Some(match outcome {
        ActionOutcome::Ambiguous { candidates } => {
            format!("Несколько окон: {name} ({candidates}). Какое?")
        }
        ActionOutcome::Failed(FailReason::NotRunning) => format!("{name} не запущен. Открыть?"),
        ActionOutcome::Failed(FailReason::NotInstalled) => {
            format!("Не нашёл программу {name}.")
        }
        ActionOutcome::Cancelled { .. } => "Остановил.".to_owned(),
        ActionOutcome::Unknown => {
            format!("Не уверен, {verb_past} ли {name}: проверить не удалось.")
        }
        _ => return None,
    })
}

/// Общее для рук внутри программ. `None` — итог особый для действия.
fn hands_common(outcome: &ActionOutcome, name: &str, what: &str) -> Option<String> {
    Some(match outcome {
        ActionOutcome::Cancelled { .. } => "Остановил.".to_owned(),
        ActionOutcome::Unknown => format!("Не уверен, {what}: проверить не удалось."),
        ActionOutcome::Failed(FailReason::NotRunning) => format!("{name} не запущен. Открыть?"),
        _ => return None,
    })
}

pub(super) fn press_text(outcome: &ActionOutcome, target: &str, name: &str) -> String {
    if let Some(t) = hands_common(outcome, name, "нажалось ли") {
        return t;
    }
    match outcome {
        ActionOutcome::Done { evidence } => match evidence.proof {
            // Вызов ушёл в фон: программа не ответила в срок, результат не подтверждён.
            Proof::Dispatched => "Нажал, программа ещё думает.".to_owned(),
            Proof::DialogOpened => "Открылось окно.".to_owned(),
            _ => format!("Нажал «{target}»."),
        },
        ActionOutcome::AlreadyDone { .. } => format!("«{target}» уже нажато."),
        ActionOutcome::Ambiguous { .. } => format!("Нашёл несколько «{target}». Какую?"),
        ActionOutcome::Failed(FailReason::NotFound) => format!("Не вижу «{target}»."),
        ActionOutcome::Failed(FailReason::LaunchFailed { detail }) if !detail.is_empty() => {
            format!("Не удалось нажать «{target}»: {detail}.")
        }
        // Сам вопрос программы звучит следом: это чужой текст, он идёт отдельной дорогой.
        ActionOutcome::Failed(FailReason::WaitingForOwner) => format!(
            "Программа спрашивает, без вас не отвечаю. Согласны, скажите: нажми «{target}»."
        ),
        _ => format!("Не удалось нажать «{target}»."),
    }
}

pub(super) fn type_text(outcome: &ActionOutcome) -> String {
    match outcome {
        ActionOutcome::Cancelled { .. } => "Остановил.".to_owned(),
        ActionOutcome::Unknown => "Текст отправил, но в поле его не вижу.".to_owned(),
        // Поле не отдаёт свой текст: клавиши ушли, а что вышло, не видно.
        ActionOutcome::Done { evidence } if evidence.proof == Proof::Typed => {
            "Напечатал, проверить не могу.".to_owned()
        }
        ActionOutcome::Done { .. } | ActionOutcome::AlreadyDone { .. } => "Напечатал.".to_owned(),
        ActionOutcome::Failed(FailReason::NotFound) => "Не вижу окна для ввода.".to_owned(),
        ActionOutcome::Failed(FailReason::LaunchFailed { detail })
            if detail == alfred_exec::SENT_BEFORE =>
        {
            "Текст уже отправил, но в поле его не вижу. Второй раз не печатаю.".to_owned()
        }
        ActionOutcome::Failed(FailReason::LaunchFailed { detail }) if !detail.is_empty() => {
            format!("Не напечатал: {detail}.")
        }
        _ => "Не удалось напечатать.".to_owned(),
    }
}

/// Ответ на правку куска открытого текста.
pub(super) fn edit_text(outcome: &ActionOutcome, edit: &TextEdit) -> String {
    let removes = edit.with.as_str().is_empty();
    match outcome {
        ActionOutcome::Cancelled { .. } => "Остановил.".to_owned(),
        ActionOutcome::Done { .. } if removes => "Убрал.".to_owned(),
        ActionOutcome::Done { .. } if edit.adds() => "Дописал.".to_owned(),
        ActionOutcome::Done { .. } => "Заменил.".to_owned(),
        ActionOutcome::AlreadyDone { .. } => "Там уже так и написано.".to_owned(),
        ActionOutcome::Unknown => {
            "Правку отправил, но в тексте её пока не вижу. Проверьте, пожалуйста.".to_owned()
        }
        ActionOutcome::Ambiguous { candidates } => {
            format!("Таких мест в тексте несколько, их {candidates}. Какое из них?")
        }
        ActionOutcome::Failed(FailReason::NotFound) => {
            "Не нашёл этого в открытом тексте.".to_owned()
        }
        ActionOutcome::Failed(FailReason::LaunchFailed { detail }) if !detail.is_empty() => {
            let not = if edit.adds() {
                "Не дописал"
            } else {
                "Текст не поменял"
            };
            format!("{not}: {detail}.")
        }
        ActionOutcome::Failed(_) => "Не удалось поменять текст.".to_owned(),
    }
}

pub(super) fn app_command_text(outcome: &ActionOutcome) -> String {
    if let Some(t) = hands_common(outcome, "", "сработала ли команда") {
        return t;
    }
    match outcome {
        // Клавиши ушли, а перемены не видно: «готово» не говорим.
        ActionOutcome::Done { evidence } if evidence.proof == Proof::KeysSent => {
            "Нажал клавиши.".to_owned()
        }
        ActionOutcome::Done { evidence } if evidence.proof == Proof::DialogOpened => {
            "Открылось окно.".to_owned()
        }
        ActionOutcome::Done { evidence } if evidence.proof == Proof::Dispatched => {
            STILL_THINKING.to_owned()
        }
        ActionOutcome::Done { .. } | ActionOutcome::AlreadyDone { .. } => "Готово.".to_owned(),
        ActionOutcome::Failed(FailReason::NotFound) => {
            "В этой программе такой команды нет.".to_owned()
        }
        ActionOutcome::Failed(FailReason::LaunchFailed { detail })
            if detail.contains("не впереди") =>
        {
            "Эта программа не впереди.".to_owned()
        }
        _ => "Не получилось выполнить команду.".to_owned(),
    }
}

pub(super) fn menu_text(outcome: &ActionOutcome, name: &str) -> String {
    if let Some(t) = hands_common(outcome, name, "сработало ли меню") {
        return t;
    }
    match outcome {
        ActionOutcome::Done { evidence } if evidence.proof == Proof::Dispatched => {
            STILL_THINKING.to_owned()
        }
        ActionOutcome::Done { .. } | ActionOutcome::AlreadyDone { .. } => "Готово.".to_owned(),
        ActionOutcome::Ambiguous { .. } => "Нашёл несколько пунктов меню. Какой?".to_owned(),
        ActionOutcome::Failed(FailReason::NotFound) => "Не вижу такого пункта меню.".to_owned(),
        ActionOutcome::Failed(FailReason::Timeout) => "Программа ещё думает.".to_owned(),
        ActionOutcome::Failed(FailReason::WaitingForOwner) => {
            "Программа ждёт вашего ответа.".to_owned()
        }
        _ => "Не удалось открыть меню.".to_owned(),
    }
}

pub(super) fn open_text(outcome: &ActionOutcome, name: &str) -> String {
    match outcome {
        ActionOutcome::Done { evidence } if evidence.proof == Proof::Shown => {
            format!("{name} уже был открыт, показал окно.")
        }
        ActionOutcome::Done { evidence } if evidence.proof == Proof::DialogOpened => {
            format!("{name} запустился, но вместо своего окна показал сообщение.")
        }
        ActionOutcome::Done { .. } => format!("Открыл {name}."),
        ActionOutcome::AlreadyDone { .. } => format!("{name} уже открыт."),
        ActionOutcome::Ambiguous { candidates } => {
            format!("Открыто несколько окон: {name} ({candidates}). Какое показать?")
        }
        ActionOutcome::Failed(FailReason::NotInstalled) => {
            format!("Не нашёл программу {name}.")
        }
        ActionOutcome::Failed(FailReason::WrongTarget { got, .. }) => {
            format!("Запустилось не то ({got}), {name} не открылся.")
        }
        ActionOutcome::Failed(FailReason::Timeout) => {
            format!("Запуск отправил, но окно программы «{name}» не появилось.")
        }
        ActionOutcome::Failed(FailReason::StillStarting) => {
            format!("{name} ещё запускается, окна пока нет.")
        }
        ActionOutcome::Failed(_) => format!("Не удалось запустить {name}."),
        ActionOutcome::Cancelled {
            before_start: false,
            observed: Some(_),
        } => "Остановил. Окно уже открылось.".to_owned(),
        ActionOutcome::Cancelled { .. } => "Остановил.".to_owned(),
        ActionOutcome::Unknown => {
            format!("Не уверен, открылся ли {name}: проверить не удалось.")
        }
    }
}

pub(super) fn close_text(outcome: &ActionOutcome, name: &str) -> String {
    if let Some(t) = common_text(outcome, name, "закрылся") {
        return t;
    }
    match outcome {
        ActionOutcome::Done { evidence } if evidence.proof == Proof::LeftRunning => {
            format!("Закрыл окно {name}, а сама программа осталась у часов.")
        }
        ActionOutcome::Done { .. } => format!("Закрыл {name}."),
        ActionOutcome::AlreadyDone { .. } => format!("{name} уже закрыт."),
        ActionOutcome::Failed(FailReason::WaitingForOwner) => {
            format!("{name} спрашивает, сохранить ли изменения.")
        }
        ActionOutcome::Failed(FailReason::Timeout) => format!("{name} не закрылся."),
        _ => format!("Не удалось закрыть {name}."),
    }
}

pub(super) fn minimize_text(outcome: &ActionOutcome, name: &str) -> String {
    if let Some(t) = common_text(outcome, name, "свернулся") {
        return t;
    }
    match outcome {
        ActionOutcome::Done { .. } => "Свернул.".to_owned(),
        ActionOutcome::AlreadyDone { evidence } if evidence.is_absent() => {
            format!("{name} не запущен.")
        }
        ActionOutcome::AlreadyDone { .. } => format!("{name} уже свёрнут."),
        ActionOutcome::Failed(FailReason::Timeout) => format!("{name} не свернулся."),
        _ => format!("Не удалось свернуть {name}."),
    }
}

pub(super) fn maximize_text(outcome: &ActionOutcome, name: &str) -> String {
    if let Some(t) = common_text(outcome, name, "развернулся") {
        return t;
    }
    match outcome {
        ActionOutcome::Done { .. } => "Развернул.".to_owned(),
        ActionOutcome::AlreadyDone { .. } => format!("{name} уже развёрнут."),
        ActionOutcome::Failed(FailReason::Timeout) => format!("{name} не развернулся."),
        _ => format!("Не удалось развернуть {name}."),
    }
}

/// Ответ на действие над окном впереди. Программу не называем: её имя хозяин не говорил.
pub(super) fn front_text(outcome: &ActionOutcome, op: FrontOp) -> String {
    let (done, already, verb) = match op {
        FrontOp::Minimize => ("Свернул.", "Окно уже свёрнуто.", "свернуть"),
        FrontOp::Maximize => ("Развернул.", "Окно уже развёрнуто.", "развернуть"),
        FrontOp::Restore => (
            "Вернул обычный размер.",
            "Окно уже обычного размера.",
            "вернуть размер",
        ),
        FrontOp::Close => ("Закрыл.", "Окно уже закрыто.", "закрыть"),
        FrontOp::Left => ("Прижал влево.", "Окно уже слева.", "прижать влево"),
        FrontOp::Right => ("Прижал вправо.", "Окно уже справа.", "прижать вправо"),
        FrontOp::OtherScreen => (
            "Перенёс на другой экран.",
            "Окно уже там.",
            "перенести на другой экран",
        ),
        FrontOp::MainScreen => (
            "Перенёс на первый экран.",
            "Окно уже на первом экране.",
            "перенести на первый экран",
        ),
        FrontOp::SecondScreen => (
            "Перенёс на второй экран.",
            "Окно уже на втором экране.",
            "перенести на второй экран",
        ),
        FrontOp::Smaller => (
            "Сделал поменьше.",
            "Окно уже маленькое.",
            "уменьшить: меньше эта программа, наверное, не умеет",
        ),
        FrontOp::Larger => ("Сделал побольше.", "Окно и так во весь экран.", "увеличить"),
        FrontOp::Beside => ("Поставил рядом.", "Окна уже рядом.", "поставить рядом"),
    };
    match outcome {
        ActionOutcome::Done { .. } => done.to_owned(),
        ActionOutcome::AlreadyDone { .. } => already.to_owned(),
        // Программа спросила про несохранённое: ответ за хозяином.
        ActionOutcome::Failed(FailReason::WaitingForOwner) => {
            "Сначала ответьте на вопрос в окне.".to_owned()
        }
        ActionOutcome::Failed(FailReason::NotFound) => "Окна впереди нет.".to_owned(),
        ActionOutcome::Failed(FailReason::LaunchFailed { detail })
            if detail.ends_with(alfred_exec::ONLY_ONE) =>
        {
            "Рядом ставить нечего: остальные окна закрыты или свёрнуты.".to_owned()
        }
        ActionOutcome::Failed(FailReason::LaunchFailed { detail })
            if detail == alfred_exec::HALF_BESIDE =>
        {
            "Одно окно поставил слева, а второе не послушалось.".to_owned()
        }
        ActionOutcome::Failed(FailReason::LaunchFailed { detail })
            if detail.ends_with(alfred_desktop::ELEVATED) =>
        {
            format!("Не удалось {verb}: у этой программы права администратора.")
        }
        ActionOutcome::Cancelled { .. } => "Остановился.".to_owned(),
        _ => format!("Не удалось {verb}."),
    }
}

pub(super) fn focus_text(outcome: &ActionOutcome, name: &str) -> String {
    if let Some(t) = common_text(outcome, name, "перешёл") {
        return t;
    }
    match outcome {
        ActionOutcome::Done { .. } => format!("Переключился на {name}."),
        ActionOutcome::AlreadyDone { .. } => format!("{name} уже в фокусе."),
        // Система не отдаёт фокус чужому окну по просьбе фоновой программы.
        ActionOutcome::Failed(FailReason::Timeout) => {
            format!("Система не дала переключиться на {name}.")
        }
        _ => format!("Не удалось переключиться на {name}."),
    }
}
