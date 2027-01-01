//! Собирает фразы ответов кода из `src/reply*` списком: «Открыл {name}.». По нему голос узнаёт свои
//! слова и места в них, и второй список рядом с кодом вести не нужно.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::{env, fs, io};

fn main() -> io::Result<()> {
    println!("cargo::rerun-if-changed=src");
    let mut files = Vec::new();
    for entry in fs::read_dir("src")? {
        let path = entry?.path();
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if !name.starts_with("reply") {
            continue;
        }
        if path.is_dir() {
            for inner in fs::read_dir(&path)? {
                files.push(inner?.path());
            }
        } else {
            files.push(path);
        }
    }
    let mut found = BTreeSet::new();
    for file in files.iter().filter(|f| speaks(f)) {
        literals(&fs::read_to_string(file)?, &mut found);
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap_or_default());
    let list: Vec<String> = found.into_iter().collect();
    fs::write(out.join("reply_shapes.rs"), format!("&{list:?}"))
}

/// Проверки и вопросы хозяину сюда не идут.
fn speaks(file: &Path) -> bool {
    file.extension().is_some_and(|e| e == "rs")
        && file.file_stem().is_some_and(|n| n != "tests" && n != "ask")
}

/// Строки кода, которые похожи на целый ответ.
fn literals(code: &str, found: &mut BTreeSet<String>) {
    let code = code.split("#[cfg(test)]").next().unwrap_or(code);
    let mut chars = code.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '/' if chars.peek() == Some(&'/') => {
                chars.by_ref().find(|c| *c == '\n');
            }
            // `'"'`: это знак, а не начало строки.
            '\'' if chars.peek() == Some(&'"') => {
                chars.next();
            }
            '"' => {
                let mut text = String::new();
                while let Some(c) = chars.next().filter(|c| *c != '"') {
                    if c != '\\' {
                        text.push(c);
                        continue;
                    }
                    match chars.next() {
                        Some('\n') => while chars.next_if(|c| c.is_whitespace()).is_some() {},
                        Some('n') => text.push('\n'),
                        Some(other) => text.push(other),
                        None => {}
                    }
                }
                if whole(&text) {
                    found.insert(text);
                }
            }
            _ => {}
        }
    }
}

fn whole(text: &str) -> bool {
    let russian = |c: char| matches!(c, 'а'..='я' | 'А'..='Я' | 'ё' | 'Ё');
    text.ends_with('.')
        && !text.contains(['?', '\n'])
        && text.starts_with(|c: char| c.is_uppercase() || c == '{' || c == '«')
        && text.contains(russian)
}
