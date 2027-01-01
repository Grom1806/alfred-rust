use super::{Book, Learned};
use crate::table::{Column, Kind, Table};

fn table(rows: u32, names: [&str; 2]) -> Table {
    Table {
        head: 1,
        first: 2,
        last: rows + 1,
        end: rows + 1,
        columns: (1..)
            .zip(names)
            .map(|(index, name)| Column {
                index,
                name: name.to_owned(),
                kind: Kind::Number,
            })
            .collect(),
    }
}

fn sort(by: &str) -> String {
    format!(r#"{{"name":"x","ops":[{{"op":"on_sheet"}},{{"op":"sort","by":"{by}"}}]}}"#)
}

#[test]
fn a_method_is_mastered_only_on_another_table() {
    let (one, two) = (table(5, ["Цена", "Вес"]), table(9, ["Рост", "Цена"]));
    let mut book = Book::default();
    let ask = "отсортируй по цене";
    assert_eq!(book.learn(ask, &one, &sort("Цена")), Ok(Learned::New));
    book.worked(ask, &one);
    assert!(
        !book.mastered(ask, &one),
        "та же таблица не второе подтверждение"
    );
    assert!(book.recall("отсортируй по росту", &two).is_some());
    book.worked("отсортируй по росту", &two);
    assert!(book.mastered(ask, &one));
    // Один сбой, и дальше снова решает мозг.
    assert_eq!(book.failed(ask, &two), 1);
    assert!(book.recall(ask, &one).is_none());
}

#[test]
fn the_same_request_in_other_words_needs_one_short_question() {
    let (one, two) = (table(5, ["Цена", "Вес"]), table(9, ["Рост", "Цена"]));
    let mut book = Book::default();
    book.learn("отсортируй по цене", &one, &sort("Цена"))
        .unwrap();
    let ask = "расставь строки по весу";
    assert!(!book.asks(ask));
    let question = book.question(ask, &one).unwrap();
    assert!(question.contains("1. отсортируй по <столбец 1>"));
    let chosen = book.answered(ask, "1 | Вес", &one).unwrap();
    assert!(chosen.ops.contains("Вес"));
    // Сомнение в ответе: дело идёт обычным путём.
    for reply in [
        "none",
        "",
        "2 | Вес",
        "1",
        "1 | Вес | 3",
        "1 | Длина",
        "1 | Вес\n1 | Цена",
    ] {
        assert!(book.answered(ask, reply, &one).is_none(), "{reply}");
    }
    // Мозг придумал столбец, выбросил названный, не заметил число или оговорку.
    for ask in [
        "наведи порядок",
        "расставь по цене и весу",
        "расставь по весу первые 3",
        "не расставляй по весу",
    ] {
        assert!(book.answered(ask, "1 | Вес", &one).is_none(), "{ask}");
    }
    assert!(book.reword(ask, &chosen.known, &one));
    // Дальше эти слова узнаются без мозга, а в списке приём остаётся один.
    let again = book.recall("расставь строки по росту", &two).unwrap();
    assert!(again.contains("Рост"));
    assert!(!book.question(ask, &one).unwrap().contains("2. "));
}
