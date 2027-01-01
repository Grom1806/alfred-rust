//! Классы окон Windows, о которых знает код: одно место вместо повторов по крейтам.
//! Только общие системные классы (оболочка, диалоги, консоли), имён программ здесь нет.

/// Класс системных диалогов Windows. У Qt, Electron, Java и WPF класс свой.
pub const DIALOG: &str = "#32770";
/// Больше стольких системных диалогов за раз не смотрим: каждый потом читается.
pub const SYSTEM_DIALOGS: usize = 6;

/// Рабочий стол: окно на весь монитор, но не игра и не программа.
#[must_use]
pub fn is_desktop_surface(class: &str) -> bool {
    matches!(class, "Progman" | "WorkerW")
}

/// Окна оболочки (рабочий стол, панели задач) принадлежат `explorer.exe`, но окнами программы
/// не являются: их дерево UI Automation пустое или чужое, а «окно Проводника» — это
/// `CabinetWClass`, а не они.
#[must_use]
pub fn is_shell_surface(class: &str) -> bool {
    is_desktop_surface(class) || matches!(class, "Shell_TrayWnd" | "Shell_SecondaryTrayWnd")
}

/// Консоли и терминалы: закрываются без вопроса о сохранении. Узнаются по классу окна, а не
/// по названию программы.
#[must_use]
pub fn is_console(class: &str) -> bool {
    matches!(
        class,
        "ConsoleWindowClass" | "CASCADIA_HOSTING_WINDOW_CLASS" | "mintty" | "VirtualConsoleClass"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classes_are_told_apart() {
        for c in ["Progman", "WorkerW"] {
            assert!(is_desktop_surface(c) && is_shell_surface(c), "{c}");
        }
        assert!(is_shell_surface("Shell_TrayWnd") && !is_desktop_surface("Shell_TrayWnd"));
        assert!(!is_shell_surface("CabinetWClass") && !is_shell_surface("Notepad"));
        assert!(is_console("CASCADIA_HOSTING_WINDOW_CLASS") && !is_console("Notepad"));
    }
}
