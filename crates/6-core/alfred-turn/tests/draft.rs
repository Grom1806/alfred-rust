//! Документ по словам хозяина: мозг макета берётся за него, пока первый мозг ещё думает, а тот вместо
//! пересказа просьбы говорит `draw as said`.
#![allow(clippy::unwrap_used)]

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use alfred_desktop::FakeDesktop;
use alfred_domain::{AppId, ProtectionLevel};
use alfred_exec::{DraftOf, Drew, ExecConfig, FakeFiles, ForeignText, HandsError, Reread};
use alfred_turn::{
    CancelToken, FinalMode, ManualClock, MemoryIntentLog, PlanReply, Rounds, TurnConfig, TurnEngine,
};

type Engine = TurnEngine<FakeDesktop, ManualClock, MemoryIntentLog>;

/// Мозг макета: что ему отдали наперёд и что велели сделать.
#[derive(Default)]
struct Office {
    begun: Mutex<Vec<String>>,
    his: Mutex<Option<bool>>,
    source: Mutex<String>,
    made: Mutex<Vec<String>>,
    /// Перечитывает ли он документ после правки.
    rereads: AtomicBool,
    /// Ответ хозяину, который дал сам документ.
    answer: Mutex<Option<ForeignText>>,
}

impl Office {
    fn begun(&self) -> Vec<String> {
        std::mem::take(&mut self.begun.lock().unwrap())
    }

    fn made(&self) -> Vec<String> {
        std::mem::take(&mut self.made.lock().unwrap())
    }
}

impl alfred_exec::DrawHands for Office {
    fn edits(&self, app: &AppId) -> bool {
        ["excel", "word"].contains(&app.as_str())
    }

    fn think_ahead(&self, app: &AppId, phrase: &str, of: DraftOf, source: &ForeignText) {
        let line = format!("{of:?} {}: {phrase} [{}]", app.as_str(), source.expose());
        self.begun.lock().unwrap().push(line);
    }

    fn take_reread(&self) -> Option<Reread> {
        self.rereads.load(Ordering::Relaxed).then(|| Reread {
            text: ForeignText::new("Итого | 35400 | 2230".to_owned()),
            own: true,
            answer: self.answer.lock().unwrap().clone(),
        })
    }

    fn as_said(&self, new: bool) {
        *self.his.lock().unwrap() = Some(new);
    }

    fn source(&self, text: ForeignText) {
        text.expose().clone_into(&mut self.source.lock().unwrap());
    }

    fn draw(
        &self,
        app: Option<&AppId>,
        _by_hand: bool,
        topic: &str,
        _cancel: &dyn Fn() -> bool,
    ) -> Result<Drew, HandsError> {
        let whose = match self.his.lock().unwrap().take() {
            Some(true) => "его словами, новый",
            Some(false) => "его словами, открытый",
            None => "заданием",
        };
        let (app, source) = (app.unwrap().as_str(), self.source.lock().unwrap());
        let line = format!("{whose} {app}: {topic} [{}]", *source);
        self.made.lock().unwrap().push(line);
        Ok(Drew::Made {
            place: "Office".into(),
            failed: 0,
        })
    }
}

/// Просьба до ответа первого мозга: движок, мозг макета и первый экран.
fn asked(task: &str, front: Option<&str>, files: FakeFiles) -> (Engine, Arc<Office>, String) {
    let desk = FakeDesktop::new();
    if let Some(app) = front {
        let window = desk.add_window(AppId::new(app).unwrap());
        desk.set_foreground(window);
        desk.set_title(window, "Смета - Office");
    }
    let cfg = TurnConfig {
        protection: ProtectionLevel::Free,
        final_mode: FinalMode::AllClauses,
        exec: ExecConfig::default(),
        ..TurnConfig::default()
    };
    let office = Arc::new(Office::default());
    let mut e = TurnEngine::new(desk, ManualClock::new(), MemoryIntentLog::new(), cfg)
        .with_files(Arc::new(files))
        .with_draw(Arc::<Office>::clone(&office));
    e.set_task(task);
    e.think_ahead(task);
    let screen = e.screen_context_for(task).full;
    e.draft_ahead();
    (e, office, screen)
}

fn round(e: &mut Engine, lines: &str) -> PlanReply {
    let mut r = Rounds::default();
    e.run_round([lines], &mut r, &CancelToken::new(), &mut |_| {})
}

/// Записки лежат в файле: мозг макета получает их текст сразу, и строка первого мозга ничего не
/// пересказывает. Готовый документ второй строкой уже не новый.
#[test]
fn a_new_table_is_begun_with_the_files_he_named() {
    let task = "сделай в экселе таблицу по файлу улов";
    let files = || FakeFiles::with_names(&[]).with_text("улов.txt", "щук шесть");
    let (mut e, office, screen) = asked(task, None, files());
    assert!(screen.contains("`draw as said @ excel`"), "{screen}");
    let begun = office.begun();
    assert!(
        matches!(&begun[..], [one] if one.starts_with("New excel: сделай") && one.contains("щук шесть")),
        "{begun:?}"
    );
    round(&mut e, "draw as said @ excel\n");
    round(&mut e, "draw as said @ excel\n");
    round(&mut e, "draw As said, название Улов @ excel\n");
    let made = office.made();
    let starts = [
        format!("его словами, новый excel: {task} ["),
        format!("его словами, открытый excel: {task} ["),
        format!("заданием excel: {task}. название Улов ["),
    ];
    assert_eq!(made.len(), starts.len(), "{made:?}");
    for (made, start) in made.iter().zip(starts) {
        assert!(
            made.starts_with(&start) && made.contains("щук шесть"),
            "{made}"
        );
    }

    // Урок первый мозг делает сам.
    let (mut e, ..) = asked(task, None, files());
    assert!(!e.lesson_screen_for(task).full.contains("draw as said"));
}

