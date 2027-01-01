//! Напечатать текст: чтение поля, отказы, вопросы программы.

use super::{
    ActionOutcome, ActionRequest, AppId, CancelToken, Clock, Desktop, DesktopError, Duration,
    Executor, FailReason, IntentLog, Paper, Reversibility, UiHands, UiQuery, UiRole, WindowRef,
    cancelled_before, clean_sheet, fail, found_risk, not_logged, resolve_window,
};
use crate::input_home::{self, Home};
use alfred_desktop::one_break;

/// Дольше не ждём, даже если текст в поле всё ещё прибывает.
const READ_LIMIT: Duration = Duration::from_secs(5);

/// Читает поле в фокусе, пока в нём не появится текст или не выйдет срок. Пока текст прибывает,
/// срок начинается заново: длинный программа принимает дольше, чем он отправляется.
pub(crate) enum Seen {
    /// Текст найден в значении поля.
    Present,
    /// Поле читается, но текста в нём нет.
    Missing,
    /// Прочитать поле нельзя.
    Unreadable,
}

pub(crate) fn read_back<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    text: &str,
    cancel: &CancelToken,
) -> Seen {
    let (clock, wait) = (&ex.clock, ex.cfg.verify_wait);
    let Some(hands) = ex.hands.as_deref() else {
        return Seen::Unreadable;
    };
    // Поля Windows отдают перевод строки как `\r\n`, а Блокнот и Word как `\r`.
    let needle = one_break(text);
    let began = clock.now();
    let mut deadline = began.saturating_add(wait);
    let mut length = None;
    loop {
        match hands.focused_value() {
            Ok(Some(value)) if one_break(&value).contains(&needle) => return Seen::Present,
            Ok(Some(value)) => {
                if length.is_some_and(|seen| value.len() > seen) {
                    let limit = began.saturating_add(READ_LIMIT);
                    deadline = clock.now().saturating_add(wait).min(limit.max(deadline));
                }
                length = Some(value.len());
            }
            Ok(None) | Err(_) => return Seen::Unreadable,
        }
        // После «стоп» читать дальше незачем: набрано, а проверить не успели.
        if cancel.is_cancelled() {
            return Seen::Unreadable;
        }
        if clock.now() >= deadline {
            return Seen::Missing;
        }
        clock.sleep(ex.cfg.poll_every);
    }
}

/// Набрать текст в окно, уже проверенное [`typing_refusal`]. Где `Enter` отправляет (переписка,
/// почта, чат в браузере, неузнанная программа), новая строка идёт как Shift+Enter: отправляет
/// хозяин сам.
pub(crate) fn type_into<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    window: WindowRef,
    text: &str,
) -> Result<(), DesktopError> {
    if text.contains('\n') && enter_sends(&ex.desktop, window) {
        ex.desktop.type_unsent(text)
    } else {
        ex.desktop.type_text(text)
    }
}

/// Отправляет ли `Enter` в этом окне: переписка, почта, браузер, консоль, неузнанная программа.
pub(super) fn enter_sends<D: Desktop>(desktop: &D, window: WindowRef) -> bool {
    let app = desktop.observe(window).ok().map(|s| s.app);
    let exe = desktop.window_exe(window).ok().flatten();
    let sends = |name: Option<&str>| name.is_none_or(alfred_app_maps::enter_sends);
    sends(app.as_ref().map(AppId::as_str)) || sends(exe.as_deref())
}

