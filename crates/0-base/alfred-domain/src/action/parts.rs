//! Части действий: команда пакета, точка листа, поле, новый файл, операция с окном.

use serde::{Deserialize, Serialize};

use super::Reversibility;
use crate::Target;

#[cfg(doc)]
use super::ActionKind;

/// Команда пакета программы (см. [`ActionKind::AppCommand`]).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AppCmd {
    /// Программа по ключу пакета (`vscode`); `None` — окно впереди.
    pub app: Option<Box<str>>,
    /// Короткое имя команды (`save`).
    pub command: Box<str>,
    /// Аргумент (номер строки, адрес ячейки); текст хозяина, в журнал не идёт.
    pub arg: Option<Target>,
    /// Что защита думает о команде: у команд встроенных пакетов всегда обратимо, у выученных —
    /// по словам самой команды («удалить», «оплатить»).
    #[serde(default)]
    pub risk: Reversibility,
}

/// Точек в пути по листу.
pub const DRAG_POINTS: usize = 16;

/// Точка листа в тысячных долях его ширины и высоты, от левого верхнего угла.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SheetPoint {
    /// По горизонтали, 0..=1000.
    pub x: u16,
    /// По вертикали, 0..=1000.
    pub y: u16,
}

/// Что делает мышь (см. [`ActionKind::Mouse`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MouseDo {
    /// Щелчок левой.
    Click,
    /// Двойной щелчок.
    Double,
    /// Щелчок правой.
    Right,
    /// Нажать, провести по точкам и отпустить.
    Drag,
    /// Только навести.
    Hover,
    /// Колесо: столько щелчков, вниз со знаком минус.
    Wheel(i8),
    /// Колесо вбок, влево со знаком минус.
    Sideways(i8),
}

impl MouseDo {
    /// Только показывает другое место или подсказку: в работе хозяина ничего не меняет.
    #[must_use]
    pub const fn only_looks(self) -> bool {
        matches!(self, Self::Hover | Self::Wheel(_) | Self::Sideways(_))
    }
}

/// Клавиши, которые держат нажатыми, пока работает мышь.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Held {
    /// `Ctrl`: добавить к выделенному, скопировать протяжкой.
    pub ctrl: bool,
    /// `Shift`: выделить подряд, сохранить пропорции.
    pub shift: bool,
    /// `Alt`: своё у каждой программы.
    pub alt: bool,
}

/// Мышь по снимку окна (см. [`ActionKind::Mouse`]).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MouseAct {
    /// Что сделать.
    pub act: MouseDo,
    /// С какими клавишами.
    pub held: Held,
    /// Точки того снимка, в тысячных окна: одна, а у протяжки от двух до [`DRAG_POINTS`]. Пусто:
    /// место это номер `mark`, а без него элемент с именем `what`.
    pub path: Box<[SheetPoint]>,
    /// Номер с ярлыка на снимке: точнее, чем точка на глаз.
    pub mark: Option<u16>,
    /// Что там, словами мозга. По ним судится риск, как по имени кнопки: «Отправить» спросит «да».
    pub what: Target,
}

/// Поле и записываемый в него текст (см. [`ActionKind::SetValue`]). Оба — текст хозяина.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ValueSpec {
    /// Имя поля.
    pub target: Target,
    /// Что записать.
    pub text: Target,
}

/// Правка куска открытого текста (см. [`ActionKind::EditText`]).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TextEdit {
    /// Что заменить; при [`Self::line`] слова из нужной строки. Пусто: [`Self::adds`].
    pub find: Target,
    /// Что поставить вместо; пусто - убрать.
    pub with: Target,
    /// Вся строка, где эти слова, а не они одни.
    pub line: bool,
    /// Какое место по счёту, когда их несколько; `None` - оно должно быть одно.
    pub nth: Option<u16>,
}

impl TextEdit {
    /// Дописать новыми строками в конец открытого текста, где бы ни стоял курсор.
    #[must_use]
    pub fn at_the_end(text: &str) -> Self {
        Self {
            find: Target::new(""),
            with: Target::new(text),
            line: false,
            nth: None,
        }
    }

    /// Ничего не заменяет, только дописывает в конец: своего места в тексте у него нет.
    #[must_use]
    pub fn adds(&self) -> bool {
        self.find.as_str().is_empty()
    }
}

/// Новый текстовый файл (см. [`ActionKind::WriteFile`]). Всё это текст хозяина.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct NewFile {
    /// Имя; без расширения будет `.txt`.
    pub name: Target,
    /// Где: известная папка словами хозяина; пусто - как у [`ActionKind::CreateFolder`];
    /// [`NewFile::END`] и [`NewFile::TOP`]: файл уже есть, текст ложится в его конец или начало.
    pub folder: Target,
    /// Что записать, строки через перевод строки; [`NewFile::OPEN`]: то, что открыто.
    pub text: Target,
}

