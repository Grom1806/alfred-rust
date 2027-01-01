//! Живая проверка на настоящем Chromium (не входит в обычный прогон):
//! `ALFRED_LIVE_CHROME=/usr/bin/google-chrome cargo test -p alfred-web --test live_chromium -- --ignored --nocapture`.
//!
//! Браузер запускается без окна, со своим пустым профилем во временной папке; страницы отдаёт
//! маленький локальный сервер. Печатает время каждой операции.

#![allow(clippy::unwrap_used, clippy::print_stdout)]

use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use alfred_domain::Reversibility;
use alfred_web::launch::{attach_kind, chromium_args};
use alfred_web::{Browser, BrowserKind, ScrollDir, WebError};

const INDEX: &str = "<!doctype html><html><head><meta charset=utf-8><title>Alfred Live</title></head><body>\
<main><h1>Заголовок</h1><p>Иголка в стоге сена.</p>\
<a href=\"/two\">Вторая страница</a> <a href=\"/file.txt\">Скачать файл</a> <a href=\"/setup.exe\">Скачать установщик</a>\
<label>Имя <input type=text name=n></label>\
<label>Город <select name=c><option>Париж<option>Рим</select></label>\
<input type=date aria-label=\"Когда\"><input type=password aria-label=\"Пароль\"></main></body></html>";
/// Меню вверху и внизу ведут в одно место, вкладка настроек без ссылки, кнопка пока неактивна,
/// ссылка просит новую вкладку.
const MENU: &str = "<!doctype html><html><head><meta charset=utf-8><title>Меню</title></head><body>\
<nav><a href=\"/two\">Контакты</a></nav><div role=tablist><div role=tab onclick=\"document.title='Настройки открыты'\"><span role=button>Настройки</span></div></div>\
<button disabled>Дальше</button><a href=\"/two\" target=_blank>В новой вкладке</a>\
<a href=\"/inner\">Войти</a><a href=\"/\">Войти</a><footer><a href=\"/two\">Контакты</a></footer></body></html>";
const TWO: &str = "<!doctype html><html><head><meta charset=utf-8><title>Вторая</title></head><body><main><p>Это вторая страница.</p></main></body></html>";

/// Страница сама не крутится, крутится блок внутри: так устроены почта и админки.
const INNER: &str = "<!doctype html><html><head><meta charset=utf-8><title>Блок</title></head><body style=\"margin:0\">\
<div style=\"height:100vh;overflow-y:auto;scroll-behavior:smooth\"><p style=\"height:5000px\">Длинный список.</p></div></body></html>";

fn serve() -> u16 {
    let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut s) = s else { continue };
            std::thread::spawn(move || {
                let mut buf = [0u8; 2048];
                let n = s.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).into_owned();
                let path = req.split_whitespace().nth(1).unwrap_or("/").to_owned();
                let (ctype, body) = match path.as_str() {
                    "/inner" => ("text/html; charset=utf-8", INNER),
                    "/menu" => ("text/html; charset=utf-8", MENU),
                    "/two" => ("text/html; charset=utf-8", TWO),
                    "/file.txt" => ("application/octet-stream", "data"),
                    "/setup.exe" => ("application/octet-stream", "MZ"),
                    _ => ("text/html; charset=utf-8", INDEX),
                };
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = s.write_all(head.as_bytes());
                let _ = s.write_all(body.as_bytes());
            });
        }
    });
    port
}

struct Guard(Child, PathBuf);
impl Drop for Guard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
        let _ = std::fs::remove_dir_all(&self.1);
    }
}

/// Вкладка, открытая не страницей и не Альфредом.
fn owner_opens(profile: &Path, url: &str) {
    let port = std::fs::read_to_string(profile.join("DevToolsActivePort")).unwrap();
    let port: u16 = port.lines().next().unwrap().parse().unwrap();
    let mut s = std::net::TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    let ask = format!(
        "PUT /json/new?{url} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
    );
    s.write_all(ask.as_bytes()).unwrap();
    let mut said = [0u8; 64];
    let n = s.read(&mut said).unwrap();
    assert!(String::from_utf8_lossy(&said[..n]).contains("200"));
}

/// Что нажимается, что нет, и какая вкладка потом рабочая.
fn presses_and_the_tab_in_sight(b: &mut dyn Browser, base: &str, profile: &Path) {
    let menu = format!("{base}/menu");
    let safe = Reversibility::Reversible;
    b.open(&menu).unwrap();
    assert_eq!(b.click_text("Дальше", safe), Err(WebError::Disabled));
    assert_eq!(b.click_text("Войти", safe), Err(WebError::Ambiguous(2)));
    // Из двух одинаковых подписей мозг выберет по адресу; без похожих видит всё, что нажимается.
    let two = b.pressable("войти").unwrap();
    let names: Vec<&str> = two
        .names
        .iter()
        .map(alfred_web::ForeignText::expose)
        .collect();
    let want = [format!("Войти ({base}/inner)"), format!("Войти ({base}/)")];
    assert!(two.found && names == want, "{names:?}");
    let all = b.pressable("нет такой").unwrap();
    assert!(!all.found && all.names.iter().any(|n| n.expose() == "Контакты"));
    b.click_text("Настройки", safe).unwrap();
    assert_eq!(
        b.read_page(100).unwrap().title.expose(),
        "Настройки открыты"
    );
    // Сразу после нажатия хозяин сам открыл вкладку: дело в неё не уходит.
    owner_opens(profile, &format!("{base}/inner"));
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(
        b.read_page(100).unwrap().title.expose(),
        "Настройки открыты"
    );
    b.click_text("Контакты", safe).unwrap();
    assert_eq!(b.read_page(100).unwrap().title.expose(), "Вторая");
    b.open(&menu).unwrap();
    let before = b.tabs().unwrap().len();
    b.click_text("В новой вкладке", safe).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(b.tabs().unwrap().len(), before + 1);
    assert_eq!(b.read_page(100).unwrap().title.expose(), "Вторая");

    // Хозяин щёлкнул другую вкладку: дело остаётся в своей, новая просьба берёт ту, что на виду.
    let tabs = b.tabs().unwrap();
    let other = tabs.iter().find(|t| t.title.expose() != "Вторая").unwrap();
    let title = other.title.expose().to_owned();
    b.activate(other.id.as_str()).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(b.read_page(100).unwrap().title.expose(), "Вторая");
    b.new_deed();
    assert_eq!(b.read_page(100).unwrap().title.expose(), title);
}