/// Выполнить `TypeText`.
pub(crate) fn type_text<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    text: &str,
    cancel: &CancelToken,
) -> ActionOutcome {
    if cancel.is_cancelled() {
        return cancelled_before();
    }
    if text.is_empty() {
        return ActionOutcome::Failed(FailReason::NotFound);
    }
    if let Some(o) = crate::ui_ops::mine_instead(ex, req, None, text, cancel) {
        return o;
    }
    let window = match resolve_window(ex, None) {
        Ok(w) => w,
        Err(o) => return o,
    };
    let owner = matches!(req.origin, alfred_domain::Origin::Owner { .. });
    if let Err(refused) = place_ready(ex, window, (text, owner), cancel) {
        return refused;
    }
    if let Some(known) = ex.sent_before(req, window, text, cancel) {
        return known;
    }
    if let Err(e) = ex.log.begin(req) {
        return not_logged(&e);
    }
    let paper = clean_sheet(ex, window, cancel).and_then(|paper| match paper {
        Paper::Same => Ok(window),
        Paper::New(sheet) => place_ready(ex, sheet, (text, owner), cancel).map(|()| sheet),
    });
    let outcome = match paper.map(|sheet| (sheet, type_into(ex, sheet, text))) {
        Err(refused) => refused,
        Ok((_, Err(e))) => fail(&e),
        Ok((sheet, Ok(()))) => ex.sent(req, sheet, text, cancel),
    };
    ex.log.finish(req.id, &outcome);
    outcome
}

/// Готово ли место набора. `SendInput` идёт в то, что впереди в момент набора: окно могло смениться
/// после выбора цели (чужое окно, терминал, диалог «Выполнить», поле пароля). Проверяем прямо перед
/// набором, а если ввод пришлось вернуть с кнопки в текст, то и новое место.
fn place_ready<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    window: WindowRef,
    (text, owner): (&str, bool),
    cancel: &CancelToken,
) -> Result<(), ActionOutcome> {
    let refusal =
        typing_refusal(ex, window, text, owner).or_else(|| {
            match input_home::before_typing(ex, window, cancel) {
                Home::Same => None,
                Home::Back => typing_refusal(ex, window, text, owner),
                Home::Lost(why) => Some(why),
            }
        });
    refusal.map_or(Ok(()), |why| {
        Err(ActionOutcome::Failed(FailReason::LaunchFailed {
            detail: why.to_owned(),
        }))
    })
}

/// Программы-консоли: набранный туда текст с переводом строки выполняется как команда.
pub(super) const TERMINAL_EXES: &[&str] = &[
    "powershell.exe",
    "powershell_ise.exe",
    "pwsh.exe",
    "cmd.exe",
    "wt.exe",
    "windowsterminal.exe",
    "conhost.exe",
    "openconsole.exe",
    "bash.exe",
    "wsl.exe",
    "wslhost.exe",
    "mintty.exe",
    "alacritty.exe",
    "wezterm.exe",
    "wezterm-gui.exe",
    "putty.exe",
    "kitty.exe",
    "tabby.exe",
    "hyper.exe",
    "warp.exe",
];

/// Почему сюда печатать нельзя. `None` - можно. Диалог «Выполнить» (вопрос от
/// explorer.exe, на любом языке Windows) закрыт всегда. Консоль закрыта для переводов строки и для всего, что
/// не сказал сам хозяин: одна строка без Enter туда допустима только от него. Многострочный
/// текст в документы печатается как обычно.
pub(crate) fn exe_refusal(
    exe: Option<&str>,
    dialog: bool,
    text: &str,
    owner: bool,
) -> Option<&'static str> {
    let exe = exe?.rsplit(['\\', '/']).next()?.to_lowercase();
    if exe == "explorer.exe" && dialog {
        return Some("в диалог «Выполнить» не печатаю");
    }
    // `Enter` в Проводнике открывает выбранное или закрепляет новое имя файла.
    if exe == "explorer.exe" && text.contains(['\n', '\r']) {
        return Some("в Проводник несколько строк не печатаю");
    }
    if TERMINAL_EXES.contains(&exe.as_str()) {
        let multiline = text.contains(['\n', '\r']);
        if multiline || !owner {
            return Some(CONSOLE);
        }
    }
    None
}

/// Отказ в консоли, отдельной и внутри редактора кода.
const CONSOLE: &str = "в консоль не печатаю";

/// Отказ, когда место набора не прочитать.
pub(crate) const BLIND: &str = "не вижу, куда печатаю";

/// Отказ, когда программа не назвала место ввода. После перехода между полями или ячейками это
/// бывает на мгновение.
pub(crate) const NO_FOCUS: &str = "программа не говорит, где курсор: не печатаю";

