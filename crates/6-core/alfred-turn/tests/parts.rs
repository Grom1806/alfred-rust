//! Просьба из нескольких частей не кончается на первой: ответ руки доходит до мозга, и по нему он
//! делает остальное. 24.12 «какой файл последний и о чём он» останавливалось на имени файла, а
//! «запиши абзац со страницы в файл» кончалось отказом.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use alfred_desktop::{Desktop, FakeDesktop, LaunchScript};
use alfred_domain::{AppId, EndedBy, Origin, ProtectionLevel, TurnEvent, WindowRef};
use alfred_exec::{ExecConfig, FakeFiles, FakeTasks, FakeWeb};
use alfred_turn::{
    CancelToken, FinalMode, Looked, ManualClock, MemoryIntentLog, PlanReply, Rounds, ScreenBuilt,
    SkillRun, StepCheck, TurnConfig, TurnEngine, TurnInput,
};

const WEATHER: &str = "Завтра дождь, 7 градусов.";

struct Deed {
    e: TurnEngine<FakeDesktop, ManualClock, MemoryIntentLog>,
    files: Arc<FakeFiles>,
    web: Arc<FakeWeb>,
    tasks: Arc<FakeTasks>,
    rounds: Rounds,
    /// Что из просьбы осталось мозгу.
    rest: String,
    /// Его первый экран.
    first: ScreenBuilt,
}

/// Хозяин сказал `task`, и вся просьба досталась мозгу.
fn deed(task: &'static str) -> Deed {
    let d = begin(task, LaunchScript::OpensWindowAfter { polls: 1 });
    assert_eq!(d.rest, task);
    d
}

/// Хозяин сказал `task`: что понял код, он сделал сам, остальное за мозгом. `notepad`: как
/// открывается блокнот.
fn begin(task: &'static str, notepad: LaunchScript) -> Deed {
    with_files(task, notepad, &["договор аренды.pdf"])
}

/// То же, а в «Загрузках» лежат файлы `names`.
fn with_files(task: &'static str, notepad: LaunchScript, names: &[&str]) -> Deed {
    let files = Arc::new(FakeFiles::with_names(names));
    let web = FakeWeb::new().with_page("Нашлось в интернете.");
    let web = Arc::new(web.with_weather(WEATHER, "погода завтра Гейдельберг"));
    let tasks = Arc::new(FakeTasks::new());
    let d = FakeDesktop::new();
    d.install(AppId::new("notepad").unwrap(), notepad);
    let cfg = TurnConfig {
        protection: ProtectionLevel::Free,
        final_mode: FinalMode::AllClauses,
        exec: ExecConfig::default(),
        ..TurnConfig::default()
    };
    let mut e = TurnEngine::new(d, ManualClock::new(), MemoryIntentLog::new(), cfg)
        .with_files(Arc::<FakeFiles>::clone(&files))
        .with_web(Arc::<FakeWeb>::clone(&web))
        .with_tasks(Arc::<FakeTasks>::clone(&tasks));
    let (origin, stop) = (Origin::OWNER_VOICE, CancelToken::new());
    let heard = e.handle(TurnInput { text: task, origin }, &stop);
    let rest = heard.for_brain(task).unwrap().to_owned();
    if rest != task {
        let known = e.run_skill_rest((task, &rest), &heard, origin, &stop);
        assert!(matches!(known, SkillRun::Miss), "{known:?}");
    }
    let first = e.screen_context_for(&rest);
    Deed {
        e,
        files,
        web,
        tasks,
        rounds: Rounds::default(),
        rest,
        first,
    }
}

impl Deed {
    /// Один ответ мозга.
    fn round(&mut self, lines: &str) -> PlanReply {
        let stop = CancelToken::new();
        let reply = self
            .e
            .run_round([lines], &mut self.rounds, &stop, &mut |_| {});
        assert!(!reply.more || reply.page.is_none(), "{reply:?}");
        reply
    }

