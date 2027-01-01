use super::{Need, lacks, same_name, says};

#[test]
fn a_field_is_compared_with_a_field_and_not_with_a_piece_of_a_line() {
    for (text, want) in [
        ("завтра 16:00 врач", "завтра 16:00"),
        ("первая\r\rвторая", "первая\\nвторая"),
        ("«Итоги» — готово…", "\"Итоги\" - готово..."),
        ("Привет, мир", "привет, мир"),
        ("2: Хлеб | 120,50 | да", "Хлеб | 120.5"),
        ("a;120,00;b", "120"),
        ("Отчёт\nза декабрь", "Отчёт · декабрь"),
        ("Счёт на 1 000 000 руб", "Счет на 1000000 руб"),
        ("итого 1000 руб", "1 000 руб"),
        ("5 100 штук", "100 штук"),
        (
            "срок сдачи\nработы в пятницу",
            "срок сдачи работы в пятницу",
        ),
    ] {
        assert!(says(text, want), "{text} / {want}");
    }
    for (text, want) in [
        ("послезавтра 16:00 врач", "завтра 16:00"),
        ("итого 1200", "120"),
        ("первая вторая", "первая\\nвторая"),
        ("Хлеб\n120", "Хлеб 120"),
        ("1 000 200 руб", "1000 руб"),
        ("привет", "ПРИВЕТ"),
        ("2: Хлеб | 12\n3: Молоко | 120", "Хлеб | 120"),
        ("Отчёт", "Отчёт · декабрь"),
        ("что угодно", " · "),
    ] {
        assert!(!says(text, want), "{text} / {want}");
    }
}

#[test]
fn a_list_is_looked_for_piece_by_piece_and_what_is_missing_is_named() {
    let table = "Кто | Сумма\nМадина | 36\nТимур | 14\nЮсуф | 70\nИтого | 120";
    for (want, left) in [
        ("Мадина; Тимур; Юсуф; 120", vec![]),
        ("Мадина; Олег; 12", vec!["Олег", "12"]),
        // Поля одной строки порознь не ищут.
        ("Мадина | 120", vec!["Мадина | 120"]),
    ] {
        assert_eq!(lacks(table, want), left, "{want}");
    }
}

#[test]
fn every_way_to_write_a_proof_is_read() {
    for (line, same) in [
        ("text = Привет", "text :: «Привет»"),
        ("field Тема = Тёмная", "Тема = Тёмная"),
        ("cell B3 = 120", "field B3 = 120"),
        ("file итог.txt = молоко", "file итог.txt :: молоко"),
        ("not on Жирный", "no on Жирный"),
        ("each", "Each file"),
    ] {
        let meant = |line| Need::parse(line).map(|n| (n.what, n.not));
        assert!(meant(line).is_some(), "{line}");
        assert_eq!(meant(line), meant(same), "{line}");
    }
    for line in ["", "text", "text =", "field Тема", "что-то видно", "file "] {
        assert_eq!(Need::parse(line), None, "{line}");
    }
    let same = |a, b| Some(Need::parse(a)?.same_place(&Need::parse(b)?));
    for (a, b, one) in [
        ("field Тема = а", "not field тема = б", true),
        ("file а.txt", "not file а.txt = б", true),
        ("file а.txt = а", "file а.txt = б", false),
        ("text = а", "text = б", false),
    ] {
        assert_eq!(same(a, b), Some(one), "{a} / {b}");
    }
}

#[test]
fn a_file_is_known_by_its_whole_name() {
    assert!(same_name("Отчёт.docx", "отчет"));
    assert!(same_name("отчёт.docx", "Документы/Отчёт.docx"));
    assert!(!same_name("отчёт (2).docx", "отчёт"));
    assert!(!same_name("отчёт.docx", "отчёт.pdf"));
}
