//! Выход не дольше пары секунд. Мозг, голос и ожидание окна бросаются; начатая запись файла
//! хозяина доводится до конца, сколько бы ни заняла.

use std::sync::Once;
use std::time::Duration;

/// Сколько есть у обычного выхода, прежде чем процесс завершится, никого больше не ожидая.
pub(crate) const GRACE: Duration = Duration::from_secs(2);

/// Начатое дело кончилось уже после срока: столько есть на журнал.
const TAIL: Duration = Duration::from_millis(500);

/// Начать выход: новых дел больше нет, а через `grace` процесс завершится, даже если кто-то ещё
/// ждёт. Второй зов ничего не меняет.
pub(crate) fn begin(grace: Duration) {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        alfred_exec::leave();
        let _ = std::thread::Builder::new()
            .name("alfred-leave".into())
            .spawn(move || {
                std::thread::sleep(grace);
                if alfred_exec::unfinished() {
                    eprintln!("дописываю начатое и закрываюсь");
                    while alfred_exec::unfinished() {
                        std::thread::sleep(Duration::from_millis(20));
                    }
                    std::thread::sleep(TAIL);
                }
                #[cfg(windows)]
                alfred_office::forget();
                // Код обычного выхода: сторож падением это не считает.
                std::process::exit(0);
            });
    });
}