/// Почему место ввода не прочиталось. Личное окно Альфреда называет причину само: ждать, что оно
/// откроется, незачем.
fn unread(why: &DesktopError) -> &'static str {
    match why {
        DesktopError::Refused(alfred_desktop::OWN_PRIVATE) => alfred_desktop::OWN_PRIVATE,
        _ => NO_FOCUS,
    }
}

/// Столько ждём, пока программа снова назовёт место ввода.
pub(super) const FOCUS_WAIT: Duration = Duration::from_millis(1000);
pub(super) const FOCUS_POLL: Duration = Duration::from_millis(100);

/// Отказ, когда впереди уже другое окно.
pub(crate) const MOVED: &str = "окно впереди сменилось";

/// Ждёт ли программа ответа на вопрос. Не прочитать — считаем, что ждёт.
pub(crate) fn asks<D: Desktop>(desktop: &D, hands: &dyn UiHands) -> bool {
    !matches!(desktop.front_dialog(), Ok(None)) || !matches!(hands.dialog_in_focus(), Ok(None))
}

/// То же об окне дела `window`: программа, чьё главное окно само построено как диалог («Таблица
/// символов»), вопроса не задаёт, в нём и работают. На что соглашаются его кнопки, решает
/// `question::vet`.
pub(crate) fn asks_in<D: Desktop>(desktop: &D, hands: &dyn UiHands, window: WindowRef) -> bool {
    let own = matches!(desktop.front_dialog(), Ok(Some(front)) if front == window)
        && desktop.stands_alone(window);
    !own && asks(desktop, hands)
}

/// Отказ у вопроса, где `Enter` может согласиться на опасное.
pub(super) const QUESTION: &str = "программа спрашивает, Enter здесь не нажимаю";

/// Может ли `Enter` ответить на вопрос программы опасным «да». Кнопку по умолчанию программа не
/// называет, поэтому хватает любой опасной кнопки или надписи («Удалить файл?» с кнопкой «Да»).
/// Вопрос, в котором не видно ни одной кнопки, тоже закрыт: неизвестно, что нажмётся.
pub(super) fn question_refusal<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    dialog: Option<WindowRef>,
) -> Option<&'static str> {
    let Some(hands) = ex.hands.as_deref() else {
        return dialog.map(|_| BLIND);
    };
    let risky = |name: &str| found_risk(name, false) != Reversibility::Reversible;
    let danger = |items: &mut dyn Iterator<Item = (UiRole, &str)>| {
        let mut buttons = false;
        for (role, name) in items {
            buttons |= role == UiRole::Button;
            if matches!(role, UiRole::Button | UiRole::Text) && risky(name) {
                return true;
            }
        }
        !buttons
    };
    if let Some(dialog) = dialog {
        let Ok(found) = hands.find(dialog, &UiQuery::new("", None)) else {
            return Some(BLIND);
        };
        let title = ex.desktop.window_title(dialog).ok().flatten();
        if title.is_some_and(|t| risky(&t)) || danger(&mut found.iter().map(|e| (e.role, &*e.name)))
        {
            return Some(QUESTION);
        }
    }
    match hands.dialog_in_focus() {
        Err(_) => Some(BLIND),
        Ok(Some(items)) if danger(&mut items.iter().map(|e| (e.role, &*e.name))) => Some(QUESTION),
        Ok(_) => None,
    }
}

/// Окно впереди сейчас то же, что выбрали, и в него можно печатать `text`. `owner` - фразу
/// сказал сам хозяин. Потерянный на мгновение курсор ждём; после ожидания все проверки заново.
pub(crate) fn typing_refusal<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    window: WindowRef,
    text: &str,
    owner: bool,
) -> Option<&'static str> {
    let began = ex.clock.now();
    loop {
        let refusal = refusal_now(ex, window, text, owner);
        if refusal != Some(NO_FOCUS) || ex.clock.now().saturating_sub(began) >= FOCUS_WAIT {
            return refusal;
        }
        ex.clock.sleep(FOCUS_POLL);
    }
}

