//! Чистый лист для нового текста.
//!
//! «Открой блокнот и напиши …» просит новый текст, а Блокнот открывается с прежними вкладками, и Word
//! бывает уже открыт на документе хозяина. Набор лёг бы посреди его записи. Поэтому перед первым
//! набором в программу, которую открыла эта же просьба, смотрим, пуст ли лист. Занятый остаётся как
//! есть, а у программы просим новый её же `Ctrl+N`.
//!
//! Дописать в конец, исправить кусок и печатать там, куда уже щёлкнули или нажали, можно как раньше.

use std::time::Duration;

use alfred_desktop::{Desktop, DesktopError, FieldText, TOO_LONG, UiHands, UiQuery, UiRole};
use alfred_domain::{ActionOutcome, FailReason, LaunchRef, WindowRef};

use super::typing::{asks_in, enter_sends};
use super::{cancelled_after, same_program};
use crate::aim::Raised;
use crate::mastery::is_sheet;
use crate::services::Detail;
use crate::{CancelToken, Clock, Executor, IntentLog};

/// Сколько ждём текст поля.
const READ: Duration = Duration::from_secs(2);
/// Столько даём занятой программе ответить, что на листе.
const BUSY: Duration = Duration::from_secs(1);
/// Через столько перечитываем пустой лист только что запущенной программы: прежние вкладки Блокнот
/// возвращает чуть позже самого окна.
const RESTORED: Duration = Duration::from_millis(150);
/// Столько ждём новый лист: Word открывает под него окно.
const SHEET: Duration = Duration::from_secs(3);
/// Столько ждём, пока программа уберёт отменённый вопрос.
const CLOSED: Duration = Duration::from_millis(500);

/// Отказ, когда лист занят, а нового нет.
pub(crate) const TAKEN: &str =
    "в окне уже есть прежний текст, а чистого листа программа не дала: можно дописать в конец";

fn taken() -> ActionOutcome {
    ActionOutcome::Failed(FailReason::LaunchFailed {
        detail: TAKEN.to_owned(),
    })
}

/// Окно, куда лечь новому тексту.
pub(crate) enum Paper {
    /// Прежнее: лист чист, или в него и просили.
    Same,
    /// Новый лист в этом окне.
    New(WindowRef),
}

/// Где печатать новый текст вместо `window`. `Err`: лист занят, а нового нет; прежний не тронут.
pub(crate) fn clean_sheet<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    window: WindowRef,
    cancel: &CancelToken,
) -> Result<Paper, ActionOutcome> {
    let (Some(raised), Some(hands)) = (ex.aim.raised(), ex.hands.as_deref()) else {
        return Ok(Paper::Same);
    };
    let paper = if gives_sheets(ex, window) && written_on(ex, hands, window, raised) {
        let new = new_sheet(ex, hands, window, cancel)?;
        ex.put_detail(Detail::NewSheet);
        Paper::New(new)
    } else {
        Paper::Same
    };
    ex.aim.sheet_taken();
    Ok(paper)
}

/// Даёт ли здесь `Ctrl+N` чистый лист. В переписке и почте это новое письмо, в браузере и в
/// программах на его движке новое окно, в консоли не значит ничего.
fn gives_sheets<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    window: WindowRef,
) -> bool {
    !enter_sends(&ex.desktop, window) && !ex.browser_in(window) && !ex.on_chromium(window)
}

/// Есть ли на листе текст. Не узнать: считаем, что нет, и печатаем где стоит курсор.
fn written_on<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
    window: WindowRef,
    raised: Raised,
) -> bool {
    let until = ex.clock.now().saturating_add(BUSY);
    let mut again = raised == Raised::Launched;
    loop {
        match hands.field_text(window, READ) {
            Ok(field) if !is_blank(&field) => return is_paper(hands, window, &field),
            Ok(_) if again => {
                again = false;
                ex.clock.sleep(RESTORED);
            }
            Err(DesktopError::Refused(TOO_LONG)) => return true,
            Err(DesktopError::UiBusy) if ex.clock.now() < until => {
                ex.clock.sleep(ex.cfg.poll_every);
            }
            Ok(_) | Err(_) => return false,
        }
    }
}

fn is_blank(field: &FieldText) -> bool {
    field.text.trim().is_empty()
}

/// Лист ли это. Строка поиска или имени тоже поле с текстом, но новый лист её не очистит.
fn is_paper(hands: &dyn UiHands, window: WindowRef, field: &FieldText) -> bool {
    let document = || matches!(hands.focused_element(), Ok(Some(f)) if f.role == UiRole::Document);
    let tall = || {
        let all = hands.find(window, &UiQuery::new("", None));
        all.is_ok_and(|all| all.iter().any(|e| e.runtime_id == field.id && is_sheet(e)))
    };
    field.text.contains('\n') || document() || tall()
}

/// Попросить у программы новый лист и дождаться его. Он бывает вкладкой того же окна (Блокнот) и
/// своим окном (Word).
fn new_sheet<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
    window: WindowRef,
    cancel: &CancelToken,
) -> Result<WindowRef, ActionOutcome> {
    // Вопрос программы ещё до нашей клавиши: отвечать на него хозяину.
    if asks_in(&ex.desktop, hands, window) {
        return Err(taken());
    }
    let known = ex.desktop.windows_of(LaunchRef { pid: window.pid });
    let known = known.unwrap_or_default();
    if hands.send_keys(window, "ctrl+n").is_err() {
        return Err(taken());
    }
    let until = ex.clock.now().saturating_add(SHEET);
    loop {
        if cancel.is_cancelled() {
            return Err(cancelled_after());
        }
        // «Сохранить изменения?» вместо листа: прежний текст остаётся хозяину.
        if asked(ex, hands, window) {
            dismiss(ex, hands, window);
            return Err(taken());
        }
        let front = ex.desktop.foreground().ok().flatten();
        let ours = front.filter(|front| {
            *front == window || !known.contains(front) && same_program(&ex.desktop, window, *front)
        });
        if let Some(front) = ours
            && matches!(hands.field_text(front, READ), Ok(field) if is_blank(&field))
        {
            // Окно дела теперь это: дальше печатается в него.
            ex.settle();
            return Ok(front);
        }
        if ex.clock.now() >= until {
            return Err(taken());
        }
        ex.clock.sleep(ex.cfg.poll_every);
    }
}

/// Виден ли вопрос программы. Пока окна меняются, не читается ни то ни другое: это ещё не вопрос.
fn asked<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
    window: WindowRef,
) -> bool {
    let seen = matches!(ex.desktop.front_dialog(), Ok(Some(_)))
        || matches!(hands.dialog_in_focus(), Ok(Some(_)));
    seen && asks_in(&ex.desktop, hands, window)
}

/// Отменить вопрос, который вызвала наша клавиша, и дождаться, что он ушёл.
fn dismiss<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
    window: WindowRef,
) {
    let front = ex.desktop.foreground().ok().flatten().unwrap_or(window);
    if hands.send_keys(front, "escape").is_err() {
        return;
    }
    let until = ex.clock.now().saturating_add(CLOSED);
    while asked(ex, hands, window) && ex.clock.now() < until {
        ex.clock.sleep(ex.cfg.poll_every);
    }
}

#[cfg(test)]
mod tests;
