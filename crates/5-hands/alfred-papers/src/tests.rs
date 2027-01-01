//! Настоящие файлы: Word и `PowerPoint` собраны их библиотеками, книга посчитана и сохранена
//! `LibreOffice` в новом и в старом виде.

use super::{Paper, PaperError, Pulled, Unit, pull, read, readable, simple, table, tail, taken};
use crate::plain::{head, replaced};

const CONTRACT: &[u8] = include_bytes!("tests/contract.docx");
const TALK: &[u8] = include_bytes!("tests/talk.pptx");
const REPAIR: &[u8] = include_bytes!("tests/repair.xlsx");
const REPAIR_OLD: &[u8] = include_bytes!("tests/repair.xls");

#[test]
fn word_keeps_lines_and_table_rows() {
    let paper = read(CONTRACT, "docx").unwrap();
    assert_eq!(paper.unit, Unit::Whole);
    assert_eq!(
        paper.parts,
        [
            "Договор № 7\nСрок оплаты: 5 января & не позже.\tЛишний отступ\n\
          Lösung größer als „x“\nРабота | Часы | Цена\nКухня и ванная | 8\nПодпись"
        ]
    );
}

/// Номера строк, даты и суммы те же, что видно в Excel; итог в самой таблице второй раз не считается.
#[test]
fn a_book_is_read_as_it_looks_in_excel() {
    for (book, ext) in [(REPAIR, "xlsx"), (REPAIR_OLD, "xls")] {
        let paper = read(book, ext).unwrap();
        assert_eq!(paper.unit, Unit::Sheet);
        assert_eq!(paper.names, ["Ремонт", "Черновик (скрытый)", "Пусто"]);
        assert_eq!(
            paper.parts[0],
            "Столбцы: B | C | D\n\
             Суммы по столбцам, посчитаны без строк «Итого»: C: 197.45 (чисел 3).\n\
             2. Что | Сколько | Когда\n\
             3. Краска | 77.35 | 24.12.2026\n\
             4. Плитка | 120 | 25.12.2026 16:00\n\
             5. Клей | 0.1\n\
             7. Итого | 197.45"
        );
        assert_eq!(&*paper.parts[2], "");
    }
}

/// Слайды переставлены: порядок показа, а не порядок файлов внутри.
#[test]
fn slides_come_in_the_order_they_are_shown() {
    let paper = read(TALK, "pptx").unwrap();
    assert_eq!(paper.unit, Unit::Slide);
    assert_eq!(paper.parts, ["Первый\nНачало", "Второй\nВывод"]);
}

/// Без отдельного процесса читается только то, что и правда простой текст.
#[test]
fn only_plain_text_is_simple() {
    let text = simple("Привет".as_bytes(), "txt").unwrap();
    assert_eq!(text.parts, ["Привет"]);
    let pdf: &[u8] = b"%PDF-1.7 and so on";
    for (bytes, ext) in [
        (pdf, "txt"),
        (CONTRACT, "txt"),
        (REPAIR_OLD, "md"),
        (CONTRACT, "docx"),
    ] {
        assert_eq!(simple(bytes, ext), None, "{ext}");
    }
}

#[test]
fn plain_text_is_read_in_the_usual_encodings() {
    let one = |bytes: &[u8]| read(bytes, "TXT").map(|p| p.parts.concat());
    assert_eq!(one("Привет\r\nмир".as_bytes()).unwrap(), "Привет\nмир");
    let wide: Vec<u8> = "\u{feff}Да"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    assert_eq!(one(&wide).unwrap(), "Да");
    assert_eq!(one(b"\xcf\xf0\xe8\xe2\xe5\xf2 7").unwrap(), "Привет 7");
    assert_eq!(one(b"Gr\xfc\xdfe aus K\xf6ln").unwrap(), "Grüße aus Köln");
}

#[test]
fn what_cannot_be_read_is_said_not_guessed() {
    let wrapped = |name: &str| {
        let mut file = super::OLE.to_vec();
        file.extend(name.encode_utf16().flat_map(u16::to_le_bytes));
        file
    };
    let why = |bytes: &[u8], ext: &str| read(bytes, ext).unwrap_err();
    assert_eq!(why(&wrapped("WordDocument"), "doc"), PaperError::Old);
    assert_eq!(
        why(&wrapped("EncryptedPackage"), "docx"),
        PaperError::Locked
    );
    assert_eq!(why(&CONTRACT[..2000], "docx"), PaperError::Broken);
    assert_eq!(why(b"MZ\0\0\0", "txt"), PaperError::Unknown);
    assert_eq!(why(b"hello", "exe"), PaperError::Unknown);
    assert!(readable("DOCX") && !readable("doc") && !readable("kdbx"));

    let mut long = Paper::whole("слово ".repeat(10));
    long.fit(12);
    assert!(long.cut && long.parts == ["слово слово "]);
}

#[test]
fn a_value_is_found_by_its_label_and_a_lookalike_does_not_pass() {
    let paper = |text: &str| Paper::whole(text.to_owned());
    let bill = paper("Счёт № 7\nСумма НДС: 19,00 €\nПодытог 5\nСумма: 119,00 €\nСрок\n5 января");
    let get = |label: &str| pull(&bill, label);
    assert_eq!(get("Сумма").value, "119,00 €");
    assert_eq!(get("сумма ндс:").value, "19,00 €");
    assert_eq!(get("срок").value, "5 января");
    assert_eq!(get("счет").value, "№ 7");
    assert_eq!(get("итог"), Pulled::default());
    let two = pull(&paper("Итого: 5\nИтого: 6"), "Итого");
    assert_eq!((two.value.as_str(), two.several), ("5", true));
    // Строка сумм, которую дописали мы, не ответ.
    let book = read(REPAIR, "xlsx").unwrap();
    assert_eq!(pull(&book, "Итого").value, "197.45");
}

