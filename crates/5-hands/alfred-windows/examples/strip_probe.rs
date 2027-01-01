//! Что Windows рассказывает о полосе вкладок открытых браузеров. Только чтение: ничего не нажимается и
//! не выводится вперёд, заголовки не печатаются, одни числа и места.
//!
//! `cargo run --release -p alfred-windows --example strip_probe`

#![allow(clippy::print_stdout)]

#[cfg(windows)]
fn main() {
    use std::time::{Duration, Instant};

    use alfred_desktop::{Desktop, UiElement, UiHands, UiQuery, UiRole};
    use alfred_windows::WindowsDesktop;

    fn told(all: &[UiElement]) -> String {
        let of = |role| all.iter().filter(move |e| e.role == role);
        let bare = of(UiRole::Tab).filter(|e| e.rect.is_none()).count();
        let unnumbered = of(UiRole::Tab).filter(|e| !e.numbered()).count();
        let places = |role| -> Vec<_> {
            let rects = of(role).map(|e| e.rect);
            let four = rects.map(|r| r.map(|r| (r.left, r.top, r.right, r.bottom)));
            four.take(4).collect()
        };
        format!(
            "всего {}, вкладок {} (без места {bare}, без номера {unnumbered}) {:?}, страницы {:?}",
            all.len(),
            of(UiRole::Tab).count(),
            places(UiRole::Tab),
            places(UiRole::Document),
        )
    }

    let desk = WindowsDesktop::new();
    let mut windows = Vec::new();
    for app in desk.open_apps().unwrap_or_default() {
        windows.extend(desk.find_app(&app).unwrap_or_default());
    }
    windows.extend(desk.foreground().ok().flatten());
    windows.sort_by_key(|w| w.handle);
    windows.dedup_by_key(|w| w.handle);
    let mut seen = 0;
    for window in windows {
        let exe = desk.window_exe(window).ok().flatten().unwrap_or_default();
        if !alfred_domain::is_browser(&exe) {
            continue;
        }
        seen += 1;
        println!("{exe}, окно {seen}");
        // Первый ответ только что разбуженного дерева бывает пустым.
        for look in 1..=6 {
            let began = Instant::now();
            let own = desk.outside_documents(window);
            let own_ms = began.elapsed().as_millis();
            let own = own.map_or_else(|e| format!("{e:?}"), |all| told(&all));
            println!("  {look}: без страниц {own_ms} мс: {own}");
            for page in desk.outside_documents(window).unwrap_or_default() {
                if page.role == UiRole::Document && look == 6 {
                    let value = desk.read(window, &page, Duration::from_secs(1));
                    let named = value.is_ok_and(|s| s.value.is_some_and(|v| !v.is_empty()));
                    let id = &page.automation_id;
                    println!(
                        "     страница «{id}»: место {:?}, адрес назван: {named}",
                        page.rect
                    );
                }
            }
            if look == 1 || look == 6 {
                let began = Instant::now();
                let all = desk.find(window, &UiQuery::new("", None));
                let ms = began.elapsed().as_millis();
                let cut = desk.partial(window);
                let all = all.map_or_else(|e| format!("{e:?}"), |all| told(&all));
                println!("     всё окно {ms} мс, обрезано {cut}: {all}");
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }
    println!("окон браузеров: {seen}");
}

#[cfg(not(windows))]
fn main() {
    println!("Проба работает только на Windows.");
}
