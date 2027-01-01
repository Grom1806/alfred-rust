//! Консоль: строка, которую набирают, не показывая её на экране, и просьба закрыться.

use std::io;
use std::sync::OnceLock;
use std::time::Duration;

use ::windows::Win32::Foundation::{FALSE, HANDLE, TRUE};
use ::windows::Win32::System::Console::{
    CONSOLE_MODE, CTRL_BREAK_EVENT, CTRL_C_EVENT, ENABLE_ECHO_INPUT, GetConsoleMode, GetStdHandle,
    STD_INPUT_HANDLE, SetConsoleCtrlHandler, SetConsoleMode,
};
use ::windows::core::BOOL;

/// Возвращает показ набранного, как бы ни кончилось чтение.
struct Shown {
    input: HANDLE,
    mode: CONSOLE_MODE,
}

impl Drop for Shown {
    fn drop(&mut self) {
        // SAFETY: ручка стандартного ввода живёт, пока жив процесс.
        let _ = unsafe { SetConsoleMode(self.input, self.mode) };
    }
}

/// Прочитать строку консоли, не показывая её на экране: для ключей.
///
/// # Errors
/// Ввод не консоль или закрыт.
pub fn hidden_line() -> io::Result<String> {
    let not_console = |_| io::Error::from(io::ErrorKind::Unsupported);
    // SAFETY: функция ничего не требует; ручка принадлежит процессу и не закрывается.
    let input = unsafe { GetStdHandle(STD_INPUT_HANDLE) }.map_err(not_console)?;
    let mut mode = CONSOLE_MODE::default();
    // SAFETY: `mode` допустимое место для ответа.
    unsafe { GetConsoleMode(input, &raw mut mode) }.map_err(not_console)?;
    let _shown = Shown { input, mode };
    // SAFETY: та же ручка; меняется лишь показ набранного.
    unsafe { SetConsoleMode(input, CONSOLE_MODE(mode.0 & !ENABLE_ECHO_INPUT.0)) }
        .map_err(not_console)?;
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    Ok(line)
}

/// Кого звать, когда консоль закрывают.
static CLOSING: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

/// Звать `asked`, когда нажали Ctrl+C, закрыли окно консоли или выходят из Windows. Процесс
/// завершает сам Альфред, но закрытое окно ждёт его не дольше пяти секунд: это срок Windows.
pub fn on_close(asked: impl Fn() + Send + Sync + 'static) {
    if CLOSING.set(Box::new(asked)).is_ok() {
        // SAFETY: обработчик это обычная функция, она живёт вместе с процессом.
        let _ = unsafe { SetConsoleCtrlHandler(Some(closing), true) };
    }
}

/// Система зовёт его в своём потоке.
unsafe extern "system" fn closing(event: u32) -> BOOL {
    let Some(asked) = CLOSING.get() else {
        return FALSE;
    };
    asked();
    if [CTRL_C_EVENT, CTRL_BREAK_EVENT].contains(&event) {
        return TRUE;
    }
    // С ответом Windows завершит процесс сразу, а начатое ещё дописывается.
    loop {
        std::thread::sleep(Duration::from_secs(1));
    }
}