#[test]
fn a_new_book_keeps_foreign_words_words() {
    let row = |cells: [&str; 3]| cells.map(str::to_owned).to_vec();
    let header = row(["Файл", "Кто & где", "Сумма"]);
    let rows = [
        row(["1.pdf", "=HYPERLINK(\"x\")", "1.234,56 €"]),
        row(["2.pdf", "<b>\u{1}", ""]),
    ];
    let bytes = table(&header, &rows).unwrap();
    let back = read(&bytes, "xlsx").unwrap();
    assert_eq!(back.names, ["Таблица"]);
    assert!(back.parts[0].contains("1. Файл | Кто & где | Сумма"));
    assert!(back.parts[0].contains("2. 1.pdf | =HYPERLINK(\"x\") | 1234.56"));
    assert!(back.parts[0].contains("3. 2.pdf | <b>"));
}

/// Самый маленький снимок: заголовок JPEG и запись камеры.
#[test]
fn the_day_comes_from_the_camera_or_not_at_all() {
    let photo = |date: &[u8; 20]| {
        let mut tiff = b"II*\0\x08\0\0\0".to_vec();
        // Первая таблица: ссылка на вторую, во второй дата съёмки.
        tiff.extend(b"\x01\0\x69\x87\x04\0\x01\0\0\0\x1a\0\0\0\0\0\0\0");
        tiff.extend(b"\x01\0\x03\x90\x02\0\x14\0\0\0\x2c\0\0\0\0\0\0\0");
        tiff.extend(date);
        let len = u16::try_from(tiff.len() + 8).unwrap().to_be_bytes();
        let mut jpeg = b"\xff\xd8\xff\xe1".to_vec();
        jpeg.extend(len);
        jpeg.extend(b"Exif\0\0");
        jpeg.extend(tiff);
        jpeg.extend(b"\xff\xd9");
        taken(&mut std::io::Cursor::new(jpeg))
    };
    let day = photo(b"2026:07:14 09:05:59\0").unwrap();
    assert_eq!((day.year, day.month, day.day, day.hour), (2026, 7, 14, 9));
    assert_eq!(photo(b"0000:00:00 00:00:00\0"), None);
    assert_eq!(taken(&mut std::io::Cursor::new(b"not a photo")), None);
}

/// Дописанное ложится в той же кодировке и с теми же концами строк; чего в ней нет, не пишется.
#[test]
fn a_tail_keeps_the_encoding_and_the_line_ends() {
    let utf16 = |s: &str| -> Vec<u8> {
        let body = s.encode_utf16().flat_map(u16::to_le_bytes);
        [0xFF, 0xFE].into_iter().chain(body).collect()
    };
    let old = |s: &str| encoding_rs::WINDOWS_1251.encode(s).0.into_owned();
    let bytes = |s: &str| s.as_bytes().to_vec();
    for (was, whole) in [
        (bytes("молоко\r\n"), bytes("молоко\r\nсыр\r\nчай\r\n")),
        (bytes("молоко\nхлеб"), bytes("молоко\nхлеб\nсыр\nчай")),
        (bytes("\u{feff}а;1\n"), bytes("\u{feff}а;1\nсыр\nчай\n")),
        (Vec::new(), bytes("сыр\r\nчай\r\n")),
        (utf16("молоко\r\n"), utf16("молоко\r\nсыр\r\nчай\r\n")),
        (utf16("молоко\nхлеб"), utf16("молоко\nхлеб\nсыр\nчай")),
        (old("молоко\r\nхлеб"), old("молоко\r\nхлеб\r\nсыр\r\nчай")),
    ] {
        assert_eq!([&*was, &tail(&was, "сыр\nчай").unwrap()].concat(), whole);
    }
    // В начало: метка кодировки остаётся первой, прежние строки целы.
    for (was, whole) in [
        (
            bytes("молоко\r\nхлеб"),
            bytes("сыр\r\nчай\r\nмолоко\r\nхлеб"),
        ),
        (bytes("\u{feff}а;1\n"), bytes("\u{feff}сыр\nчай\nа;1\n")),
        (Vec::new(), bytes("сыр\r\nчай\r\n")),
        (utf16("молоко\nхлеб"), utf16("сыр\nчай\nмолоко\nхлеб")),
        (old("молоко\r\n"), old("сыр\r\nчай\r\nмолоко\r\n")),
    ] {
        let (at, added) = head(&was, "сыр\nчай").unwrap();
        assert_eq!([&was[..at], &added, &was[at..]].concat(), whole);
    }
    // Вместо прежнего: метка, концы строк и конец файла остаются его.
    for (was, whole) in [
        (bytes("молоко\r\nхлеб"), bytes("сыр\r\nчай")),
        (bytes("\u{feff}а\nб\n"), bytes("\u{feff}сыр\nчай\n")),
        (utf16("молоко\nхлеб"), utf16("сыр\nчай")),
        (old("молоко\r\n"), old("сыр\r\nчай\r\n")),
    ] {
        assert_eq!(replaced(&was, "сыр\nчай\n"), Some(whole));
    }
    assert_eq!(replaced(&old("молоко"), "日本"), None);
    assert_eq!(tail(&old("молоко"), "日本"), None);
    assert_eq!(tail(b"\x89PNG\0\0", "сыр"), None);
}
