//! Живая проверка на настоящем Chromium (не входит в обычный прогон):
//! `ALFRED_LIVE_CHROME=/usr/bin/google-chrome cargo test -p alfred-webapp --test live_form -- --ignored`.
//!
//! «Сохранено» говорится, только когда сайт и правда сохранил.

#![allow(clippy::unwrap_used)]

use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::process::{Command, Stdio};
use std::time::Duration;

use alfred_web::launch::{attach_kind, chromium_args};
use alfred_web::{Browser, BrowserKind};
use alfred_webapp::{Hands, Miss, Platforms, Way};

/// Форма, которая отправляется на `/ответ`; `said` стоит плашкой над ней.
fn form(action: &str, said: &str) -> String {
    let plate = if said.is_empty() {
        String::new()
    } else {
        format!("<div role=status>{said}</div>")
    };
    format!(
        "<!doctype html><meta charset=utf-8><title>Клиенты</title><nav><a href=/list>Список</a></nav>\
         <main>{plate}<form method=post action=/{action}><label>Имя <input name=n required></label>\
         <label>Город <input name=c></label><button>Сохранить</button></form></main>"
    )
}

/// `/new/X` это форма, её отправка попадает на `/X`.
fn answer(path: &str) -> (&'static str, String) {
    match path {
        "/taken" => ("422 Unprocessable Content", form("taken", "")),
        "/again" => ("200 OK", form("again", "")),
        "/plain" => ("200 OK", form("plain", "Имя уже занято")),
        "/kept" => (
            "200 OK",
            form("kept", "Сохранено. Поля со звёздочкой обязательны"),
        ),
        // Сайт ещё сохраняет, а потом отказывает.
        "/slow" => (
            "200 OK",
            form(
                "slow",
                "Сохранение…<script>const say=(t,ms)=>setTimeout(()=>{document\
                 .querySelector('[role=status]').textContent=t},ms);\
                 say('Wird gespeichert…',500);say('Ошибка: имя занято',1500)</script>",
            ),
        ),
        "/moved" => ("303 See Other\r\nLocation: /list", String::new()),
        "/list" => (
            "200 OK",
            "<!doctype html><meta charset=utf-8><title>Список</title><table><tr><th>Имя<th>Город\
             <tbody><tr><td>Иван<td>Рим</table>"
                .into(),
        ),
        p => ("200 OK", form(p.trim_start_matches("/new/"), "")),
    }
}

fn serve() -> u16 {
    let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut s in l.incoming().flatten() {
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                let n = s.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).into_owned();
                let (status, body) = answer(req.split_whitespace().nth(1).unwrap_or("/"));
                let _ = write!(
                    s,
                    "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\n\
                     Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            });
        }
    });
    port
}

fn save(b: &mut dyn Browser, port: u16, case: &str) -> Result<bool, Miss> {
    let tab = b
        .open(&format!("http://127.0.0.1:{port}/new/{case}"))
        .unwrap()
        .tab;
    let plats = Platforms::builtin();
    let mut hands = Hands::new(b, &plats, Way::all().remove(0)).at(tab);
    hands.fill(&[("Имя", "Иван"), ("Город", "Рим")], &|| {
        false
    })?;
    hands.save().map(|d| d.saved)
}

#[test]
#[ignore = "нужен настоящий Chromium"]
fn saved_is_said_only_when_the_site_saved() {
    let exe = std::env::var("ALFRED_LIVE_CHROME").unwrap();
    let profile = std::env::temp_dir().join(format!("alfred-live-form-{}", std::process::id()));
    std::fs::create_dir_all(&profile).unwrap();
    let mut chrome = Command::new(exe)
        .args(chromium_args(&profile))
        .args(["--headless=new", "--no-sandbox"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let port = serve();
    let mut b = (0..100)
        .find_map(|_| {
            std::thread::sleep(Duration::from_millis(100));
            attach_kind(&profile, BrowserKind::Chrome).ok()
        })
        .unwrap();
    let got: Vec<_> = ["taken", "again", "plain", "slow", "kept", "moved"]
        .into_iter()
        .map(|c| (c, save(&mut *b, port, c)))
        .collect();
    let _ = chrome.kill();
    let _ = chrome.wait();
    let _ = std::fs::remove_dir_all(&profile);
    assert_eq!(
        got,
        [
            ("taken", Ok(false)),
            ("again", Err(Miss::NoAnswer)),
            ("plain", Ok(false)),
            ("slow", Ok(false)),
            ("kept", Ok(true)),
            ("moved", Ok(true)),
        ]
    );
}