impl NewFile {
    /// Вместо текста: весь открытый перед хозяином текст, как есть. Его пишет код, а не мозг.
    pub const OPEN: &str = "[open]";
    /// Вместо папки: дописать в конец готового файла. Папки с таким именем в Windows не бывает.
    pub const END: &str = ">>";
    /// То же, но первой строкой.
    pub const TOP: &str = "<<";

    /// Дописать ли в готовый файл, а не создать новый.
    #[must_use]
    pub fn appends(&self) -> bool {
        self.folder.as_str() == Self::END || self.on_top()
    }

    /// Дописать ли в самое начало готового файла.
    #[must_use]
    pub fn on_top(&self) -> bool {
        self.folder.as_str() == Self::TOP
    }
}

/// Одно и то же с каждым файлом папки (см. [`ActionKind::EachFile`]).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct EachRule {
    /// Какая папка: словами хозяина; `here` или пусто - открытая в Проводнике.
    pub folder: Target,
    /// Какие файлы: виды, `*.jpg`, слова имени, `older 30d`; пусто - все.
    pub which: Target,
    /// Что с ними сделать.
    pub work: EachWork,
}

/// Что сделать с каждым файлом. Образец это слова хозяина и `{name}`, `{n:3}`, `{taken:YYYY-MM}`,
/// `{modified:…}`, `{name:что>чем}`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EachWork {
    /// Перенести в папку по образцу.
    Move(Target),
    /// Скопировать в папку по образцу.
    Copy(Target),
    /// Дать имя по образцу; расширение остаётся.
    Rename(Target),
    /// Собрать одну таблицу: строка на документ.
    Table {
        /// Имя новой книги.
        name: Target,
        /// Название столбца и подпись, за которой в документе стоит значение.
        columns: Box<[(Target, Target)]>,
    },
    /// Убрать в Корзину. `None`: только посчитать, а «да» хозяина разрешит ровно посчитанное.
    Recycle(Option<BinSet>),
}

/// Посчитанное для Корзины, о чём спросили хозяина.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BinSet {
    /// Номер счёта: сам список помнят руки, имён здесь нет.
    pub id: u32,
    /// Сколько файлов.
    pub files: usize,
    /// Сколько байт.
    pub bytes: u64,
}

impl EachRule {
    /// Посчитано и ждёт согласия или уже получило его.
    #[must_use]
    pub const fn binning(&self) -> Option<BinSet> {
        match self.work {
            EachWork::Recycle(set) => set,
            _ => None,
        }
    }

    /// Только посчитать, что ушло бы в Корзину.
    #[must_use]
    pub const fn counts_only(&self) -> bool {
        matches!(self.work, EachWork::Recycle(None))
    }
}

/// Дело с PDF (см. [`ActionKind::Pdf`]). Файлы названы словами хозяина; пусто или `here` - тот, что
/// открыт перед ним, а в Проводнике выделенный.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PdfOp {
    /// Прочитать текст, чтобы ответить о нём.
    Read {
        /// Какой файл.
        file: Target,
    },
    /// Собрать новый PDF из файлов, фотографий и папок с фотографиями.
    Join {
        /// Из чего, по порядку; `selected` - выделенное в Проводнике.
        files: Box<[Target]>,
        /// Имя нового файла; пусто - по первому.
        name: Target,
    },
    /// Новый PDF из страниц другого.
    Pages {
        /// Какой файл.
        file: Target,
        /// Какие страницы: `2-5,8`, `last`.
        pages: Target,
        /// Взять все, кроме них.
        drop: bool,
        /// Имя нового файла; пусто - по исходному.
        name: Target,
    },
}

impl PdfOp {
    /// Речь о файле, который сейчас перед хозяином.
    #[must_use]
    pub fn here(file: &Target) -> bool {
        let file = file.as_str().trim();
        ["", "here", "selected"]
            .iter()
            .any(|w| file.eq_ignore_ascii_case(w))
    }

    /// Файлы дела.
    #[must_use]
    pub fn files(&self) -> &[Target] {
        match self {
            Self::Read { file } | Self::Pages { file, .. } => std::slice::from_ref(file),
            Self::Join { files, .. } => files,
        }
    }
}

/// Что делать с окном впереди.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FrontOp {
    /// Свернуть.
    Minimize,
    /// Развернуть на весь экран.
    Maximize,
    /// Вернуть обычный размер из свёрнутого или развёрнутого.
    Restore,
    /// Закрыть мягко: программа сама спросит про несохранённое.
    Close,
    /// Левая половина экрана.
    Left,
    /// Правая половина экрана.
    Right,
    /// На другой экран: с того, где окно стоит.
    OtherScreen,
    /// На основной экран.
    MainScreen,
    /// На второй экран.
    SecondScreen,
    /// Меньше, чем сейчас.
    Smaller,
    /// Больше, чем сейчас.
    Larger,
    /// Справа, а слева то окно, что было впереди до него.
    Beside,
}
