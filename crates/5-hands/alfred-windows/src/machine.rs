//! Состояние машины для фоновых дел (дообучение слуха): простой, питание, полноэкранное окно.
//!
//! Всё неизвестное остаётся `None`: решающий отказывается от тяжёлой работы, а не гадает.
//! Вне Windows узнать нечего, и крейт отдаёт «неизвестно».

/// Снимок состояния.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MachineState {
    /// Секунд без ввода (клавиатура, мышь).
    pub idle_secs: Option<u64>,
    /// Питание от сети.
    pub on_ac: Option<bool>,
    /// Впереди окно на весь монитор (игра, видео).
    pub fullscreen: bool,
}

/// Снять состояние сейчас. Дёшево: три вызова системы, без ожидания.
#[must_use]
pub fn machine_state() -> MachineState {
    #[cfg(windows)]
    {
        MachineState {
            idle_secs: crate::sys::idle_secs(),
            on_ac: crate::sys::ac_power(),
            fullscreen: crate::sys::foreground_root().is_some_and(|w| fills_screen(w.handle)),
        }
    }
    #[cfg(not(windows))]
    {
        MachineState::default()
    }
}

/// Закрывает ли окно весь монитор, как игра или видео. Рабочий стол тоже его занимает, но он не
/// в счёт.
#[cfg(windows)]
pub(crate) fn fills_screen(handle: u64) -> bool {
    let desktop =
        crate::sys::window_class(handle).is_some_and(|c| alfred_desktop::is_desktop_surface(&c));
    !desktop && crate::sys::is_fullscreen(handle)
}

/// Метка последнего ввода: изменилась не из-за своих клавиш, значит хозяин вернулся.
#[must_use]
pub fn last_input_tick() -> Option<u32> {
    #[cfg(windows)]
    return crate::sys::last_input_tick();
    #[cfg(not(windows))]
    None
}

/// Заблокирован ли экран (или впереди защищённый стол UAC).
#[must_use]
pub fn screen_locked() -> bool {
    #[cfg(windows)]
    return !crate::sys::normal_desktop();
    #[cfg(not(windows))]
    false
}

/// Просит ли какая-то программа не гасить экран: идёт видео, показ или звонок.
#[must_use]
pub fn display_required() -> bool {
    #[cfg(windows)]
    return crate::sys::display_required();
    #[cfg(not(windows))]
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_everywhere_but_windows() {
        if !cfg!(windows) {
            assert_eq!(machine_state(), MachineState::default());
        }
    }
}
