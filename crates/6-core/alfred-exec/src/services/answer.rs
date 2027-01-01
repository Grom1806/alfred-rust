//! Ответ руки мозгу.
//!
//! У итога действия два слушателя. Хозяину слова собирает слой хода из [`Detail`], а мозг читает
//! ответ в ленте дела и по нему решает, что делать дальше. Раньше ответ был только у первого:
//! «какой файл последний и о чём он» кончалось на имени файла (сравнение 24.12).
//!
//! Вышло, не вышло или неясно, говорит [`alfred_domain::ActionOutcome`]. Подробность рука кладёт и
//! при неудаче, если есть из чего выбрать: «подходит несколько» без имён мозгу не поможет.

use alfred_web::ForeignText;

use super::{Detail, Drew, Reread, files};
use crate::FormEnd;
use crate::Wrote;
use crate::screen::without_secrets;

/// Столько знаков ответа видит мозг, дальше стоит «…».
pub const ANSWER_CHARS: usize = 2000;

/// Мозг, не получив ответа, искал то же второй раз (24.12), и у хозяина открывалась вторая вкладка.
const SEARCH_SHOWN: &str = "поиск открыт у хозяина, прочитать его не вышло; второй раз не ищи, ответ на \
вопрос даёт `lookup`";

/// Что мозг видит из подробности итога.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// Ничего: показывать нельзя или незачем.
    Nothing,
    /// Ровно то, что услышал хозяин.
    Spoken,
    /// Сведения этого компьютера подробнее, чем вслух: имена файлов, время, числа, ячейки. Это
    /// данные, как и слова на экране: защиту они не взводят.
    Local(String),
    /// Текст, который писал не хозяин: страница, выдача, письмо. После него без нового слова хозяина
    /// можно только обратимое, о чём он просил сам.
    Foreign(ForeignText),
}

/// Перед ответом макета без единой правки.
const UNTOUCHED: &str = "в самом документе ничего не изменено; ответ: ";

/// Слова об открытом документе: таблица хозяина своя, текст и слайды мог писать кто угодно.
fn document(text: &str, own: bool) -> Answer {
    let text = without_secrets(text);
    if own {
        Answer::Local(text)
    } else {
        Answer::Foreign(ForeignText::new(text))
    }
}

impl Detail {
    /// Что из этой подробности увидит мозг. Разбор нарочно без `_`: новая рука не соберётся, пока
    /// её автор этого не решит.
    #[must_use]
    pub fn answer(&self) -> Answer {
        match self {
            Self::Found(found) if !found.files.is_empty() => Answer::Local(found.lines()),
            Self::Near(near) => Answer::Local(near.lines()),
            Self::Folder(told) if !told.names.is_empty() => Answer::Local(told.lines()),
            Self::Opened(name, told) => Answer::Local(files::opened(name, told)),
            Self::Wrote { name, how, .. } => match how {
                Wrote::Fixed { was, now } => {
                    Answer::Local(format!("исправил {name}: было {was} строк, стало {now}"))
                }
                Wrote::Beside(why) => {
                    Answer::Local(format!("это новый файл {name}, прежний не тронут: {why}"))
                }
                Wrote::New | Wrote::Again => Answer::Spoken,
            },
            // Таблица хозяина это его ячейки, а документ и слайды мог писать кто угодно.
            // Один ответ это не правка, что бы в нём ни говорилось («добавила абзац», проба 24.12).
            Self::Drawn(Drew::Told { text, own }) => {
                document(&format!("{UNTOUCHED}{}", text.expose()), *own)
            }
            Self::Drawn(Drew::Reread(_, Reread { text, own, answer })) => match answer {
                Some(answer) => {
                    let (said, now) = (answer.expose(), text.expose());
                    document(&format!("ответ на вопрос: {said}\n{now}"), *own)
                }
                None => document(text.expose(), *own),
            },
            Self::Page(text) | Self::Results(text) | Self::Aside(text) => {
                let text = text.clone().for_brain();
                Answer::Foreign(ForeignText::new(without_secrets(text.expose())))
            }
            Self::SearchShown => Answer::Local(SEARCH_SHOWN.to_owned()),
            Self::Attached(_) => {
                Answer::Local("файл на странице, проверено; отправляет хозяин".to_owned())
            }
            Self::VideoUnseen => Answer::Local(
                "ролик открыт, играет ли он, не видно; второй раз не открывай".to_owned(),
            ),
            Self::VideoPlays => Answer::Local("ролик играет, проверено".to_owned()),
            Self::Places(n) => Answer::Local(format!("мест на странице: {n}")),
            // Своё окно собрал сам мозг, а дописывал в него хозяин.
            Self::InWindow(did) => Answer::Local(did.lines()),
            // Подписи оставшихся полей писал сайт.
            Self::Form(FormEnd::Done(done)) if done.left.is_empty() => Answer::Local(done.lines()),
            Self::Form(FormEnd::Done(done)) => Answer::Foreign(ForeignText::new(done.lines())),
            // О программе спрашивают хозяина, документ ложится на экран мозга целиком, а почему данные не
            // встали, сказано в итоге шага.
            Self::Program(_) | Self::Pdf(_) | Self::Form(_) => Answer::Nothing,
            // Названия чужих вкладок звучат только вслух, мозгу хватит числа.
            Self::TabList(_)
            | Self::Fact(_)
            | Self::Found(_)
            | Self::Folder(_)
            | Self::File(_)
            | Self::Windows(_)
            | Self::Sorted(..)
            | Self::Each(_)
            | Self::PdfMade(_)
            | Self::Recalled(_)
            | Self::Forgot(_)
            | Self::Stored(_)
            | Self::Reminded(_)
            | Self::Timers(_)
            | Self::Watch(_)
            | Self::Waiting(_)
            | Self::Tabs(_)
            | Self::Drawn(_)
            | Self::Package(_)
            | Self::Load(_)
            | Self::Played(_)
            | Self::NoSound(_)
            | Self::NewSheet
            | Self::ForceStopped
            | Self::Window(_) => Answer::Spoken,
        }
    }

