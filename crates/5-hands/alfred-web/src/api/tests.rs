//! Тесты высокого API браузера.

use super::*;

fn tab(id: &str, title: &str, url: &str) -> TabInfo {
    TabInfo {
        id: id.into(),
        title: title.into(),
        url: url.into(),
        opener: None,
    }
}

#[test]
fn pick_tab_by_number_title_and_url() {
    let tabs = [
        tab("A", "Почта", "https://mail.example.com/"),
        tab("B", "Видео про котов", "https://youtube.com/watch"),
        tab("C", "Видео про собак", "https://youtube.com/other"),
    ];
    assert_eq!(pick_tab(&tabs, "1").unwrap().id, "A");
    assert_eq!(pick_tab(&tabs, "3").unwrap().id, "C");
    assert_eq!(pick_tab(&tabs, "0").unwrap_err(), WebError::TabNotFound);
    assert_eq!(pick_tab(&tabs, "9").unwrap_err(), WebError::TabNotFound);
    assert_eq!(pick_tab(&tabs, "почта").unwrap().id, "A");
    assert_eq!(pick_tab(&tabs, "mail.example").unwrap().id, "A");
    assert_eq!(pick_tab(&tabs, "котов").unwrap().id, "B");
    assert_eq!(
        pick_tab(&tabs, "youtube").unwrap_err(),
        WebError::Ambiguous(2)
    );
    assert_eq!(pick_tab(&tabs, "банк").unwrap_err(), WebError::TabNotFound);
    assert_eq!(pick_tab(&tabs, "мейл,mail").unwrap().id, "A");
    // точный заголовок среди нескольких подходящих выигрывает
    let tabs = [tab("A", "Видео", "u1"), tab("B", "Видео про котов", "u2")];
    assert_eq!(pick_tab(&tabs, "видео").unwrap().id, "A");
}

#[test]
fn find_answers() {
    assert_eq!(
        parse_find("ok:2:5").unwrap(),
        FindReport { index: 2, total: 5 }
    );
    assert_eq!(parse_find("none").unwrap_err(), WebError::ElementNotFound);
    assert!(parse_find("ok:x:5").is_err());
    assert!(parse_find("junk").is_err());
}