/// Файла нет или прочитать его не вышло: из головы документ не начинается, и сказать «как он сказал»
/// первому мозгу нельзя.
#[test]
fn nothing_is_begun_without_the_file() {
    let task = "сделай в экселе таблицу по файлу улов";
    let (mut e, office, screen) = asked(task, None, FakeFiles::with_names(&["смета.txt"]));
    assert!(!screen.contains("draw as said"), "{screen}");
    let reply = round(&mut e, "draw as said @ excel\n");
    assert!(reply.more && reply.text.is_empty(), "{}", reply.text);
    assert!(office.begun().is_empty() && office.made().is_empty());
}

/// Что по словам не о документе или само по себе непонятно, первый мозг говорит своими словами.
#[test]
fn he_is_taken_at_his_word_only_about_a_document() {
    for (front, task, begun, offered) in [
        (None, "сделай таблицу расходов в экселе", "New excel", true),
        (Some("excel"), "добавь столбец сумма", "Open excel", true),
        (
            Some("excel"),
            "сделай новую таблицу в экселе",
            "New excel",
            true,
        ),
        (
            Some("excel"),
            "кто заработал больше всех",
            "Perhaps excel",
            false,
        ),
        (Some("excel"), "убери его", "", false),
        (
            Some("word"),
            "напиши в ворде заявление на отпуск",
            "Open word",
            true,
        ),
        (Some("word"), "нарисуй в ворде кота", "", false),
        (None, "сделай презентацию про сон", "", false),
        (None, "какая завтра погода", "", false),
    ] {
        let (mut e, office, screen) = asked(task, front, FakeFiles::with_names(&[]));
        assert_eq!(screen.contains("draw as said"), offered, "{task}: {screen}");
        let started = office.begun();
        if offered {
            assert!(
                matches!(&started[..], [one] if one.starts_with(begun)),
                "{task}: {started:?}"
            );
        }
        let app = if front == Some("word") {
            "word"
        } else {
            "excel"
        };
        round(&mut e, &format!("draw as said @ {app}\n"));
        assert_eq!(office.made().len(), usize::from(offered), "{task}");
    }
}

/// Таблица впереди только что изменена и перечитана: на диске лежит прежняя, и читать её незачем.
#[test]
fn the_open_document_is_not_read_from_the_disk_after_an_edit() {
    let task = "добавь столбец премия и создай на рабочем столе файл декабрь с итогом из сметы";
    for rereads in [true, false] {
        let files = FakeFiles::with_names(&["смета.xlsx"]);
        let (mut e, office, _) = asked(task, Some("excel"), files);
        office.rereads.store(rereads, Ordering::Relaxed);
        let mut r = Rounds::default();
        let lines = "draw столбец «Премия» @ excel\nread_file смета.xlsx\n";
        assert!(
            e.run_round([lines], &mut r, &CancelToken::new(), &mut |_| {})
                .more
        );
        let screen = e.screen_context_round(task, &r).unwrap().full;
        assert_eq!(
            screen.contains("its text after your change is above"),
            rereads
        );
        assert_eq!(screen.contains("35400"), rereads, "{screen}");
    }
}

/// Число, которого нет ни в документе, ни на экране, мозг угадал: оно не звучит, а мозг говорит заново
/// по документу. Ответил сам документ, и повторять за ним незачем (большие дела b032, 25.12).
#[test]
fn a_guessed_sum_is_not_said() {
    let task = "добавь столбец премия и скажи сколько всего премий";
    let guess = "draw as said\nsay Всего премий 3100.\ndone";
    let (mut e, office, _) = asked(task, Some("excel"), FakeFiles::with_names(&[]));
    office.rereads.store(true, Ordering::Relaxed);
    let mut r = Rounds::default();
    let first = e.run_round([guess], &mut r, &CancelToken::new(), &mut |_| {});
    assert!(first.more && !first.text.contains("3100"), "{}", first.text);
    assert!(
        r.steps_block().contains("not said to the owner"),
        "{}",
        r.steps_block()
    );
    let then = "say Всего премий 2230.\ndone";
    let then = e.run_round([then], &mut r, &CancelToken::new(), &mut |_| {});
    assert!(!then.more && then.text.contains("2230"), "{}", then.text);

    let (mut e, office, _) = asked(task, Some("excel"), FakeFiles::with_names(&[]));
    office.rereads.store(true, Ordering::Relaxed);
    let answer = ForeignText::new("Премий на 2230 рублей.".to_owned());
    *office.answer.lock().unwrap() = Some(answer);
    let told = round(
        &mut e,
        "draw as said\nsay Всего премий 3100. Первый Олег.\ndone",
    );
    assert!(!told.more && !told.text.contains("3100"), "{}", told.text);
    assert!(told.text.contains("Первый Олег"), "{}", told.text);
}