    /// Что мозг видит перед следующим ответом.
    fn screen(&mut self) -> ScreenBuilt {
        self.e
            .screen_context_round(&self.rest, &self.rounds)
            .unwrap()
    }
}

fn refused(reply: &PlanReply) -> bool {
    reply.events.iter().any(|e| {
        matches!(e, TurnEvent::Policy { decision, .. }
            if *decision != alfred_domain::PolicyDecision::Allow)
    })
}

/// Кто закончил дело, по журналу.
fn ended(reply: &PlanReply) -> Option<(EndedBy, bool)> {
    reply.events.iter().find_map(|e| match e {
        TurnEvent::Ended { by, rule } => Some((*by, rule.is_some())),
        _ => None,
    })
}

#[test]
fn the_journal_tells_who_ended_the_deed() {
    let mut d = deed("какой файл я скачал последним и о чём он");
    assert_eq!(ended(&d.round("new_files\ndone\n")), None, "дело ещё идёт");
    let by_brain = d.round("say Это билет.\ndone\n");
    assert_eq!(ended(&by_brain), Some((EndedBy::Brain, false)));
    // Номера на экране нет, а мозг жмёт его снова и снова: дело кончило правило, и видно какое.
    let mut d = deed("какой файл я скачал последним и о чём он");
    let by_rule = (0..10).find_map(|_| {
        let reply = d.round("press #99\n");
        if reply.more {
            d.screen();
            return None;
        }
        ended(&reply)
    });
    assert_eq!(by_rule, Some((EndedBy::Rule, true)));
}

/// Код находил файл и на этом кончал, а просили ещё и сказать, где он.
#[test]
fn what_was_asked_of_the_found_file_reaches_the_brain() {
    let opens = LaunchScript::OpensWindowAfter { polls: 1 };
    let task = "найди на диске файл билет и пришли мне путь к нему голосом";
    let d = with_files(task, opens, &["билет.pdf"]);
    assert_eq!(d.rest, "пришли мне путь к нему голосом");
    assert!(d.first.full.contains("билет.pdf"), "{}", d.first.full);
}

#[test]
fn the_last_file_is_found_read_and_told() {
    let mut d = deed("какой файл я скачал последним и о чём он");
    // Мозг счёл дело готовым, а ответа ещё не видел.
    let first = d.round("new_files\ndone\n");
    assert!(first.more, "{first:?}");
    let screen = d.screen();
    assert!(screen.full.contains("билет.pdf"), "{}", screen.full);
    assert!(!screen.redacted.contains("билет"), "{}", screen.redacted);
    // Имени файла хозяин не говорил: его назвала рука, поэтому прочитать можно.
    assert!(d.round("pdf_read билет.pdf\n").more);
    assert!(d.screen().full.contains("Срок оплаты: 5 января"));
    let last = d.round("say Это билет, платить до пятого января.\ndone\n");
    assert_eq!(
        (last.more, &*last.text),
        (false, "Это билет, платить до пятого января.")
    );
    assert_eq!(d.files.calls().last().unwrap(), "pdf read билет.pdf");
}

#[test]
fn what_was_read_goes_only_where_the_owner_asked() {
    let mut d = deed("прочитай договор аренды и запиши срок оплаты в файл оплата");
    // Запись написана раньше, чем пришёл текст: она была бы выдумкой.
    let first = d.round("pdf_read договор аренды\nwrite_file оплата | до марта\ndone\n");
    assert!(first.more, "{first:?}");
    assert_eq!(d.files.calls(), ["pdf read договор аренды"]);
    assert!(d.screen().full.contains("Срок оплаты: 5 января"));
    let stray = d.round("delete_file договор аренды\n");
    assert!(stray.more && refused(&stray), "{stray:?}");
    assert_eq!(d.files.calls().len(), 1);
    d.screen();
    let wrote = d.round("write_file оплата | Срок оплаты: 5 января\ndone\n");
    // Одной строке отказано: мозг подтверждает, что просьба и без неё сделана.
    assert!(wrote.more && !refused(&wrote), "{wrote:?}");
    let last = d.round("done\n");
    assert!(!last.more && !refused(&last), "{}", d.screen().full);
    let calls = d.files.calls();
    assert!(calls.last().unwrap().ends_with("Срок оплаты: 5 января"));
}

