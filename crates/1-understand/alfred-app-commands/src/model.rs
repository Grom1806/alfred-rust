/// Один шаг команды.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Сочетания клавиш: одно (`ctrl+s`) или цепочка через пробел (`ctrl+k s`).
    Keys(Box<str>),
    /// Набрать текст; `{arg}` заменяется аргументом команды.
    Type(Box<str>),
    /// Нажать элемент окна по видимому имени (UI Automation).
    Ui(Box<str>),
    /// Подождать, мс (программа открывает палитру или диалог).
    Wait(u16),
    /// Подождать, пока в фокусе появится новое поле ввода (палитра открылась), но не дольше
    /// чем столько мс: если программа фокус не отдаёт, ждём весь срок, как при `Wait`.
    WaitInput(u16),
}

/// Меню «Файл»: команды там вперемешку с именами недавних документов.
#[must_use]
pub fn file_menu(name: &str) -> bool {
    let name = name.replace('&', "").to_lowercase();
    ["файл", "file", "datei"].contains(&name.trim())
}

/// Какой аргумент берёт команда.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArgKind {
    /// Без аргумента.
    None,
    /// Число (номер строки): только цифры, до шести.
    Number,
    /// Короткий текст без управляющих знаков.
    Text,
}

/// Предел длины текстового аргумента.
const MAX_ARG_CHARS: usize = 200;

impl ArgKind {
    /// Годен ли аргумент для этого вида.
    #[must_use]
    pub fn accepts(self, arg: Option<&str>) -> bool {
        match (self, arg) {
            (Self::None, None) => true,
            (Self::Number, Some(a)) => {
                !a.is_empty() && a.len() <= 6 && a.bytes().all(|b| b.is_ascii_digit())
            }
            (Self::Text, Some(a)) => {
                let n = a.chars().count();
                n > 0 && n <= MAX_ARG_CHARS && !a.chars().any(char::is_control)
            }
            _ => false,
        }
    }
}

/// Именованная команда программы.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    /// Короткое имя (`save`, `go_line`): одно и то же дело зовётся одинаково во всех пакетах.
    pub id: Box<str>,
    /// Фразы хозяина, свёрнутые ([`crate::fold`]).
    pub phrases: Box<[Box<str>]>,
    /// Что выполнить, по порядку.
    pub steps: Box<[Step]>,
    /// Аргумент.
    pub arg: ArgKind,
    /// После шагов ожидается диалог (открыть, экспорт): по нему доказательство «диалог открылся».
    pub dialog: bool,
    /// Имя пункта меню: если в карте программы, выученной у хозяина, есть пункт с таким именем и
    /// клавишей, берётся клавиша хозяина.
    pub menu: Option<Box<str>>,
    /// Сочетание не сверено с официальной таблицей программы.
    pub unverified: bool,
    /// Только по словам хозяина: мозг её не видит и сам не нажмёт («обнови страницу» стирает
    /// набранное в форме, вернуть нельзя).
    pub owner_only: bool,
}

impl Command {
    /// Нажимает ли команда пункт внутри меню «Файл»: её фраза может быть именем документа.
    #[must_use]
    pub fn inside_file_menu(&self) -> bool {
        let mut names = self.steps.iter().filter_map(|s| match s {
            Step::Ui(name) => Some(&**name),
            _ => None,
        });
        names.any(file_menu) && names.next().is_some()
    }
}

/// Пакет одной программы.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pack {
    /// Ключ программы (`vscode`, `premiere`).
    pub app: Box<str>,
    /// Название для ответов.
    pub name: Box<str>,
    /// Имена исполняемых файлов строчными (`code.exe`).
    pub exes: Box<[Box<str>]>,
    /// Слова хозяина, свёрнутые («vs code», «премьере»).
    pub aliases: Box<[Box<str>]>,
    /// Откуда сверены сочетания.
    pub source: Box<str>,
    /// Команды (с унаследованными).
    pub commands: Vec<Command>,
}

impl Pack {
    /// Команда по `id`.
    #[must_use]
    pub fn command(&self, id: &str) -> Option<&Command> {
        self.commands.iter().find(|c| &*c.id == id)
    }

    /// Компактный список команд для подсказки мозгу: `save, go_line <number>, find <text>`.
    #[must_use]
    pub fn ids_line(&self) -> String {
        let mut out = String::new();
        for c in self.commands.iter().filter(|c| !c.owner_only) {
            if !out.is_empty() {
                out.push_str(", ");
            }
            out.push_str(&c.id);
            match c.arg {
                ArgKind::None => {}
                ArgKind::Number => out.push_str(" <number>"),
                ArgKind::Text => out.push_str(" <text>"),
            }
        }
        out
    }
}
