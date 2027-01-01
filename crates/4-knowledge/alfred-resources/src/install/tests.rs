//! Тесты установки.

use super::*;

/// Архив `app.asar` из одного файла.
fn packed(body: &str) -> Vec<u8> {
    let header = format!(
        r#"{{"files":{{"main.js":{{"size":{},"offset":"0"}}}}}}"#,
        body.len()
    );
    let len = u32::try_from(header.len()).unwrap_or(0);
    let mut out = Vec::new();
    for word in [4, len + 8, len + 4, len] {
        out.extend(word.to_le_bytes());
    }
    out.extend(header.bytes());
    out.extend(body.bytes());
    out
}

#[test]
fn menu_from_the_archive_and_keys_from_the_manual() {
    let dir = std::env::temp_dir().join(format!("alfred-install-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let js = r#"m=[{label:"&New File...",accelerator:"CmdOrCtrl+N",click:()=>a({x:1})},
        {label:t("skip"),accelerator:"Ctrl+K"},{"label":"Найти","accelerator":"Ctrl+F"}]"#;
    let help = "<table><tr><td><kbd>Ctrl</kbd>+<kbd>G</kbd></td><td>Go to line</td></tr>\
                <tr><td>Ctrl+N</td><td>Old name</td></tr><tr><td>B</td><td>Brush</td></tr></table>";
    let made = fs::create_dir_all(dir.join("resources"))
        .and_then(|()| fs::create_dir_all(dir.join("help/en")))
        .and_then(|()| fs::write(dir.join("resources/app.asar"), packed(js)))
        .and_then(|()| fs::write(dir.join("help/en/keys.html"), help));
    assert!(made.is_ok(), "{made:?}");
    let raw = read_install(&dir.join("app.exe"));
    let got: Vec<(&str, &str)> = raw
        .menus
        .iter()
        .zip(&raw.accels)
        .map(|(m, a)| (m.path.as_str(), a.chord.as_str()))
        .collect();
    assert_eq!(
        got,
        [
            ("New File", "ctrl+n"),
            ("Найти", "ctrl+f"),
            ("Go to line", "ctrl+g")
        ]
    );
    let _ = fs::remove_dir_all(&dir);
}
