//! Рисование и правка открытого документа.

use alfred_domain::AppId;

use super::{FileDone, HandsError, UndoFn};
use crate::draft::DraftOf;

/// Какой файл просили вместе с правкой.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SavedAs {
    /// Снять PDF.
    Pdf,
    /// Копию под другим именем.
    Copy,
    /// Сам документ, под его же именем.
    Itself,
}

/// Чем кончилось рисование.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Drew {
    /// Вставлено в программу с этим названием («Figma», «Word»).
    Pasted(Box<str>),
    /// Клавиши вставки ушли, а картинки в окне не видно; `looked` — смотрели ли (личное не снимается).
    Unseen {
        /// Название программы.
        place: Box<str>,
        /// Снимки до и после сравнили.
        looked: bool,
    },
    /// Открыто как картинка: программы не названо.
    Opened,
    /// Хозяин назвал программу, а картинка в неё не встала: открыта отдельно.
    Apart {
        /// Название программы.
        place: Box<str>,
    },
    /// Нарисовано мышью в Paint.
    ByHand,
    /// Собрано настоящими объектами плагином Figma; `failed` — сколько операций не вышло.
    Built {
        /// Неудачные операции.
        failed: usize,
    },
    /// Создано настоящими объектами в `PowerPoint`, Word или Excel.
    Made {
        /// Название программы.
        place: Box<str>,
        /// Неудачные операции.
        failed: usize,
    },
    /// Сделано, но сверка с просьбой нашла то, что исправить не вышло.
    Short {
        /// Название программы.
        place: Box<str>,
        /// Чего не хватает, словами.
        missing: Box<str>,
    },
    /// Напрямую с Office не вышло: сделано обычным путём, хозяину об этом сказать.
    NoOffice(Box<Drew>),
    /// Сделано, но копия для «верни как было» не снялась: не обещать его.
    NoUndo(Box<Drew>),
    /// Сделано, но имя нового листа было занято: он назван иначе, хозяину об этом сказать.
    OtherName(Box<Drew>),
    /// Просили уместить на одной странице, а таблица длинная: только по ширине, об этом сказать.
    WidthOnly(Box<Drew>),
    /// Сделано, но книга открыта только для чтения: сохранить её можно под другим именем.
    ReadOnly(Box<Drew>),
    /// Правка, после которой просили и файл.
    Saved {
        /// Чем кончилась правка.
        rest: Box<Drew>,
        /// Какой файл просили.
        what: SavedAs,
        /// Куда лёг файл («на рабочий стол») или почему его нет.
        file: Result<Box<str>, Box<str>>,
    },
    /// Плагин Figma не запущен: сделано обычным путём, хозяину об этом сказать.
    NoPlugin(Box<Drew>),
    /// Просили не менять, а ответить: ответ по содержимому документа, ничего не тронуто.
    Told {
        /// Ответ.
        text: alfred_web::ForeignText,
        /// Он из таблицы хозяина или свой; текст документа и слайдов мог писать не хозяин.
        own: bool,
    },
    /// Остановлено хозяином (двинул мышь, нажал клавишу) или отменой хода.
    Stopped,
    /// Документ перечитан после дела: мозг видит, что в нём стало. `None` — дело не вышло, а
    /// выбирать есть из чего.
    Reread(Option<Box<Drew>>, Reread),
}

/// Что в открытом документе на самом деле.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reread {
    /// Изменившиеся строки или содержимое. Мозгу, вслух не звучит.
    pub text: alfred_web::ForeignText,
    /// Таблица хозяина. Текст документа и слайдов мог писать и не он.
    pub own: bool,
    /// Правка вышла, и в той же просьбе был вопрос: ответ на него, для хозяина и для мозга.
    pub answer: Option<alfred_web::ForeignText>,
}

impl Drew {
    /// Сделано ли всё, что просили, насколько это видно.
    #[must_use]
    pub fn whole(&self) -> bool {
        match self {
            Self::Built { failed } | Self::Made { failed, .. } => *failed == 0,
            Self::Short { .. } | Self::Unseen { .. } | Self::Apart { .. } | Self::Stopped => false,
            Self::NoOffice(rest)
            | Self::NoUndo(rest)
            | Self::OtherName(rest)
            | Self::WidthOnly(rest)
            | Self::ReadOnly(rest)
            | Self::NoPlugin(rest)
            | Self::Reread(Some(rest), _) => rest.whole(),
            Self::Saved { rest, file, .. } => file.is_ok() && rest.whole(),
            _ => true,
        }
    }

    /// Чего не хватает, словами.
    #[must_use]
    pub fn missing(&self) -> Option<&str> {
        match self {
            Self::Short { missing, .. } => Some(missing),
            Self::NoOffice(rest)
            | Self::NoUndo(rest)
            | Self::OtherName(rest)
            | Self::WidthOnly(rest)
            | Self::ReadOnly(rest)
            | Self::NoPlugin(rest)
            | Self::Saved { rest, .. }
            | Self::Reread(Some(rest), _) => rest.missing(),
            _ => None,
        }
    }
}