/// Команды правки, которые в Проводнике двигают и возвращают файлы хозяина.
const FILE_EDITS: [&str; 4] = ["undo", "redo", "cut", "paste"];

/// Почему клавиши команды `command` по слову мозга сюда слать нельзя: в консоли `Ctrl+C` обрывает
/// чужую работу, а вставка запускает команду; в Проводнике `Ctrl+Z` откатывает дела с файлами.
pub(crate) fn command_refusal<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    window: WindowRef,
    command: &str,
) -> Option<&'static str> {
    let (Ok(Some(exe)), Ok(dialog)) = (ex.desktop.window_exe(window), ex.desktop.front_dialog())
    else {
        return Some(BLIND);
    };
    if let Some(why) = exe_refusal(Some(&exe), dialog.is_some(), "", false) {
        return Some(why);
    }
    let name = exe.rsplit(['\\', '/']).next().unwrap_or(&exe);
    if name.eq_ignore_ascii_case("explorer.exe") && FILE_EDITS.contains(&command) {
        return Some("файлы в Проводнике так не трогаю, попросите прямо");
    }
    let hands = ex.hands.as_deref()?;
    // Терминал внутри редактора кода по имени программы не узнать, он называет себя сам.
    // «Отменить» там Ctrl+Z: оболочка WSL приостанавливает им работающую программу.
    if ["copy", "cut", "paste", "undo"].contains(&command) {
        match hands.focused_element() {
            Ok(Some(f)) if in_terminal(&f.name) => return Some("в терминал команд не даю"),
            Ok(_) => {}
            Err(e) => return Some(unread(&e)),
        }
    }
    match hands.focused_is_password() {
        Ok(true) => Some("в поле пароля команд не даю"),
        Err(e) if command == "paste" => Some(unread(&e)),
        _ => None,
    }
}

/// «Terminal 1, bash», «Терминал 2, pwsh»: так называется ввод терминала у редакторов кода.
fn in_terminal(name: &str) -> bool {
    let name = name.trim_start().to_lowercase();
    name.starts_with("terminal") || name.starts_with("терминал")
}

pub(super) fn refusal_now<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    window: WindowRef,
    text: &str,
    owner: bool,
) -> Option<&'static str> {
    match ex.desktop.foreground() {
        Ok(Some(w)) if w == window => {}
        _ => return Some(MOVED),
    }
    // Не узнали программу или окно Проводника: отказ, как и с непрочитанным фокусом.
    let Ok(Some(exe)) = ex.desktop.window_exe(window) else {
        return Some(BLIND);
    };
    let Ok(dialog) = ex.desktop.front_dialog() else {
        return Some(BLIND);
    };
    if let Some(why) = exe_refusal(Some(&exe), dialog.is_some(), text, owner)
        .or_else(|| super::game_refusal(ex, window))
    {
        return Some(why);
    }
    // Перевод строки это тот же `Enter`: в вопросе он нажал бы кнопку.
    if text.contains('\n')
        && let Some(why) = question_refusal(ex, dialog)
    {
        return Some(why);
    }
    // Терминал внутри редактора кода: правило то же, что у отдельной консоли.
    if let Some(hands) = ex.hands.as_deref()
        && (!owner || text.contains(['\n', '\r']))
    {
        match hands.focused_element() {
            Ok(Some(f)) if in_terminal(&f.name) => return Some(CONSOLE),
            Ok(_) => {}
            Err(e) => return Some(unread(&e)),
        }
    }
    match ex.hands.as_deref().map(UiHands::focused_is_password) {
        Some(Ok(true)) => Some("в поле пароля не печатаю"),
        // Не удалось прочитать фокус: отказ, а не набор вслепую.
        Some(Err(e)) => Some(unread(&e)),
        // Вопросы выше ждут занятую программу до секунд: хозяин мог уйти в другое окно.
        _ => (ex.desktop.foreground().ok().flatten() != Some(window)).then_some(MOVED),
    }
}
