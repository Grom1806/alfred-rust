//! Настройки исполнителя.

use std::time::Duration;

/// Сроки исполнителя. Значения по умолчанию подходят для обычного рабочего стола.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExecConfig {
    /// Сколько ждать появления окна после запуска, пока неизвестно, что программа ещё идёт.
    pub window_timeout: Duration,
    /// Общий предел ожидания окна, пока запущенный процесс жив.
    pub launch_limit: Duration,
    /// Сколько ждать окно, если запущенный процесс уже вышел: программы из Магазина открывает
    /// посредник, а само окно приходит позже (Калькулятор на холодную, замер 22.12: 5 с).
    pub handoff_limit: Duration,
    /// Сколько ждать результата закрытия, сворачивания, разворачивания и перехода.
    /// По истечении видно, что программа ждёт ответа хозяина, или действие не удалось.
    pub act_timeout: Duration,
    /// Шаг опроса окон.
    pub poll_every: Duration,
    /// Сколько успешный результат считается свежим для защиты от повтора.
    pub dedupe_window: Duration,
    /// Сколько ждать ответа на нажатие внутри программы. Дольше — «программа ещё думает»,
    /// ход не блокируется (модальный диалог держит вызов, см. `UiHands`).
    pub press_deadline: Duration,
    /// Сколько ждать появления следующего пункта меню после нажатия предыдущего.
    pub menu_wait: Duration,
    /// Сколько ждать, пока набранный текст появится в поле, которое умеет отдать значение.
    pub verify_wait: Duration,
}

impl Default for ExecConfig {
    fn default() -> Self {
        Self {
            window_timeout: Duration::from_secs(5),
            launch_limit: Duration::from_secs(30),
            handoff_limit: Duration::from_secs(15),
            act_timeout: Duration::from_secs(3),
            poll_every: Duration::from_millis(50),
            dedupe_window: Duration::from_secs(10),
            press_deadline: Duration::from_secs(2),
            menu_wait: Duration::from_secs(1),
            verify_wait: Duration::from_millis(500),
        }
    }
}
