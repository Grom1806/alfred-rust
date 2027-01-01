//! Проба: `ocr_probe [--lang ru] файл.png ...` печатает время и текст со строками и рамками.
#![allow(clippy::print_stdout)]

#[cfg(not(windows))]
fn main() {
    println!("распознавание есть только на Windows");
}

#[cfg(windows)]
fn main() {
    use std::time::Instant;

    let mut lang: Option<String> = None;
    let mut files = Vec::new();
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        if a == "--lang" {
            lang = it.next();
        } else {
            files.push(a);
        }
    }
    match alfred_ocr::available_languages() {
        Ok(l) => println!("languages: {l:?}"),
        Err(e) => println!("languages error: {e}"),
    }
    for f in files {
        let Ok(bytes) = std::fs::read(&f) else {
            println!("{f}: не читается");
            continue;
        };
        for pass in ["cold/1", "warm/2", "warm/3"] {
            let t = Instant::now();
            let r = alfred_ocr::recognize(&bytes, lang.as_deref());
            let ms = t.elapsed().as_millis();
            match r {
                Ok(r) => {
                    println!(
                        "{f} [{pass}] {ms} ms lang={} lines={}",
                        r.language,
                        r.lines.len()
                    );
                    if pass == "cold/1" {
                        for l in &r.lines {
                            println!(
                                "  ({:.0},{:.0},{:.0},{:.0}) {}",
                                l.rect.x, l.rect.y, l.rect.w, l.rect.h, l.text
                            );
                        }
                    }
                }
                Err(e) => println!("{f} [{pass}] {ms} ms ERR {e}"),
            }
        }
    }
}