#[test]
#[ignore = "нужен настоящий Chromium: ALFRED_LIVE_CHROME"]
fn chromium_end_to_end() {
    let exe =
        std::env::var("ALFRED_LIVE_CHROME").unwrap_or_else(|_| "/usr/bin/google-chrome".into());
    let profile = std::env::temp_dir().join(format!("alfred-live-{}", std::process::id()));
    std::fs::create_dir_all(&profile).unwrap();
    let child = Command::new(exe)
        .args(chromium_args(&profile))
        .args(["--headless=new", "--no-sandbox", "--disable-gpu"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let _guard = Guard(child, profile.clone());
    let started = Instant::now();
    let mut b = loop {
        match attach_kind(&profile, BrowserKind::Chrome) {
            Ok(b) => break b,
            Err(_) if started.elapsed() < Duration::from_secs(20) => {
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => panic!("не подключился: {e}"),
        }
    };
    println!("запуск и подключение: {:?}", started.elapsed());
    let port = serve();
    let base = format!("http://127.0.0.1:{port}");

    let r = b.open(&format!("{base}/")).unwrap();
    assert!(r.loaded, "страница не загрузилась");
    assert_eq!(r.evidence.title.expose(), "Alfred Live");
    let page = b.read_page(2000).unwrap();
    assert!(
        page.text.expose().contains("Иголка"),
        "{:?}",
        page.text.expose()
    );
    assert_eq!(b.find_in_page("иголка").unwrap().total, 1);
    assert!(b.find_in_page("нет такого").is_err());

    b.fill_field("Имя", "Аня").unwrap();
    b.fill_field("Город", "рим").unwrap();
    assert!(b.fill_field("Пароль", "x").is_err(), "пароль не трогаем");
    assert!(b.fill_field("Когда", "завтра").is_err(), "дата не принята");
    b.fill_field("Когда", "2026-12-23").unwrap();
    let id = b.tabs().unwrap()[0].id.as_str().to_owned();
    assert_eq!(
        b.eval(&id, "document.querySelector('input[name=n]').value+'|'+document.querySelector('select').value")
            .unwrap(),
        "Аня|Рим"
    );

    assert!(
        !b.scroll(ScrollDir::Down).unwrap(),
        "страница и так вся видна"
    );
    b.open(&format!("{base}/inner")).unwrap();
    for (dir, moved) in [
        (ScrollDir::Up, false),
        (ScrollDir::Down, true),
        (ScrollDir::Bottom, true),
        (ScrollDir::Down, false),
        (ScrollDir::Top, true),
    ] {
        assert_eq!(b.scroll(dir).unwrap(), moved, "{dir:?}");
    }
    b.back().unwrap();
    b.click_text("Вторая страница", Reversibility::Reversible)
        .unwrap();
    let page = b.read_page(2000).unwrap();
    assert!(
        page.text.expose().contains("вторая страница"),
        "{:?}",
        page.text.expose()
    );
    b.back().unwrap();
    assert_eq!(b.read_page(100).unwrap().title.expose(), "Alfred Live");

    // вкладки: в том же окне, переключение по словам, закрытие
    let two = format!("{base}/two");
    b.open_new_tab(&two).unwrap();
    assert_eq!(b.tabs().unwrap().len(), 2);
    b.switch_tab("alfred").unwrap();
    assert_eq!(b.read_page(100).unwrap().title.expose(), "Alfred Live");
    b.switch_tab("вторая").unwrap();
    b.close_active_tab().unwrap();
    assert_eq!(b.tabs().unwrap().len(), 1);
    assert!(
        b.close_active_tab().is_err(),
        "последнюю вкладку не закрываем"
    );
    b.new_tab().unwrap();
    assert_eq!(b.tabs().unwrap().len(), 2);
    b.close_active_tab().unwrap();

    // скачивание: исполняемые типы отклоняются, обычный файл идёт
    assert!(b.download_link("установщик").is_err());
    b.switch_tab("alfred").unwrap();
    b.download_link("Скачать файл").unwrap();

    presses_and_the_tab_in_sight(&mut *b, &base, &profile);

    assert_ne!(b.screenshot().unwrap().base64(), "");
    for t in b.recent_timings() {
        println!("{:>14}: {:>7} мкс", t.op, t.micros);
    }
    b.close_browser().unwrap();
}
