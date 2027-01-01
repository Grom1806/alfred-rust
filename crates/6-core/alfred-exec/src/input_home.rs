//! Перед набором ввод должен стоять там, где пишут.
//!
//! Кнопка панели, нажатая через UI Automation, бывает забирает ввод себе, чего от щелчка мыши не
//! бывает: буквы в ней пропадают, `Enter` нажимает её ещё раз, а в открытом меню буква выполняет
//! его пункт. Поэтому перед набором ввод возвращается туда, где стоял до нажатия.

use std::time::Duration;

use alfred_desktop::{Desktop, InputAt, UiHands};
use alfred_domain::WindowRef;

use crate::hands::asks_in;
use crate::{CancelToken, Clock, Executor, IntentLog};

/// Столько `Escape` закрывают меню вместе с вложенными.
const MENU_STEPS: usize = 3;
/// Столько ждём, пока программа после `Escape` назовёт новое место ввода.
const SETTLE: Duration = Duration::from_millis(200);

/// Вернуть ввод в текст не вышло.
pub(crate) const ON_BUTTON: &str =
    "ввод стоит на кнопке, а не в тексте: поставь курсор туда, куда печатать";
/// Меню не закрылось.
pub(crate) const IN_MENU: &str =
    "открыто меню, буквы выбрали бы его пункты: закрой его клавишей escape";

/// Что стало с вводом перед набором.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Home {
    /// Он на месте, или программа о нём не говорит.
    Same,
    /// Вернулся: место новое, и проверять его надо заново.
    Back,
    /// Не вернулся: текст пропал бы или сработал бы как команда.
    Lost(&'static str),
}

/// Вернуть ввод туда, где пишут в окне `window`. Зовётся, когда печатать сюда уже можно.
pub(crate) fn before_typing<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    window: WindowRef,
    cancel: &CancelToken,
) -> Home {
    let Some(hands) = ex.hands.as_deref() else {
        return Home::Same;
    };
    let at = hands.input_at().unwrap_or_default();
    if at == InputAt::Place {
        return Home::Same;
    }
    let home = bring_home(ex, hands, window, at, cancel);
    ex.pressed.note_input(at, home);
    home
}

/// Ввод стоит в месте `at`, где не пишут: вернуть его.
fn bring_home<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
    window: WindowRef,
    mut at: InputAt,
    cancel: &CancelToken,
) -> Home {
    // В вопросе программы буква на кнопке это тоже нажатие («Н» отвечает «Нет»), а возвращать ввод
    // некуда: окно под вопросом заперто.
    if asks_in(&ex.desktop, hands, window) {
        return Home::Lost(if at == InputAt::Menu {
            IN_MENU
        } else {
            ON_BUTTON
        });
    }
    // Пока меню открыто, клавиши идут в него, где бы ни стоял ввод: сначала оно закрывается.
    for _ in 0..MENU_STEPS {
        if at != InputAt::Menu {
            break;
        }
        at = escaped(ex, hands, window, at, cancel);
    }
    let on_button = matches!(at, InputAt::Button | InputAt::Bar);
    if on_button && hands.input_back(window).unwrap_or(false) {
        at = InputAt::Place;
    }
    // На кнопке посреди окна Escape закрыл бы само окно, а печатать на ней бывает и нужно: так
    // набирают в калькуляторе.
    if at == InputAt::Bar {
        at = escaped(ex, hands, window, at, cancel);
    }
    match at {
        InputAt::Place => Home::Back,
        InputAt::Button => Home::Same,
        InputAt::Bar => Home::Lost(ON_BUTTON),
        InputAt::Menu => Home::Lost(IN_MENU),
    }
}

/// Перед клавишей после своего нажатия: `Enter` нажал бы кнопку панели ещё раз. Не вышло: клавиша
/// идёт как есть, свои сочетания программа и с кнопки понимает.
pub(crate) fn before_key<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
    window: WindowRef,
) {
    if hands.input_at() == Ok(InputAt::Bar) && !asks_in(&ex.desktop, hands, window) {
        let _ = hands.input_back(window);
    }
}

/// Один `Escape` и место ввода после него. `at`: место до него.
fn escaped<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    hands: &dyn UiHands,
    window: WindowRef,
    at: InputAt,
    cancel: &CancelToken,
) -> InputAt {
    let front = ex.desktop.foreground().ok().flatten() == Some(window);
    if cancel.is_cancelled() || !front || hands.send_keys(window, "escape").is_err() {
        return at;
    }
    let until = ex.clock.now().saturating_add(SETTLE);
    loop {
        let now = hands.input_at().unwrap_or(at);
        if now != at || ex.clock.now() >= until {
            return now;
        }
        ex.clock.sleep(ex.cfg.poll_every);
    }
}
