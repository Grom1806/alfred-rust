//! Настоящий PDF из Chrome: три страницы, русский и немецкий текст, таблица и ссылка с первой
//! страницы на третью.

use super::{PageSpec, PdfError, join, pick, read};

const THREE: &[u8] = include_bytes!("tests/three.pdf");

fn spec(text: &str) -> PageSpec {
    PageSpec::parse(text).unwrap()
}

/// Начало JPEG 40x30, снятого телефоном на боку.
fn photo() -> Vec<u8> {
    let mut jpeg = b"\xff\xd8\xff\xe1\x00\x22Exif\0\0II*\0\x08\0\0\0\x01\0".to_vec();
    jpeg.extend(b"\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0");
    jpeg.extend(b"\xff\xc0\x00\x11\x08\x00\x1e\x00\x28\x03\x01\x11\0\x02\x11\0\x03\x11\0");
    jpeg
}

#[test]
fn the_text_keeps_words_lines_and_pages() {
    let text = read(THREE).unwrap().parts;
    assert_eq!(text.len(), 3);
    assert!(text[0].contains("напряжение в вольтах"), "{}", text[0]);
    assert!(text[0].contains("Имя") && text[0].contains("Иван"));
    assert!(text[1].contains("Lösung größer als x²"), "{}", text[1]);
    assert_eq!(text[2], "Ответы\nСопротивление равно двенадцати омам.");
}

#[test]
fn a_dropped_page_does_not_stay_inside() {
    let (made, kept) = pick(THREE, &spec("3"), true).unwrap();
    assert_eq!(kept, [1, 2]);
    assert_eq!(read(&made).unwrap().parts, read(THREE).unwrap().parts[..2]);
    // На неё ссылалась первая страница.
    let doc = super::book::open(&made).unwrap();
    let pages = doc.objects.values().filter_map(|o| o.as_dict().ok());
    let pages = pages.filter(|d| super::book::says(d, b"Type", b"Page"));
    assert_eq!(pages.count(), 2);

    let (made, kept) = pick(THREE, &spec("last,1-2"), false).unwrap();
    assert_eq!(kept, [3, 1, 2]);
    assert!(read(&made).unwrap().parts[0].starts_with("Ответы"));
    for none in ["4", "2-9"] {
        let no = pick(THREE, &spec(none), false);
        assert_eq!(no, Err(PdfError::NoSuchPages(3)));
    }
    assert_eq!(PageSpec::parse("все"), None);
}

#[test]
fn photos_and_documents_become_one_file_in_order() {
    let parts = [THREE.to_vec(), photo(), THREE.to_vec()];
    let (made, count) = join(parts.map(Ok)).unwrap();
    assert_eq!(count, 7);
    let text = read(&made).unwrap().parts;
    assert!(text[3].is_empty() && text[4].starts_with("Закон Ома"));
    // Снимок на боку: лист стоя, картинка повёрнута.
    let doc = super::book::open(&made).unwrap();
    let page = doc.page_iter().nth(3).unwrap();
    let sheet = doc.get_dictionary(page).unwrap().get(b"MediaBox").unwrap();
    assert!((sheet.as_array().unwrap()[2].as_float().unwrap() - 595.0).abs() < 0.1);
}

#[test]
fn a_torn_file_is_refused_not_saved_empty() {
    assert_eq!(read(&THREE[..9000]), Err(PdfError::Broken));
    assert_eq!(
        pick(&THREE[..9000], &spec("1"), false),
        Err(PdfError::Broken)
    );
    assert_eq!(read(b"hello"), Err(PdfError::Unknown));
    let bad = join([Ok(photo()), Ok(b"hello".to_vec())]);
    assert_eq!(bad, Err((1, PdfError::Unknown)));
}