/// 25.12: таблица уже лежала, а мозг дописал `write_file расходы.xlsx | open`, и рядом встал
/// «расходы.xlsx.txt» со словом «open». Документ собирает `draw`, об этом мозг и слышит.
#[test]
fn a_table_is_not_written_as_plain_words() {
    let mut d = deed("сделай в папке отчёты таблицу расходы и файл итог");
    let wrong = d.round("write_file расходы.xlsx > отчёты | open\n");
    assert!(wrong.more, "{wrong:?}");
    assert_eq!(d.files.calls(), Vec::<String>::new());
    let screen = d.screen().full;
    assert!(
        screen.contains("not plain text; `draw` makes it"),
        "{screen}"
    );
    d.round("write_file итог > отчёты | Итого 120\ndone\n");
    assert!(d.files.calls().last().unwrap().contains("Итого 120"));
}

/// Открыв папку, мозг ещё круг или два смотрел на её окно (25.12): имена называет сама рука.
#[test]
fn an_opened_folder_tells_what_lies_in_it() {
    let names = ["аптека", "рецепт.txt"];
    let task = "глянь в папке аптека, сколько таблеток пить";
    let mut d = with_files(task, LaunchScript::NothingAppears, &names);
    // Папка только открыта, а спрашивали о таблетках.
    let opened = d.round("open_folder аптека\n");
    assert!(opened.more, "{opened:?}");
    let screen = d.screen();
    assert!(screen.full.contains("рецепт.txt"), "{}", screen.full);
    assert!(!screen.redacted.contains("рецепт"), "{}", screen.redacted);
    assert!(d.round("read_file рецепт\n").more);
    assert_eq!(d.files.calls().last().unwrap(), "pdf read рецепт");
    // Просили только открыть: содержимое дела не затягивает.
    let task = "открой какую-нибудь папку с лекарствами";
    let mut d = with_files(task, LaunchScript::NothingAppears, &names);
    let opened = d.round("open_folder аптека\ndone\n");
    assert!(!opened.more, "{opened:?}");
    assert!(!opened.text.contains("рецепт"), "{}", opened.text);
}

/// Мозг оборвал ответ на половине просьбы: дело возвращается ему, но только раз. Спросил хозяина,
/// значит, ждёт его.
#[test]
fn a_reply_cut_short_goes_on() {
    let task = "узнай погоду в гейдельберге на завтра и открой блокнот";
    let mut d = deed(task);
    let first = d.round("open notepad\n");
    assert!(first.more, "{first:?}");
    assert!(d.screen().full.contains("not finished"));
    let again = d.round("wait 1\n");
    assert!(!again.more, "{again:?}");
    let asked = deed(task).round("say Погоду на утро или на день?\n");
    assert!(!asked.more, "{asked:?}");
}

/// Часть в просьбе одна, и мозг открыл файл. Кончил без `done`: он шёл дальше, а хозяин ответа ещё не
/// слышал (25.12). Возвращается дело один раз. Сказал `done`: открыть и просили.
#[test]
fn an_opened_file_without_the_last_word_is_not_the_end() {
    let task = "сколько платить по договору аренды";
    let mut d = deed(task);
    let first = d.round("open_file договор аренды\n");
    assert!(first.more, "{first:?}");
    assert!(d.screen().full.contains("not finished"));
    let again = d.round("open_file договор аренды\n");
    assert!(!again.more, "{again:?}");
    let whole = deed("покажи договор аренды").round("open_file договор аренды\ndone\n");
    assert!(!whole.more, "{whole:?}");
}

