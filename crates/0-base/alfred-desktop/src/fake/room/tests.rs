#![allow(clippy::unwrap_used)]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use alfred_domain::{AppId, WindowRef};

use super::{FakeRoom, PageTab};
use crate::{Desktop, FakeDesktop, LaunchScript, UiHands, UiOp, UiQuery, UiRole};

const SOON: Duration = Duration::from_secs(1);

fn tab(title: &str) -> PageTab {
    PageTab {
        title: title.to_owned(),
        address: format!("{title}.example.org"),
        text: format!("текст {title}"),
        ..PageTab::default()
    }
}

/// Живой стол с одним окном впереди.
fn stand(app: &str, exe: &str) -> (FakeDesktop, FakeRoom, WindowRef) {
    let desk = FakeDesktop::new();
    desk.live();
    let window = desk.add_window(AppId::new(app).unwrap());
    desk.set_foreground(window);
    desk.set_exe(window, exe);
    (desk.clone(), FakeRoom::new(desk), window)
}

fn shown(room: &FakeRoom, window: WindowRef) -> String {
    let text = room.open_text(window, None, 1000, SOON).unwrap();
    text.map_or_else(String::new, |t| t.text.into())
}

#[test]
fn tabs_open_switch_and_close_like_in_a_browser() {
    let (desk, room, window) = stand("chrome", "chrome.exe");
    room.put_tabs(window, vec![tab("раз"), tab("два")]);
    let title = || desk.window_title(window).unwrap().unwrap();
    assert_eq!(&*title(), "раз - Google Chrome");

    let tabs = room
        .find(window, &UiQuery::new("", Some(UiRole::Tab)))
        .unwrap();
    room.act(window, &tabs[1], &UiOp::Select, SOON).unwrap();
    assert_eq!(&*title(), "два - Google Chrome");
    assert_eq!(shown(&room, window), "текст два");

    room.send_sequence(window, "ctrl+w").unwrap();
    assert_eq!(&*title(), "раз - Google Chrome");
    room.send_sequence(window, "ctrl+shift+t").unwrap();
    assert_eq!(&*title(), "два - Google Chrome");
    room.send_sequence(window, "ctrl+t").unwrap();
    assert_eq!(&*title(), "Новая вкладка - Google Chrome");
    for _ in 0..3 {
        room.send_sequence(window, "ctrl+w").unwrap();
    }
    assert_eq!(desk.foreground().unwrap(), None, "с последней ушло окно");
    assert!(room.lacks().is_empty(), "{:?}", room.lacks());
}

#[test]
fn notepad_keeps_what_was_typed_and_gives_it_to_the_file() {
    let (desk, room, window) = stand("notepad", "notepad.exe");
    room.put_sheet(window, "дела.txt", "хлеб", true);
    let saved = Arc::new(Mutex::new(Vec::new()));
    let to = Arc::clone(&saved);
    room.on_save(move |name, text| to.lock().unwrap().push((name.to_owned(), text.to_owned())));

    desk.type_text(" и молоко").unwrap();
    assert_eq!(shown(&room, window), "хлеб и молоко");
    let title = desk.window_title(window).unwrap().unwrap();
    assert_eq!(&*title, "*дела.txt – Блокнот");
    room.send_sequence(window, "ctrl+s").unwrap();
    let was = saved.lock().unwrap().clone();
    assert_eq!(was, [("дела.txt".to_owned(), "хлеб и молоко".to_owned())]);

    room.send_sequence(window, "ctrl+a").unwrap();
    desk.type_text("пусто").unwrap();
    assert_eq!(shown(&room, window), "пусто");
    assert!(room.lacks().is_empty(), "{:?}", room.lacks());
    room.send_sequence(window, "ctrl+h").unwrap();
    assert_eq!(room.lacks(), ["клавиши ctrl+h в Блокноте"]);
}

#[test]
fn a_launched_program_comes_to_the_front_and_gives_the_place_back() {
    let (desk, room, first) = stand("notepad", "notepad.exe");
    let app = AppId::new("chrome").unwrap();
    desk.install(app.clone(), LaunchScript::OpensWindowAfter { polls: 0 });
    desk.dress(app.clone(), "Новая вкладка - Google Chrome", "chrome.exe");
    desk.open_app(&app).unwrap();
    let chrome = desk.find_app(&app).unwrap()[0];
    assert_eq!(desk.foreground().unwrap(), Some(chrome));
    assert_eq!(
        room.find(chrome, &UiQuery::new("", Some(UiRole::Tab)))
            .unwrap()
            .len(),
        1
    );
    desk.close(chrome).unwrap();
    assert_eq!(desk.foreground().unwrap(), Some(first));
}
