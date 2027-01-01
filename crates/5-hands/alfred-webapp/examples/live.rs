//! Живая проверка: обойти и выучить сайт в уже запущенном браузере Альфреда (профиль с файлом
//! порта). Только для учебных площадок на своей машине.
//!
//! `cargo run -p alfred-webapp --example live -- ПРОФИЛЬ АДРЕС ПАПКА_КНИГ`
#![allow(clippy::print_stdout, clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;

use alfred_lessons::Book;
use alfred_web::{BrowserKind, launch::attach_kind};
use alfred_webapp::{Guard, Platforms, SiteBook, app_name, learn_site};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (profile, url, dir) = (PathBuf::from(&args[1]), &args[2], PathBuf::from(&args[3]));
    let mut browser = attach_kind(&profile, BrowserKind::Chrome).expect("браузер не подключился");
    let mut sites = SiteBook::open(dir.join("sites.json"));
    let mut book = Book::open(&dir.join("mastery.jsonl")).expect("книга");
    let began = std::time::Instant::now();
    let report = learn_site(
        &mut *browser,
        url,
        &Guard::local_only().allow_practice(&origin_arg(url)),
        &Platforms::builtin(),
        &mut sites,
        &mut book,
        &alfred_webapp::Watch::none(),
    )
    .expect("обход не удался");
    println!(
        "сайт {} платформа {:?} версия {} за {:?}",
        report.site.host,
        report.site.platform,
        report.site.version,
        began.elapsed()
    );
    for n in &report.site.pages {
        println!(
            "  {:<28} {:?} полей {} строк {} acts {:?} путь {}",
            n.key,
            n.kind,
            n.know.fields,
            n.know.rows,
            n.know.acts,
            n.path
                .iter()
                .map(|h| h.label.as_ref())
                .collect::<Vec<_>>()
                .join(" > ")
        );
    }
    println!("пропущено ссылок: {}", report.site.skipped);
    for l in &report.lessons {
        println!("урок {} → {:?}", l.href, l.learned);
    }
    println!("книга: {}", app_name(&report.site));
    println!("{}", alfred_webapp::brief::brief(&report.site, &book, 1500));
    // Режим «сделай»: заполнить форму словами хозяина выученным способом.
    if let Some(task) = args.get(4) {
        let note = report
            .site
            .find(&args[5])
            .expect("страница не найдена")
            .clone();
        let key = alfred_lessons::Key {
            app: app_name(&report.site),
            skill: alfred_webapp::learn::skill_for(&note),
        };
        let way = book
            .get(&key, &report.site.version)
            .and_then(|r| alfred_webapp::Way::parse(&r.way))
            .expect("способ не выучен");
        let pairs: Vec<(String, String)> = task
            .split(';')
            .filter_map(|kv| kv.split_once('='))
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect();
        let refs: Vec<(&str, &str)> = pairs
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        let origin = &url[..url.find("://").unwrap()
            + 3
            + url[url.find("://").unwrap() + 3..]
                .find('/')
                .unwrap_or(url.len())];
        let plats = Platforms::builtin();
        let entry = report.site.pages[0].href.to_string();
        let mut hands = alfred_webapp::hands::Hands::new(&mut *browser, &plats, way);
        println!("go: {:?}", hands.go(origin, &entry, &note));
        println!("fill: {:?}", hands.fill(&refs, &|| false));
        println!("save: {:?}", hands.save());
    }
}

/// `схема://хост:порт` из адреса: хозяин называет учебную площадку явно.
fn origin_arg(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |x| x.1);
    rest.split('/').next().unwrap_or(rest).to_owned()
}