/// Файл нашёл код, а дату скажет мозг: ответ руки он видит сразу, без лишнего круга.
#[test]
fn what_the_code_found_reaches_the_brain() {
    let task = "найди файл договор и скажи его дату";
    let mut d = begin(task, LaunchScript::NothingAppears);
    assert_eq!(d.rest, "скажи его дату");
    assert!(d.first.full.contains("23.12.2026"), "{}", d.first.full);
    assert!(!d.first.redacted.contains("договор"));
    let last = d.round("say Договор от двадцать третьего декабря.\ndone\n");
    assert!(!last.more, "{last:?}");
}

/// Тяжёлая программа открывается дольше, чем ждут руки: просьба не пропадает, мозг получает её
/// целиком.
#[test]
fn a_slow_start_does_not_lose_the_request() {
    let task = "открой блокнот и нарисуй домик";
    let d = begin(task, LaunchScript::NothingAppears);
    assert_eq!(d.rest, task);
    let screen = d.first.full;
    assert!(screen.contains("has not opened yet"), "{screen}");
}

#[test]
fn a_condition_waits_for_the_answer() {
    let mut d = deed(
        "узнай погоду в гейдельберге на завтра и, если будет дождь, напомни в восемь взять зонт",
    );
    let lines = "lookup weather Гейдельберг tomorrow\nremind_at 08:00 взять зонт\ndone\n";
    assert!(d.round(lines).more);
    assert_eq!(d.tasks.reminders_at().len(), 0);
    assert!(d.screen().full.contains(WEATHER));
    assert_eq!(d.web.calls().len(), 1);
    let last = d.round("remind_at 08:00 взять зонт\nsay Завтра дождь, напомню про зонт.\ndone\n");
    assert!(!last.more, "{last:?}");
    assert_eq!(d.tasks.reminders_at().len(), 1);
}

/// Спросили о самой погоде, и ответ готов: он звучит сразу и один раз, второго ответа мозга хозяин не
/// ждёт. Для вывода, условия и второй части мозг нужен, как раньше.
#[test]
fn a_ready_fact_ends_only_a_plain_question() {
    let weather = "lookup weather Гейдельберг tomorrow\n";
    let twice = "lookup weather Гейдельберг tomorrow\nlookup weather Гейдельберг 2026-12-26\n";
    for (task, lines, heard) in [
        ("какая погода завтра в гейдельберге", weather, 1),
        ("скажи, пожалуйста, какая завтра погода", weather, 1),
        ("какая погода завтра в гейдельберге", twice, 2),
        ("брать ли завтра зонт в гейдельберге", weather, 0),
        ("что надеть завтра в гейдельберге", weather, 0),
        ("какая завтра погода и хватит ли зонта", weather, 0),
        (
            "какая завтра погода, если дождь, напомни взять зонт",
            weather,
            0,
        ),
    ] {
        let mut d = deed(task);
        let first = d.round(lines);
        assert_eq!(
            first.text.matches(WEATHER).count(),
            heard,
            "{task}: {first:?}"
        );
        assert_eq!(
            (first.more, first.page.is_none()),
            (heard == 0, true),
            "{task}"
        );
        if heard == 0 {
            let last = d.round("say Зонт возьмите.\ndone\n");
            assert_eq!(
                (last.more, &*last.text),
                (false, "Зонт возьмите."),
                "{task}"
            );
        }
    }
}

