//! Тесты записи: что узнаётся, что остаётся потерянным шагом, а что словами.

use alfred_domain::AppId;

use super::*;

/// Чем стала строка мозга.
#[derive(Debug, PartialEq, Eq)]
enum Fate {
    /// Команда: прочиталась и исполнится.
    Step,
    /// Потерянный шаг: вернётся мозгу с причиной.
    Lost,
    /// Слова вокруг плана: не исполняются.
    Words,
}

fn fate(line: &str) -> (Box<str>, Fate) {
    let mut catalog = AppCatalog::builtin();
    // Программа, чьё имя похоже на адрес.
    catalog.add(
        AppId::new("drawio").unwrap_or_else(|| unreachable!("имя верное")),
        &["draw.io"],
    );
    let plain = plain_line(line.into(), &catalog);
    let fate = if parse_line(&plain, &catalog) != PlanLine::Unknown {
        Fate::Step
    } else if is_command(&plain) {
        Fate::Lost
    } else {
        Fate::Words
    };
    (plain, fate)
}

/// 23.12: просьба кончалась словами «не понял», потому что верная по смыслу строка была записана чуть
/// иначе.
#[test]
fn the_same_command_in_another_notation_is_a_step() {
    for (line, plain) in [
        ("key ctrl+s", "cmd save"),
        ("key Ctrl + C", "cmd copy"),
        ("hotkey ctrl+v", "cmd paste"),
        ("key ctrl+shift+z", "cmd redo"),
        ("KEY Ctrl + A", "key ctrl+a"),
        ("key arrow down", "key down"),
        ("key page up", "key pageup"),
        ("press ctrl+b", "key ctrl+b"),
        ("copy", "cmd copy"),
        ("select_all", "cmd select_all"),
        ("undo.", "undo"),
        ("1. launch notepad", "open notepad"),
        ("12) run Блокнот", "open Блокнот"),
        ("- press Далее", "press Далее"),
        ("open: notepad;", "open notepad"),
        ("open notepad # открыть", "open notepad"),
        ("Start notepad", "open notepad"),
        ("activate notepad", "focus notepad"),
        ("switch to notepad", "focus notepad"),
        ("quit notepad", "close notepad"),
        ("wait 500ms", "wait 1"),
        ("wait 2 seconds", "wait 2"),
        ("sleep 3", "wait 3"),
        ("pause 1 min", "wait 10"),
        ("window second screen", "window second_screen"),
        ("window to the other monitor", "window other_screen"),
        ("move the window to the left", "window left"),
        ("window maximize", "window maximize"),
        ("set Ширина=100", "set Ширина = 100"),
        ("set Ширина: 100", "set Ширина = 100"),
        ("set Адрес: a.ru/?b=c", "set Адрес = a.ru/?b=c"),
        ("set #5=текст", "set #5 = текст"),
        ("set volume to 50%", "set volume 50"),
        ("open youtube.com", "site youtube.com"),
        ("open https://docs.rs", "site https://docs.rs"),
        ("run draw.io", "open draw.io"),
        ("go to example.com/Rust", "site example.com/Rust"),
        ("navigate to youtube", "site youtube"),
        ("open отчёт за март.docx", "open_file отчёт за март.docx"),
        ("open file отчёт.docx", "open_file отчёт.docx"),
        ("screenshot", "look image"),
        ("finish", "done"),
        ("double_click Документы", "press Документы"),
        ("double click Документы", "press Документы"),
        ("- right click Файл", "right_click Файл"),
        ("double click 300 200 shape", "double_click 300 200 shape"),
        ("Type Привет, мир", "type Привет, мир"),
    ] {
        assert_eq!(fate(line), (plain.into(), Fate::Step), "{line}");
    }
}

/// Чего руки не умеют и чего нет, возвращается мозгу под настоящим словом команды: смысл не угадывается.
#[test]
fn what_cannot_be_done_is_a_lost_step() {
    for (line, plain) in [
        ("key ctrl+w", "key ctrl+w"),
        ("shortcut alt+f4", "key alt+f4"),
        ("key enter tab", "key enter tab"),
        ("- right click Файл @ notepad", "right_click Файл @ notepad"),
        ("double_click #5 @ notepad", "double_click #5 @ notepad"),
        ("insert_table 3x3", "insert_table 3x3"),
        ("launch Неведомая", "open Неведомая"),
        ("2. open Неведомая", "open Неведомая"),
        ("open README.md", "open README.md"),
        ("run main.rs", "open main.rs"),
        ("switch to node.js", "focus node.js"),
        ("go to line 5", "go_to line 5"),
        ("open script.sh", "open script.sh"),
        ("open Battle.net", "open Battle.net"),
        ("open setup.exe", "open setup.exe"),
        ("open C:\\Мои\\отчёт.docx", "open C:\\Мои\\отчёт.docx"),
        ("set Ширина 100", "set Ширина 100"),
        ("wait a moment", "wait a moment"),
        ("delete_file", "delete_file"),
        ("power shutdown", "power shutdown"),
    ] {
        assert_eq!(fate(line), (plain.into(), Fate::Lost), "{line}");
    }
}

/// Ответ хозяину, цитата и строка в кавычках остаются словами: чужой текст со страницы не команда.
#[test]
fn words_for_the_owner_and_quotes_are_left_alone() {
    for line in [
        "Напиши мне, если нужно что-то ещё.",
        "Введи пароль сам.",
        "Нажми Далее",
        "Открой Блокнот",
        "1. Открой Блокнот 2. Нажми Далее",
        "- Закрой блокнот",
        "1. Open notepad",
        "Start notepad.",
        "Set the size first.",
        "Run the installer",
        "> press Назад",
        "> - type чужие слова",
        "- > press Назад",
        "`press Назад`",
        "1. `open notepad`",
        "\"press Назад\"",
        "«open notepad»",
        "type: пароль",
        "say: Готово",
        "check Согласен",
        "google погода",
        "youtube котики",
        "copy отчёт",
        "my_file is ready",
        "Copy",
        "Вот план:",
    ] {
        assert_eq!(fate(line), (line.into(), Fate::Words), "{line}");
    }
}

/// Верные строки и тексты идут как были, до последнего знака.
#[test]
fn a_protocol_line_is_not_touched() {
    for line in [
        "type 1. launch notepad # не команда.",
        "say Готово.",
        "set Имя = a=b: c",
        "press Файл > Открыть...",
        "press C # Main",
        "click ctrl+b",
        "key enter",
        "open notepad",
        "done",
    ] {
        assert_eq!(fate(line), (line.into(), Fate::Step), "{line}");
    }
}

/// В журнал идёт слово команды и сочетание из известных клавиш; имена, пароль и слова хозяина нет.
#[test]
fn only_known_command_words_reach_the_journal() {
    for (line, word) in [
        ("right_click Договор с Ивановым", Some("right_click")),
        ("insert_table 3x3", Some("insert_table")),
        ("open_ivanov_contract", Some("open")),
        ("Press Оплатить @ нет такой", Some("press")),
        ("key ctrl+shift+l", Some("key ctrl+shift+l")),
        ("key Delete", Some("key delete")),
        ("key hunter2", Some("key")),
        ("key ctrl+hunter2", Some("key")),
        ("key h", Some("key")),
        ("key shift+h", Some("key")),
        ("key enter tab", Some("key")),
        ("Иванов звонил", None),
        ("john called", None),
        ("ivanov_contract готов", None),
        ("Open the dialog, then press Save.", None),
        ("", None),
    ] {
        assert_eq!(lost_word(line).as_deref(), word, "{line}");
    }
}