    /// Места файлов, которые назвала рука: «Загрузки\\отчёт.pdf».
    pub fn places(&self) -> impl Iterator<Item = &str> {
        let files = match self {
            Self::Found(found) => &*found.files,
            // Просто свежее с просьбой не связано, и рука его не называла.
            Self::Near(near) if near.alike => &*near.files,
            Self::Folder(told) => &*told.seen,
            Self::Opened(_, told) => &*told.seen,
            _ => &[],
        };
        files.iter().map(|file| &*file.place)
    }
}

/// Не длиннее [`ANSWER_CHARS`]; у обрезанного в конце «…».
pub(crate) fn within(text: &str) -> String {
    let mut chars = text.char_indices();
    match (chars.nth(ANSWER_CHARS - 1), chars.next()) {
        (Some((cut, _)), Some(_)) => format!("{}…", &text[..cut]),
        _ => text.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::{FileFound, FileSeen, TabList};

    #[test]
    fn the_brain_gets_names_it_can_use_and_never_the_neighbour_tabs() {
        let seen = |place: &str| FileSeen {
            place: place.into(),
            changed: "24.12.2026 09:41".into(),
            bytes: Some(12_288),
            fresh: false,
        };
        let found = Detail::Found(FileFound {
            total: 14,
            files: vec![
                seen(r"Загрузки\Проба\бюджет.xlsx"),
                seen(r"Документы\бюджет.xlsx"),
            ],
            ..FileFound::default()
        });
        let want = r"Загрузки\Проба\бюджет.xlsx, 24.12.2026 09:41, 12 КБ; Документы\бюджет.xlsx, 24.12.2026 09:41, 12 КБ; ещё 12";
        assert_eq!(found.answer(), Answer::Local(want.to_owned()));
        let tabs = Detail::TabList(TabList {
            count: 2,
            names: ForeignText::new("Моя почта"),
            ..TabList::default()
        });
        assert_eq!(tabs.answer(), Answer::Spoken);
        // Мозг макета говорит «добавила», а правок не прислал.
        let told = Detail::Drawn(Drew::Told {
            text: ForeignText::new("Добавила, теперь четыре"),
            own: true,
        });
        let want = "в самом документе ничего не изменено; ответ: Добавила, теперь четыре";
        assert_eq!(told.answer(), Answer::Local(want.to_owned()));
        let page = ForeignText::new("текст страницы");
        assert_eq!(Detail::Page(page.clone()).answer(), Answer::Foreign(page));
        assert_eq!(within(&"я".repeat(ANSWER_CHARS)).chars().count(), 2000);
        let cut = within(&"я".repeat(ANSWER_CHARS + 1));
        assert!(cut.chars().count() == ANSWER_CHARS && cut.ends_with('…'));
    }
}