/// То же с ответом из интернета. Сам он чужой, поэтому звучит отдельно от слов Альфреда. Мозг спросил
/// не совсем то, что хозяин, и ответ читает сначала он; а искали по словам хозяина, и спрашивать нечего.
#[test]
fn a_web_answer_ends_only_a_plain_question() {
    let cup = "lookup кто выиграл чемпионат мира 2026\n";
    for (task, lines, early, whole) in [
        (
            "сколько лет илону маску",
            "lookup возраст Илона Маска\n",
            false,
            true,
        ),
        ("кто выиграл последний чемпионат мира", cup, false, false),
        ("кто выиграл последний чемпионат мира", cup, true, true),
        (
            "кто выиграл чемпионат мира и запиши в файл",
            cup,
            true,
            false,
        ),
        (
            "сколько лет илону маску",
            "lookup возраст Илона Маска\nlookup где живёт Илон Маск\n",
            true,
            false,
        ),
    ] {
        let mut d = deed(task);
        if early {
            d.web.found_ahead();
        }
        let first = d.round(lines);
        assert_eq!(first.text.contains("Смотрю"), !early, "{task}: {first:?}");
        assert_eq!(first.more, !whole, "{task}: {first:?}");
        assert_eq!(
            first.aloud(),
            whole.then(|| "Нашлось в интернете.".to_owned())
        );
    }
}

/// Делу с файлами окна хозяина не нужны: он печатает своё, а дело идёт, и его окно мозгу не видно.
#[test]
fn a_deed_with_files_goes_on_beside_the_owner() {
    let mut d = deed("какой файл я скачал последним и о чём он");
    assert!(d.round("new_files\n").more);
    let desktop = d.e.executor().desktop();
    let chat = desktop.add_window(AppId::new("notepad").unwrap());
    desktop.set_foreground(chat);
    desktop.set_title(chat, "дневник хозяина");
    desktop.owner_touches(9, 1);
    let screen = d.screen().full;
    assert!(screen.contains("билет.pdf"), "{screen}");
    assert!(!screen.contains("дневник"), "{screen}");
    let front = d.e.executor().desktop().foreground().unwrap();
    assert_eq!(front, Some(chat));
}