/// Рисование (`alfred-draw`): мозг даёт SVG, он рендерится и вставляется в программу. Долгое;
/// останавливается по `cancel` и по вмешательству хозяина. Готовые файлы сохраняются только
/// хозяину в «Изображения», в журнал ни SVG, ни тема не пишутся.
pub trait DrawHands: Send + Sync {
    /// Построит ли программа `app` просьбу `phrase` своими объектами, без мозга и кнопок.
    fn can_build(&self, _app: &AppId, _phrase: &str) -> bool {
        false
    }

    /// Есть ли выученный приём на `phrase` в программе `app`: тогда первый мозг не нужен.
    fn knows(&self, _app: &AppId, _phrase: &str) -> bool {
        false
    }

    /// Дешёвое «похоже на выученное» без обращения к программе: для ещё не законченной фразы.
    fn may_know(&self, _app: &AppId, _phrase: &str) -> bool {
        false
    }

    /// Меняет ли `draw` открытый документ этой программы объектами, а не кнопками.
    fn edits(&self, _app: &AppId) -> bool {
        false
    }

    /// Сделает ли `draw` документ этой программы по одним словам хозяина. `files`: в них названы файлы,
    /// и мозгу макета нужен их текст.
    fn drafts(&self, app: &AppId, _files: bool) -> bool {
        self.edits(app)
    }

    /// Сохранить открытый документ программы `app` новым файлом `name` в папку `folder` (пусто:
    /// рабочий стол), ничего в нём не меняя. Имя на `.pdf`: снять PDF. Мозг для этого не нужен.
    ///
    /// # Errors
    /// [`HandsError`]: папки нет или программа файл не записала.
    fn save_open(&self, _app: &AppId, _name: &str, _folder: &str) -> Result<FileDone, HandsError> {
        Err(HandsError::Unavailable)
    }

    /// Нарисовать рисунок на тему `topic`; `by_hand` — мазками мышью.
    ///
    /// # Errors
    /// [`HandsError`], если мозг не дал рисунок или программа не отвечает.
    fn draw(
        &self,
        app: Option<&AppId>,
        by_hand: bool,
        topic: &str,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Drew, HandsError>;

    /// Хозяин заговорил, а впереди `app`: поднять мозга для его документа. Мозгу ничего не
    /// отправляется.
    fn warm_for(&self, _app: &AppId) {}

    /// Просьба `phrase` ушла первому мозгу: если `draw` умеет строить документ программы `app`, начать
    /// думать над ней сейчас. До `draw` ничего не исполняется. `source`: файлы, которые в ней названы
    /// и уже прочитаны.
    fn think_ahead(
        &self,
        _app: &AppId,
        _phrase: &str,
        _of: DraftOf,
        _source: &alfred_web::ForeignText,
    ) {
    }

    /// Следующий `draw` меняет документ впереди: хозяин говорит о нём, а не просит рисунок.
    fn about_open(&self) {}

    /// Задание следующего `draw` это слова хозяина целиком, а не пересказ первого мозга. `new`: по ним
    /// нужен новый документ.
    fn as_said(&self, _new: bool) {}

    /// Эти файлы открыло то же дело перед `draw`, свежий последним: правка идёт в них, а не в то, что
    /// оказалось открытым.
    fn deed_files(&self, _names: &[Box<str>]) {}

    /// Текст, прочитанный этой просьбой: следующий `draw` делает документ по нему, а не из головы.
    fn source(&self, _text: alfred_web::ForeignText) {}

    /// Исполняется другое действие: начатое в [`Self::think_ahead`] могло устареть. Что в этом ходу
    /// уже построено, помнится дальше.
    fn drop_ahead(&self) {}

    /// Новая просьба или конец хода: забыть и начатое, и построенное.
    fn forget_ahead(&self) {}

    /// Хозяин сказал, что прошлый `draw` сделан не так: выученное, по которому он делал, снять.
    fn corrected(&self) {}

    /// Хозяин сказал, что прошлый `draw` сделан верно. `true`: снятый приём ждал этих слов.
    fn approved(&self) -> bool {
        false
    }

    /// Осталось ли недоделанное от прошлой таблицы: тогда «доделай» идёт в `draw`.
    fn has_left(&self) -> bool {
        false
    }

    /// Хозяин попросил другое: недоделанное забыть.
    fn forget_left(&self) {}

    /// Как вернуть только что изменённое («верни как было»), если прошлый `draw` менял чужое.
    fn take_undo(&self) -> Option<UndoFn> {
        None
    }

    /// Что в документе после прошлого `draw`, и после неудачи тоже.
    fn take_reread(&self) -> Option<Reread> {
        None
    }
}
