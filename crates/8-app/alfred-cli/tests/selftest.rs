//! `alfred --selftest` целиком: настоящий двоичный файл, таблица и код выхода.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::process::Command;

fn alfred() -> Command {
    Command::new(env!("CARGO_BIN_EXE_alfred"))
}

#[test]
fn selftest_runs_every_function_and_no_row_fails() {
    let out = alfred().arg("--selftest").output().unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(
        out.status.success(),
        "{text}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let mut lines = text.lines();
    let header = lines.next().unwrap();
    assert!(header.starts_with("функция") && header.contains("итог") && header.ends_with("мс"));
    // Строки таблицы: «имя | итог | мс»; разделитель и итоговая строка не считаются.
    let rows: Vec<Vec<&str>> = lines
        .filter(|l| l.matches(" | ").count() == 2)
        .map(|l| l.split(" | ").map(str::trim).collect())
        .collect();
    assert!(rows.len() >= 30, "строк мало: {}\n{text}", rows.len());
    // Итог строки: «ok» или «пропуск: …». Пропуск не провал, но и не успех: он допустим только
    // для Корзины Windows (путь хранения неизвестен, возврат делает хозяин вручную).
    for row in &rows {
        let skipped = row[1].starts_with("пропуск: ");
        assert!(row[1] == "ok" || skipped, "{row:?}\n{text}");
        if skipped {
            assert!(
                cfg!(windows) && row[0] == "верни как было (удаление)",
                "неожиданный пропуск: {row:?}\n{text}"
            );
        }
        assert!(row[2].parse::<u128>().is_ok(), "{row:?}");
    }
    let skips = rows.iter().filter(|r| r[1] != "ok").count();
    assert_eq!(skips, usize::from(cfg!(windows)), "{text}");
    // Главные семейства фраз присутствуют в таблице.
    for family in [
        "открыть программу",
        "закрыть программу",
        "свернуть окно",
        "развернуть окно",
        "вывести окно вперёд",
        "нажать кнопку",
        "напечатать текст",
        "пройти по меню",
        "настройка: громкость",
        "верни как было (настройка)",
        "сайт по названию",
        "поиск",
        "прочитать страницу",
        "назад",
        "прокрутить",
        "нажать текст на странице",
        "найти файл",
        "открыть файл",
        "копировать файл",
        "перенести файл",
        "переименовать файл",
        "удалить файл в корзину",
        "запомнить",
        "вспомнить",
        "забыть",
        "напоминание: создать",
        "таймер: создать",
        "план из ответа мозга (кусками)",
    ] {
        assert!(rows.iter().any(|r| r[0] == family), "нет строки «{family}»");
    }
    let last = text.trim_end().lines().last().unwrap();
    assert!(last.ends_with("провалов: 0"), "{last}");
    assert!(last.contains(&format!("пропусков: {skips},")), "{last}");
}

#[test]
fn selftest_never_touches_owner_data() {
    let home = std::env::temp_dir().join(format!("alfred-st-home-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    let out = alfred()
        .arg("--selftest")
        .env("HOME", &home)
        .env("XDG_DATA_HOME", home.join("data"))
        .env_remove("LOCALAPPDATA")
        .output()
        .unwrap();
    assert!(out.status.success());
    // Данные хозяина (память, дела) не созданы: проверки жили во временной папке.
    assert!(
        !home.join("data").exists(),
        "самопроверка писала в данные хозяина"
    );
    std::fs::remove_dir_all(&home).unwrap();
}

#[test]
fn selftest_with_real_off_windows_skips_and_still_passes() {
    if cfg!(windows) {
        return;
    }
    let out = alfred().args(["--selftest", "--real"]).output().unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(out.status.success(), "{text}");
    assert!(text.contains("пропуск: только Windows"), "{text}");
}

#[test]
fn unknown_flag_still_exits_with_usage_code() {
    let out = alfred().arg("--selftest-nope").output().unwrap();
    assert_eq!(out.status.code(), Some(2));
}

/// Проба на ПК узнаёт конец просьбы по строке, а не по тишине: после кода ещё может думать мозг.
#[test]
fn text_mode_says_when_it_waits_for_the_next_phrase() {
    use std::io::Write as _;
    use std::process::Stdio;
    let mut child = alfred()
        .arg("--events")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let phrases = "открой блокнот\nпоставь громкость 30\n";
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(phrases.as_bytes()).unwrap();
    drop(stdin);
    let out = String::from_utf8(child.wait_with_output().unwrap().stdout).unwrap();
    let turns: Vec<&str> = out.split("(жду просьбу)\n").collect();
    // До первой просьбы, между просьбами и после второй.
    assert_eq!(turns.len(), 4, "{out}");
    assert!(turns[1].contains("тайминг:") && turns[2].contains("тайминг:"));
}
