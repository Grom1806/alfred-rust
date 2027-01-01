//! «…и сохрани»: сам документ под его же именем, а не новый файл.

use super::{Source, document, wants_copy, wants_pdf, words};
use crate::com::{Com, Val};
use crate::drive::{Res, Session};
use crate::ops::App;

/// Просят сохранить сам документ: «исправь цену и сохрани». «Сохрани порядок строк» не об этом.
#[must_use]
pub fn wants_save(phrase: &str) -> bool {
    const DO: [&str; 4] = ["сохрани", "сохраните", "сохранить", "save"];
    const WHAT: [&str; 26] = [
        "и",
        "его",
        "её",
        "ее",
        "это",
        "эту",
        "этот",
        "все",
        "всё",
        "файл",
        "книгу",
        "документ",
        "таблицу",
        "лист",
        "отчёт",
        "отчет",
        "презентацию",
        "изменения",
        "правки",
        "результат",
        "потом",
        "затем",
        "it",
        "the",
        "and",
        "changes",
    ];
    if wants_copy(phrase) || wants_pdf(phrase) {
        return false;
    }
    let words = words(phrase);
    words.iter().enumerate().any(|(at, word)| {
        let denied = at > 0 && matches!(words[at - 1].as_str(), "не" | "not" | "t");
        let next = words.get(at + 1);
        DO.contains(&word.as_str())
            && !denied
            && next.is_none_or(|next| WHAT.contains(&next.as_str()))
    })
}

/// Сохранить документ, который Альфред только что правил. Успех это слово самой программы: у
/// документа есть файл и несохранённого в нём нет.
///
/// # Errors
/// Причина словами для хозяина.
pub fn save_itself<C: Com>(com: &C, app: App) -> Result<(), &'static str> {
    keep(&Session { com }, app).unwrap_or(Err("программа не записала файл"))
}

fn keep<C: Com>(s: &Session<'_, C>, app: App) -> Res<Result<(), &'static str>> {
    // msoTrue = -1: PowerPoint отвечает числом.
    let yes = |name, of: &C::Obj| {
        let said = s.call(of, name, &[])?;
        Ok(matches!(said, Val::Bool(true) | Val::Int(-1 | 1)))
    };
    let Ok(application) = s.com.attach(app.prog_id()) else {
        return Ok(Err("программа не открыта, сохранять нечего"));
    };
    let Some(document) = document(s, app, &application, Source::Edited(None))? else {
        return Ok(Err("того документа среди открытых уже нет"));
    };
    // «Книга1»: программа спросила бы имя своим окном и ждала бы хозяина.
    if s.text(&document, "Path")?.is_empty() {
        return Ok(Err("у документа ещё нет имени, скажите, как его назвать"));
    }
    if yes("ReadOnly", &document)? {
        return Ok(Err("он открыт только для чтения"));
    }
    if app == App::Excel && is_plain_text(&s.text(&document, "Name")?) {
        return Ok(Err(
            "это текстовая таблица, а я сменил бы в ней разделители, нажмите в Excel Ctrl+S",
        ));
    }
    s.save_itself(&document)?;
    Ok(if yes("Saved", &document)? {
        Ok(())
    } else {
        Err("программа его не записала")
    })
}

/// Таблица простым текстом. По вызову чужой программы Excel пишет её по-американски: запятые вместо
/// точек с запятой, точка в дробях и месяц впереди дня. Свой формат он держит только на клавише хозяина.
fn is_plain_text(name: &str) -> bool {
    let kind = name.rsplit_once('.').map(|(_, kind)| kind.to_lowercase());
    kind.is_some_and(|kind| matches!(kind.as_str(), "csv" | "txt" | "prn" | "tsv" | "tab" | "dif"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::com::ComError;

    /// Книга хозяина: есть файл, править можно, после записи несохранённого нет.
    struct Book {
        name: &'static str,
        saves: std::cell::Cell<usize>,
    }

    impl Com for Book {
        type Obj = ();

        fn attach(&self, _: &str) -> Result<(), ComError> {
            Ok(())
        }
        fn create(&self, _: &str) -> Result<(), ComError> {
            Ok(())
        }
        fn call(&self, (): &(), name: &str, _: &[Val<()>]) -> Result<Val<()>, ComError> {
            Ok(match name {
                "Name" | "FullName" => Val::Str(self.name.to_owned()),
                "Path" => Val::Str("C:".to_owned()),
                "Count" => Val::Int(1),
                "ReadOnly" => Val::Bool(false),
                "Saved" => Val::Bool(true),
                "Save" => {
                    self.saves.set(self.saves.get() + 1);
                    Val::Empty
                }
                _ => Val::Obj(()),
            })
        }
        fn put(&self, (): &(), _: &str, _: &[Val<()>], _: Val<()>) -> Result<(), ComError> {
            Ok(())
        }
    }

    /// Чужим вызовом Excel переписал бы «;» на «,»: книга сохраняется, а CSV остаётся как был.
    #[test]
    fn a_book_is_saved_and_a_csv_is_left_to_its_owner() {
        for (name, saves) in [("закупка.xlsx", 1), ("закупка.CSV", 0)] {
            let _one = crate::drive::alone();
            super::super::worked_on(App::Excel, Some(name.to_owned()));
            let book = Book {
                name,
                saves: std::cell::Cell::new(0),
            };
            assert_eq!(save_itself(&book, App::Excel).is_ok(), saves == 1, "{name}");
            assert_eq!(book.saves.get(), saves, "{name}");
        }
    }

    #[test]
    fn plain_saving_is_told_from_a_copy_and_from_keeping_the_order() {
        for yes in [
            "поставь в ячейку B3 число 18 и сохрани",
            "исправь цену, сохрани файл",
            "сохрани и закрой",
        ] {
            assert!(wants_save(yes), "{yes}");
        }
        for no in [
            "отсортируй, но сохрани порядок строк",
            "исправь и не сохраняй",
            "поправь, сохранить не нужно, не сохрани",
            "сохрани в папку Отчёты",
            "сохрани как pdf",
        ] {
            assert!(!wants_save(no), "{no}");
        }
    }
}
