//! Окно одной строкой для мозга.

use super::*;

fn brief(blocks: serde_json::Value) -> String {
    Inside::from(blocks).brief().unwrap()
}

#[test]
fn the_brain_reads_a_window_in_one_line() {
    let timer = |left: u32, on: bool| json!({"timer": {"secs": 600, "left": left, "on": on}});
    let watch = |passed: u32, on: bool| json!({"watch": {"passed": passed, "on": on}});
    let many: Vec<String> = (1..=40).map(|row| format!("д{row}")).collect();
    for (block, told) in [
        (json!({"head": "Чай"}), r#"head "Чай""#),
        (json!({"text": "Абзац"}), r#"text "Абзац""#),
        (json!({"note": ""}), "note empty"),
        (
            json!({"note": "раз\nдва", "name": "Мысли"}),
            r#"note "Мысли": "раз два""#,
        ),
        (
            json!({"list": ["хлеб", {"name": "сыр", "done": true}], "name": "Утро"}),
            r#"list "Утро" 2 rows, 1 ticked: хлеб, +сыр"#,
        ),
        (json!({"list": []}), "list empty"),
        (
            json!({"list": many}),
            "list 40+ rows: д1, д2, д3, д4, д5, д6, д7, д8, …",
        ),
        (timer(252, true), "timer running, 4:12 left of 10:00"),
        (timer(252, false), "timer paused, 4:12 left of 10:00"),
        (timer(600, false), "timer not started, 10:00"),
        (timer(0, false), "timer is over, it was 10:00"),
        (json!({"timer": 5400}), "timer not started, 1:30:00"),
        (watch(12, true), "watch running, 0:12"),
        (watch(12, false), "watch paused at 0:12"),
        (json!({"watch": true}), "watch not started"),
        (
            json!({"count": {"name": "Подходы", "at": 2, "goal": 5}}),
            r#"count "Подходы" 2 of 5"#,
        ),
        (
            json!({"slider": {"name": "Громкость", "low": 0, "high": 1, "at": 0.4}}),
            r#"slider "Громкость" from 0 to 1, now 0.4"#,
        ),
        (
            json!({"choice": {"name": "Размер", "of": ["S", "M"], "at": "M"}}),
            r#"choice "Размер" of S, M, now "M""#,
        ),
        (
            json!({"buttons": [{"name": "Пауза", "say": "поставь на паузу"}, {"name": "Дальше"}]}),
            r#"buttons "Пауза", "Дальше""#,
        ),
        (
            json!({"table": {"head": ["Имя", "Лет"], "rows": [["Анна", "30"]]}}),
            "table 1 row of Имя, Лет: Анна",
        ),
        (
            json!({"row": [{"picture": ["##"]}, {"clock": {"name": "Токио", "utc": 9}}]}),
            r#"picture; clock "Токио""#,
        ),
    ] {
        assert_eq!(brief(json!([block])), told);
    }
    assert_eq!(brief(json!([])), "empty");
    // В длинном окне видно прежде всего то, что можно нажать.
    let mut long: Vec<_> = (0..30)
        .map(|n| json!({"text": format!("абзац {n}")}))
        .collect();
    long.push(json!({"buttons": [{"name": "Старт", "say": "начни"}]}));
    let told = brief(json!(long));
    assert!(
        told.starts_with(r#"buttons "Старт"; text "абзац 0""#),
        "{told}"
    );
    assert!(told.chars().count() <= 400 && told.ends_with('…'), "{told}");
}

/// Ответ окна верен на тот миг, когда оно его дало: дальше часы идут, а в закрытом окне стоят.
#[test]
fn the_clocks_of_an_open_window_go_on_after_its_answer() {
    let inside = |left: u32, passed: u32, on: bool| {
        Inside::from(json!([{"row": [
            {"timer": {"secs": 600, "name": "Чай", "left": left, "on": on}},
            {"watch": {"passed": passed, "on": on}},
        ]}]))
    };
    let after = |secs| inside(540, 12, true).later(Some(Duration::from_secs(secs)));
    assert_eq!(after(40), inside(500, 52, true));
    assert_eq!(
        after(9_000).brief().unwrap(),
        r#"timer "Чай" is over, it was 10:00; watch running, 2:30:12"#
    );
    assert_eq!(inside(540, 12, true).later(None), inside(540, 12, false));
    let still = inside(540, 12, false);
    assert_eq!(still.later(Some(Duration::from_secs(40))), still);
}

#[test]
fn the_brain_knows_what_the_player_shows() {
    let listed = |title: &str, on: bool| {
        let rows = ["Сабр", "Шукр"];
        let told = json!({"title": title, "on": on, "section": "Лекции", "rows": rows});
        Inside::from(told).player().unwrap()
    };
    let rest = r#"section "Лекции"; rows: Сабр, Шукр"#;
    assert_eq!(listed("Сабр", true), format!("playing \"Сабр\"; {rest}"));
    assert_eq!(listed("Сабр", false), format!("paused on \"Сабр\"; {rest}"));
    assert_eq!(listed("", false), format!("nothing is playing; {rest}"));
    // Не говорил, значит неизвестно: «ничего не играет» было бы неправдой.
    assert_eq!(Inside::default().player(), None);
}