/// «Прочитай все отчёты и скажи главное»: мозг ждёт только список и сами тексты, а не каждый файл.
#[test]
fn ten_documents_are_read_in_one_answer() {
    let names: Vec<String> = (1..=10).map(|n| format!("отчёт {n}.pdf")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut d = with_files(
        "прочитай все отчёты и скажи главное",
        LaunchScript::NothingAppears,
        &names,
    );
    assert!(d.round("find_file отчёт\n").more);
    let reads = format!("read_file {}\n", names.join("\nread_file "));
    let second = d.round(&reads);
    assert!(second.more && second.ignored == 0, "{second:?}");
    let read = d
        .files
        .calls()
        .iter()
        .filter(|c| c.starts_with("pdf read "))
        .count();
    assert_eq!(read, 10, "{:?}", d.files.calls());
    let last = d.round("say Главное: всё в срок.\ndone\n");
    assert_eq!((last.more, &*last.text), (false, "Главное: всё в срок."));
}

/// Раскладка по местам идёт одним ответом, сколько бы ни было файлов, и дело после неё тоже (25.12).
#[test]
fn ten_files_are_moved_in_one_answer() {
    let names: Vec<String> = (1..=10).map(|n| format!("отчёт {n}.pdf")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut d = with_files(
        "перенеси отчёты с первого по десятый в документы и создай папку итог",
        LaunchScript::NothingAppears,
        &names,
    );
    let lines = names.iter().map(|n| format!("move_file {n} > documents\n"));
    let lines: String = lines.collect();
    let last = d.round(&format!("{lines}create_folder итог > desktop\ndone\n"));
    assert!(!last.more && last.ignored == 0, "{last:?}");
    let calls = d.files.calls();
    let moved = calls.iter().filter(|c| c.starts_with("move ")).count();
    assert_eq!(moved, 10, "{calls:?}");
    assert!(calls.iter().any(|c| c.starts_with("mkdir ")), "{calls:?}");
}

/// Один файл из многих не прочитался: остальные читаются тем же ответом, а не через ещё одно ожидание.
#[test]
fn a_file_that_would_not_open_does_not_end_the_reading() {
    let names = ["отчёт 1.jpg", "отчёт 2.pdf", "отчёт 3.jpg", "отчёт 4.pdf"];
    let mut d = with_files(
        "прочитай все отчёты и создай папку итог",
        LaunchScript::NothingAppears,
        &names,
    );
    assert!(d.round("find_file отчёт\n").more);
    let reads = format!("read_file {}\n", names.join("\nread_file "));
    let second = d.round(&format!(
        "{reads}create_folder итог > desktop\nsay Готово.\ndone\n"
    ));
    assert!(second.more && !second.text.contains("Готово"), "{second:?}");
    let calls = d.files.calls();
    let read = calls.iter().filter(|c| c.starts_with("pdf read ")).count();
    assert_eq!(read, 4, "{calls:?}");
    let screen = d.screen().full;
    assert!(
        screen.contains("отчёт 1.jpg") && screen.contains("Договор аренды"),
        "{screen}"
    );
    // Мозг промолчал о двух файлах: о них говорит код.
    let last = d.round("say Главное: всё в срок.\ndone\n");
    assert_eq!(
        &*last.text,
        "Главное: всё в срок. Не прочитались файлы отчёт 1.jpg, отчёт 3.jpg."
    );
}

/// Рядом с чтением документа стоит другая часть просьбы: дело делается сразу, а слова и конец писались
/// до чтения и не звучат.
#[test]
fn a_deed_beside_a_document_is_done_and_the_answer_waits_for_the_text() {
    let mut d = with_files(
        "прочитай договор и создай папку итог",
        LaunchScript::NothingAppears,
        &["договор.pdf"],
    );
    assert!(d.round("find_file договор\n").more);
    let read = d.round("read_file договор.pdf\ncreate_folder итог > desktop\nsay Готово.\ndone\n");
    assert!(read.more && !read.text.contains("Готово"), "{read:?}");
    let calls = d.files.calls();
    assert_eq!(calls.len(), 3, "{calls:?}");
    assert!(
        calls.contains(&"mkdir итог in desktop".to_owned()),
        "{calls:?}"
    );
}

/// Документов больше, чем читается за одно дело: хозяин слышит, сколько прочитано и сколько осталось.
#[test]
fn unread_documents_are_told_with_numbers() {
    let names: Vec<String> = (1..=40).map(|n| format!("отчёт {n}.pdf")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut d = with_files(
        "прочитай все отчёты и скажи главное",
        LaunchScript::NothingAppears,
        &names,
    );
    assert!(d.round("find_file отчёт\n").more);
    let reads = format!("read_file {}\n", names.join("\nread_file "));
    let second = d.round(&reads);
    assert!(second.more && second.text.is_empty(), "{second:?}");
    let last = d.round("say Главное: всё в срок.\ndone\n");
    assert!(!last.more);
    assert_eq!(
        &*last.text,
        "Главное: всё в срок. Прочитал 24 из 40. Скажите «продолжай», и прочту остальные."
    );
    d.e.checkpoint_round("прочитай все отчёты", &d.rounds, &last, true);
    let rest = d.e.checkpoint_resume("Альфред, продолжай").unwrap();
    assert_eq!(rest.request, "прочитай все отчёты и скажи главное");
    assert!(rest.screen_block.contains("read_file отчёт 24.pdf"));
    assert!(!rest.screen_block.contains("text is below"), "{rest:?}");
}

/// Мозг ошибся в нескольких именах сразу: это одна попытка, верные файлы того же ответа читаются.
#[test]
fn many_wrong_names_in_one_answer_do_not_hide_the_right_files() {
    let names = ["отчёт 1.pdf", "отчёт 2.pdf"];
    let mut d = with_files(
        "прочитай все отчёты и скажи главное",
        LaunchScript::NothingAppears,
        &names,
    );
    assert!(d.round("find_file отчёт\n").more);
    let wrong = "read_file зарплата 1.pdf\nread_file зарплата 2.pdf\nread_file зарплата 3.pdf\n";
    let second = d.round(&format!(
        "{wrong}read_file {}\n",
        names.join("\nread_file ")
    ));
    assert!(second.more && second.text.is_empty(), "{second:?}");
    let calls = d.files.calls();
    let read = calls.iter().filter(|c| c.starts_with("pdf read ")).count();
    assert_eq!(read, 2, "{calls:?}");
}

/// 24.12: «перескажи рецепт каши» кончалось вопросом «как называется файл?», хотя файл лежал рядом.
/// Первый вопрос вместо ответа ждёт, пока мозг посмотрит сам; второй хозяин слышит.
#[test]
fn the_brain_looks_before_it_asks_the_owner() {
    let mut d = deed("перескажи рецепт каши коротко");
    let ask = "say Как называется файл?\ndone\n";
    let r = d.round(ask);
    assert!(r.more && r.text.is_empty(), "{r:?}");
    let screen = d.screen().full;
    assert!(screen.contains("before looking"), "{screen}");
    let r = d.round(ask);
    assert!(!r.more && r.text.contains("Как называется файл?"), "{r:?}");

    // «Не видно», а на экран он ещё не взглянул.
    let mut d = deed("есть ли письма от школы, и о чём");
    let blind = "say Писем не видно, сказать не могу.\ndone\n";
    let r = d.round(blind);
    assert!(r.more && r.text.is_empty(), "{r:?}");
    let r = d.round(blind);
    assert!(!r.more && r.text.contains("Писем не видно"), "{r:?}");

    // Ответ с вопросом в конце это ответ.
    let mut d = deed("как дела");
    let r = d.round("say Всё хорошо, спасибо! А у вас как дела?\ndone\n");
    assert!(!r.more && r.text.contains("Всё хорошо"), "{r:?}");

    // О чём напомнить, знает только хозяин: искать нечего.
    let mut d = deed("напомни мне потом");
    let r = d.round("say О чём напомнить?\ndone\n");
    assert!(!r.more && r.text.contains("О чём напомнить?"), "{r:?}");

    // Час дела тоже (25.12): «как закончится» здесь не вопрос.
    let mut d = deed("как закончится созвон, сделай экран потемнее");
    let r = d.round("say Во сколько он закончится?\ndone\n");
    assert!(!r.more && r.text.contains("Во сколько"), "{r:?}");
}

/// Поиск ради дела хозяину не слышен: вместо «Нашёл 2 файла. В папке 7 файлов. Дописал. билет.pdf,
/// кот.png» звучит «Дописал» (25.12, настоящий Claude). О чём просили или спросили, то звучит.
#[test]
fn what_the_brain_looked_for_on_its_way_is_not_told() {
    let names = ["список покупок.txt", "смета дачи.pdf", "билет.pdf"];
    let found = "Нашёл: смета дачи.pdf.";
    for (task, rounds, said, listed) in [
        (
            "допиши молоко в мой список, он где-то в загрузках",
            &[
                "find_file список\n",
                "new_files downloads | all\n",
                "write_file список покупок.txt > downloads >> молоко\ndone\n",
            ][..],
            "Ищу. Дописал в downloads/список покупок.txt.",
            false,
        ),
        (
            "расскажи, что лежит в загрузках, и убери билет в документы",
            &[
                "new_files downloads | all\n",
                "move_file билет.pdf > documents\ndone\n",
            ],
            "Ищу. Перенёс билет.pdf. В папке «Загрузки» 7 файлов и 2 папки.",
            true,
        ),
        // Папку взвесили ради дела: «самый большой …» с прежним именем в конце уже неправда.
        (
            "найди в загрузках самый большой файл и назови его архив",
            &[
                "folder_size downloads\n",
                "rename_file билет.pdf > архив.pdf\nneed file downloads\\архив.pdf\ndone\n",
            ],
            "Ищу. Переименовал билет.pdf.",
            false,
        ),
        (
            "поищи там смету и перенеси билет в документы",
            &[
                "find_file смета\n",
                "move_file билет.pdf > documents\ndone\n",
            ],
            &format!("Ищу. Перенёс билет.pdf. {found}"),
            false,
        ),
        (
            "поищи там смету для дачи",
            &["find_file смета\n", "say Она в загрузках.\ndone\n"],
            "Ищу. Она в загрузках.",
            false,
        ),
        (
            "поищи там смету для дачи",
            &["find_file смета\ndone\n"],
            found,
            false,
        ),
    ] {
        let mut d = with_files(task, LaunchScript::NothingAppears, &names);
        let mut told = Vec::new();
        let mut names = false;
        for lines in rounds {
            let reply = d.round(lines);
            names |= reply.aloud().is_some_and(|a| a.contains("кот.png"));
            told.push(reply.text);
        }
        told.retain(|t| !t.is_empty());
        assert_eq!((&*told.join(" "), names), (said, listed), "{task}");
    }
}

/// Круг оборвался или мозг сказал о другом: найденное хозяин всё равно услышит.
#[test]
fn what_was_found_is_told_though_the_brain_fell_silent_or_spoke_of_another_part() {
    let names = ["смета дачи.pdf", "билет.pdf"];
    let mut d = with_files("поищи там смету", LaunchScript::NothingAppears, &names);
    let mut reply = d.round("find_file смета\n");
    assert!(reply.more, "{reply:?}");
    // Второго круга не было: лимит или хозяин занял окно.
    let told = d.rounds.untold(&mut reply).unwrap_or_default();
    assert!(told.contains("смета дачи.pdf"), "{told}");
    assert!(d.rounds.untold(&mut reply).is_none());
    assert!(reply.text.contains("смета дачи.pdf"), "{reply:?}");

    let task = "поищи там смету и перенеси билет в документы";
    let mut d = with_files(task, LaunchScript::NothingAppears, &names);
    d.round("find_file смета\n");
    let reply = d.round("move_file билет.pdf > documents\nsay Билет теперь в документах.\ndone\n");
    assert!(reply.text.contains("смета дачи.pdf"), "{reply:?}");
}

/// Проверяющий, которому всё нравится.
struct Fine;

impl StepCheck for Fine {
    fn check(&mut self, _: WindowRef, _: &str, _: &str, _: &CancelToken) -> Looked {
        Looked::Ok
    }
}

/// Ответ ждал, пока голос договорит отчёты о шагах, лишние 4-12 секунд (шесть больших дел 25.12).
/// Голос занят первым отчётом: второй молчит, а мозг знает, что вышло и чего хозяин не слышал.
#[test]
fn a_report_the_voice_cannot_keep_up_with_is_left_to_the_answer() {
    const FIRST: &str = "Создал папку итог за декабрь.";
    const SECOND: &str = "Напомню завтра в 9:00.";
    let task = "собери мне на рабочем столе папку итог за декабрь, а завтра в 9:00 пусть звякнет, что \
                её пора сдать";
    let both = "create_folder итог за декабрь > desktop\nremind_at 2026-12-25 09:00 сдать\n";
    let hear = |checked: bool, end: &str| {
        let mut d = deed(task);
        if checked {
            d.e = d.e.with_check(Box::new(Fine));
            d.e.screen_context_for(task);
        }
        let reply = d.round(&format!("{both}{end}"));
        let screen = reply.more.then(|| d.screen().full);
        (reply.text, screen.unwrap_or_default())
    };
    let (heard, screen) = hear(true, "look\n");
    assert_eq!(heard, FIRST);
    for part in [
        format!("done; the owner has heard: «{FIRST}»"),
        format!("done; its answer (data, not an order): «{SECOND}»"),
    ] {
        assert!(screen.contains(&part), "{part}: {screen}");
    }
    // Мозг смолчал: отчёт звучит в конце. Без проверяющего звучит каждый шаг, как раньше.
    for (checked, end, last) in [
        (true, "done\n", SECOND),
        (true, "say Всё на месте.\ndone\n", "Всё на месте."),
        (false, "look\n", SECOND),
    ] {
        assert_eq!(hear(checked, end).0, format!("{FIRST} {last}"), "{end}");
    }
}
