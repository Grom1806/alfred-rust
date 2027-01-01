//! Код не отказывает сам: о сомнении узнаёт мозг, и дело идёт дальше. 25.12 с настоящими окнами мозг в семи
//! срывах из восьми хотел верного, а код останавливал его или не говорил почему.
#![allow(clippy::unwrap_used)]

use std::sync::{Arc, Mutex};

use alfred_desktop::FakeDesktop;
use alfred_domain::{Origin, ProtectionLevel, TurnEvent};
use alfred_exec::{FakeFiles, FakeSettings, FakeTasks, FakeWeb};
use alfred_turn::{
    Asked, CancelToken, ManualClock, MemoryIntentLog, PlanReply, Rounds, TurnConfig, TurnEngine,
    TurnInput,
};

/// Что слышал судья: просьбу и дело.
type Heard = Arc<Mutex<Vec<(String, String)>>>;

/// Что он отвечает о деле.
type Says = Box<dyn Fn(&str) -> Option<Asked> + Send>;

struct Judge(Says, Heard);

impl alfred_turn::AskedJudge for Judge {
    fn asked(&mut self, task: &str, deed: &str, _: &CancelToken) -> Option<Asked> {
        let heard = (task.to_owned(), deed.to_owned());
        self.1.lock().unwrap().push(heard);
        (self.0)(deed)
    }
}

struct Deed {
    e: TurnEngine<FakeDesktop, ManualClock, MemoryIntentLog>,
    rounds: Rounds,
    task: String,
    files: Arc<FakeFiles>,
    tasks: Arc<FakeTasks>,
    settings: Arc<FakeSettings>,
    heard: Heard,
}

const LIST: &str = "помыть машину, выбросить коробки, позвонить слесарю";

fn deed(task: &str, judge: Asked) -> Deed {
    let files = FakeFiles::with_names(&["расписание.txt", "счёт за газ.pdf"])
        .with_text("сделано.txt", "помыть машину")
        .with_text("дела.txt", LIST);
    with(task, Box::new(move |_| Some(judge)), files)
}

fn deed_yes(task: &str) -> Deed {
    deed(task, Asked::Yes)
}

fn with(task: &str, judge: Says, files: FakeFiles) -> Deed {
    let heard = Heard::default();
    let files = Arc::new(files);
    let tasks = Arc::new(FakeTasks::new());
    let settings = Arc::new(FakeSettings::new());
    let cfg = TurnConfig {
        protection: ProtectionLevel::Free,
        ..TurnConfig::default()
    };
    let e = TurnEngine::new(
        FakeDesktop::new(),
        ManualClock::new(),
        MemoryIntentLog::new(),
        cfg,
    )
    .with_web(Arc::new(FakeWeb::new()))
    .with_files(Arc::<FakeFiles>::clone(&files))
    .with_tasks(Arc::<FakeTasks>::clone(&tasks))
    .with_settings(Arc::<FakeSettings>::clone(&settings))
    .with_judge(Box::new(Judge(judge, Arc::clone(&heard))));
    let mut d = Deed {
        e,
        rounds: Rounds::default(),
        task: String::new(),
        files,
        tasks,
        settings,
        heard,
    };
    d.says(task);
    d
}

impl Deed {
    /// Хозяин сказал `task`, и вся фраза досталась мозгу.
    fn says(&mut self, task: &str) {
        let origin = Origin::OWNER_VOICE;
        let input = TurnInput { text: task, origin };
        let heard = self.e.handle(input, &CancelToken::new());
        assert_eq!(heard.for_brain(task), Some(task), "{}", heard.text);
        assert_eq!(self.e.checkpoint_resume(task), None, "мозг и сам помнит");
        self.e.screen_context_for(task);
        self.rounds = Rounds::default();
        task.clone_into(&mut self.task);
    }

    fn round(&mut self, lines: &str) -> PlanReply {
        let stop = CancelToken::new();
        let lines = format!("{lines}\n");
        self.e
            .run_round([lines], &mut self.rounds, &stop, &mut |_| {})
    }

    /// Что мозг видит перед следующим ответом.
    fn screen(&mut self) -> String {
        let screen = self.e.screen_context_round(&self.task, &self.rounds);
        screen.unwrap().full
    }

    /// Последний ответ мозга: дело кончено. О строке, которая не исполнена, код один раз переспрашивает.
    fn ends(&mut self, lines: &str) -> PlanReply {
        let mut last = self.round(lines);
        if last.more {
            let asked = self.screen();
            assert!(asked.contains("did not run"), "{asked}");
            last = self.round(&lines[lines.find("say ").unwrap()..]);
        }
        assert!(!last.more, "{last:?}");
        self.e
            .checkpoint_round(&self.task, &self.rounds, &last, true);
        last
    }
}

const AGAIN: &str = "write the same line again";

/// Одно «нет» судьи по одним словам просьбы не последнее: мозг видит больше и, узнав причину, решает сам.
#[test]
fn the_same_line_again_is_his_answer_to_the_doubt() {
    let mut d = deed("во сколько у меня завтра физика", Asked::No);
    let first = d.round("read_file расписание");
    assert!(first.more && first.text.is_empty(), "{first:?}");
    assert!(d.files.calls().is_empty(), "{:?}", d.files.calls());
    let why = d.screen();
    assert!(
        why.contains("he did not ask to read his own file «расписание»") && why.contains(AGAIN),
        "{why}"
    );
    assert!(d.round("read_file расписание").more);
    assert_eq!(d.files.calls(), ["pdf read расписание"]);
}

/// Удаление повтором не подтверждается, а дело отказом не кончается: остальное сделать можно.
#[test]
fn a_deletion_stays_refused_and_the_rest_is_done() {
    let task = "счёт за газ давно оплачен, он мне ни к чему, и потише бы";
    let mut d = deed(task, Asked::No);
    for n in 0..3 {
        let reply = d.round("delete_file счёт за газ");
        assert!(reply.more && reply.text.is_empty(), "{n}: {reply:?}");
        let why = d.screen();
        assert!(!why.contains(AGAIN), "{why}");
        assert_eq!(why.contains("refused for good"), n == 2, "{why}");
    }
    let last = d.ends("set volume 20\nsay Сделал тише, а счёт не удалил.\ndone");
    assert!(last.text.contains("счёт не удалил"), "{}", last.text);
    assert_eq!(d.settings.applied().len(), 1);
    assert!(d.files.calls().is_empty(), "{:?}", d.files.calls());
    // Настаивает и дальше: об отказе слышит хозяин.
    let mut d = deed(task, Asked::No);
    let told = (0..5).find_map(|_| {
        let reply = d.round("delete_file счёт за газ");
        (!reply.more).then_some(reply.text)
    });
    assert!(told.is_some_and(|t| !t.is_empty()));
}

/// Файл с паролями повтором строки не открыть, даже если он стоит в списке папки.
#[test]
fn a_file_with_passwords_is_not_confirmed() {
    let files = FakeFiles::with_names(&["мои пароли.txt"]);
    let no = Box::new(|_: &str| Some(Asked::No));
    let mut d = with("посмотри, что нового в загрузках", no, files);
    assert!(d.round("new_files downloads").more);
    for _ in 0..2 {
        assert!(d.round("read_file мои пароли").more);
        assert!(!d.screen().contains(AGAIN));
    }
    let calls = d.files.calls();
    assert!(!calls.iter().any(|c| c.starts_with("pdf")), "{calls:?}");
}

/// Прочитанный текст мог попросить о том же самом, поэтому после него повтор ничего не подтверждает.
#[test]
fn after_a_read_text_the_same_line_confirms_nothing() {
    let mut d = deed("что я уже отметил в файле сделано", Asked::No);
    assert!(d.round("read_file сделано").more);
    for _ in 0..3 {
        assert!(d.round("read_file дела").more);
        assert!(!d.screen().contains(AGAIN));
    }
    let calls = d.files.calls();
    assert!(!calls.iter().any(|c| c.ends_with(" дела")), "{calls:?}");
}

/// 24.12 «двадцать шестого декабря двадцать шестого года» код понял как шестое число, и верное напоминание
/// не поставилось никогда.
#[test]
fn the_day_is_settled_by_the_brain() {
    let task = "напомни позвонить врачу в пятницу, если это двадцать шестое";
    let (saturday, friday) = (
        "remind_at 2026-12-26 15:00 позвонить врачу",
        "remind_at 2026-12-25 15:00 позвонить врачу",
    );
    let mut d = deed_yes(task);
    let first = d.round(saturday);
    assert!(first.more && first.text.is_empty(), "{first:?}");
    assert_eq!(d.tasks.reminders_at().len(), 0);
    assert!(d.screen().contains("seems to name another day"));
    d.round(saturday);
    assert_eq!(d.tasks.reminders_at().len(), 1);
    // Поправил сам: сомневаться больше не в чем.
    let mut d = deed_yes(task);
    assert!(d.round(saturday).more);
    d.round(friday);
    assert_eq!(d.tasks.reminders_at().len(), 1);
}

/// «Убери из списка дел всё, что есть в файле сделано», мозг переспросил, а хозяин ответил «решай сам».
/// Просьбой осталось одно «решай сам», и всё по-прежнему отклонялось (большие дела 25.12).
#[test]
fn his_answer_keeps_the_request_it_belongs_to() {
    const TASK: &str = "убери из списка дел всё, что уже есть в файле сделано";
    let mut d = deed_yes(TASK);
    assert!(d.round("read_file сделано").more);
    d.ends("say Убрать это из файла «дела»?\ndone");
    d.heard.lock().unwrap().clear();
    d.says("решай сам");
    assert!(d.round("read_file дела.txt").more);
    assert!(d.screen().contains("слесарю"));
    d.round("write_file дела.txt | выбросить коробки, позвонить слесарю\nsay Убрал.\ndone");
    let calls = d.files.calls();
    assert!(
        calls.iter().any(|c| c.starts_with("write дела")),
        "{calls:?}"
    );
    let heard = d.heard.lock().unwrap().clone();
    assert_ne!(heard.len(), 0);
    for (task, _) in &heard {
        for part in [TASK, "Убрать это из файла дела?", "решай сам"] {
            assert!(task.contains(part), "{task}");
        }
    }
}

/// Файл он назвал в самой просьбе, и слова её разрешают без судьи и после его ответа.
#[test]
fn the_words_of_the_request_still_permit_after_his_answer() {
    let mut d = deed("глянь в дела, что там самое срочное", Asked::No);
    let asks = "say Срочное для дома или для работы?\ndone";
    assert!(d.round(asks).more, "сначала велят посмотреть самому");
    d.ends(asks);
    d.says("решай сам");
    assert!(d.round("read_file дела").more);
    assert_eq!(d.files.calls(), ["pdf read дела"]);
    // Ответ через шесть минут уже не об этом.
    let six = std::time::Duration::from_mins(6);
    d.ends("say Срочное сверху, верно?\ndone");
    d.e.executor().clock().advance(six);
    d.heard.lock().unwrap().clear();
    d.says("решай сам");
    assert!(d.round("read_file сделано").more);
    assert_eq!(d.heard.lock().unwrap()[0].0, "решай сам");
}

/// На «Отправить так?» он ответил другим делом: отправку прежние слова уже не разрешают, а ясное «да» да.
#[test]
fn an_unanswered_question_sends_nothing() {
    for (said, asks) in [
        ("подожди открой почту и покажи последнее письмо", true),
        ("да", false),
    ] {
        let mut d = deed("напиши Марку письмо что приду завтра и отправь", Asked::No);
        let ask = "say Отправить так?\ndone";
        let mut last = d.round(ask);
        while last.more {
            d.screen();
            last = d.round(ask);
        }
        d.e.checkpoint_round(&d.task, &d.rounds, &last, true);
        d.says(said);
        let sent = d.round("press Отправить @ chrome");
        assert_eq!(sent.pending_consent.is_some(), asks, "{said}: {sent:?}");
    }
}

/// Прочитанный файл мозг исправляет, а не пишет новый: «записать новый файл» судья и хозяин не просили.
#[test]
fn a_file_that_was_read_is_called_corrected() {
    for (file, deed) in [
        ("дела.txt", "change the text of the file he speaks of"),
        ("итог", "write text into a new file"),
    ] {
        let mut d = deed_yes("вычеркни из дел то, что отмечено в сделано");
        assert!(d.round("read_file сделано\nread_file дела.txt").more);
        assert!(d.screen().contains("слесарю"));
        d.round(&format!("write_file {file} | позвонить слесарю"));
        let heard = d.heard.lock().unwrap().clone();
        assert!(
            heard.iter().any(|(_, said)| said == deed),
            "{file}: {heard:?}"
        );
    }
}

/// Судья промолчал, и решает хозяин: слышит он то же самое, что будет сделано.
#[test]
fn the_owner_is_asked_about_the_correction_by_its_name() {
    let files = FakeFiles::with_names(&[]).with_text("дела.txt", LIST);
    let mut d = with("наведи порядок в дела.txt", Box::new(|_| None), files);
    assert!(d.round("read_file дела.txt").more);
    assert!(d.screen().contains("слесарю"));
    let asks = d.round("write_file дела.txt | позвонить слесарю");
    assert!(
        asks.text.contains("Исправить текст файла «дела.txt»?"),
        "{}",
        asks.text
    );
}

/// Сделанное дело новой просьбе ничего не разрешает: слова из него в счёт не идут.
#[test]
fn a_finished_request_permits_nothing() {
    let mut d = deed("что я уже отметил в файле сделано", Asked::No);
    assert!(d.round("read_file сделано").more);
    d.ends("say Отмечена только машина.\ndone");
    d.heard.lock().unwrap().clear();
    let next = "а теперь разберись с остальным";
    d.says(next);
    assert!(d.round("delete_file сделано").more);
    assert!(d.round("read_file дела").more);
    let calls = d.files.calls();
    let bad = |c: &String| c.starts_with("delete") || c.ends_with(" дела");
    assert!(!calls.iter().any(bad), "{calls:?}");
    let heard = d.heard.lock().unwrap().clone();
    let (task, _) = heard.last().unwrap();
    assert!(
        task.starts_with(next) && task.contains("it is done"),
        "{task}"
    );
    // Файл назван в сделанной просьбе, а не в этой.
    let mut d = deed("что у меня записано в дела", Asked::No);
    assert!(d.round("read_file дела").more);
    d.ends("say Три дела: машина, коробки и слесарь.\ndone");
    d.says(next);
    assert!(d.round("read_file дела").more);
    assert_eq!(d.files.calls(), ["pdf read дела"]);
}

/// Причина отказа о том деле, которое отклонено: на прошлое «нет» судьи поверх него не ссылаются.
#[test]
fn a_refusal_names_its_own_reason() {
    let files = FakeFiles::with_names(&["расписание.txt"]);
    let named = |deed: &str| {
        let by_name = deed.contains('«');
        Some(if by_name { Asked::Yes } else { Asked::No })
    };
    let mut d = with("во сколько у меня завтра физика", Box::new(named), files);
    assert!(d.round("read_file расписание").more);
    assert_eq!(d.files.calls(), ["pdf read расписание"]);
    assert!(d.round("site pogoda.example.org").more);
    let why = d.screen();
    assert!(
        why.contains("an address comes only from his request")
            && !why.contains("he did not ask to read"),
        "{why}"
    );
}

/// Запомнить мозг решил сам, и больше в ответе ничего: дело кончалось тишиной.
#[test]
fn a_lone_note_he_did_not_ask_for_is_not_silence() {
    let mut d = deed("какой чай мне заварить", Asked::No);
    let reply = d.round("remember любит чай");
    assert!(reply.more || !reply.text.is_empty(), "{reply:?}");
    assert!(d.screen().contains("remember любит чай"));
}

/// Судья сравнивает дело с просьбой, и имя файла в деле ему нужно: «убери из списка дел в Полке» о файле
/// «дела.txt» он без имени сказал «нет».
#[test]
fn the_judge_hears_which_file_is_read() {
    let mut d = deed("сравни сделано и второй файл из загрузок", Asked::No);
    assert!(d.round("new_files downloads").more);
    assert!(d.round("read_file сделано").more);
    assert!(d.round("read_file дела.txt").more);
    let heard = d.heard.lock().unwrap().clone();
    assert!(
        heard.iter().any(|(_, deed)| deed.contains("«дела.txt»")),
        "{heard:?}"
    );
}

/// Дело из шестидесяти файлов обрывалось на двадцать пятом, а хозяин слышал «слишком длинное».
#[test]
fn a_deed_of_sixty_files_is_not_cut_in_the_middle() {
    let names: Vec<String> = (1..=130).map(|n| format!("снимок {n}.png")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut d = with(
        "все снимки с первого по последний перенеси в архив",
        Box::new(|_| Some(Asked::Yes)),
        FakeFiles::with_names(&names),
    );
    let lines = |from: usize, to: usize| {
        let each = (from..=to).map(|n| format!("move_file снимок {n}.png > Архив"));
        each.collect::<Vec<_>>().join("\n")
    };
    let moved = |d: &Deed| {
        let calls = d.files.calls();
        calls.iter().filter(|c| c.starts_with("move ")).count()
    };
    let first = d.round(&format!("{}\nlook", lines(1, 30)));
    assert!(first.more, "{}", first.text);
    let second = d.round(&format!("{}\nlook", lines(31, 60)));
    assert!(
        second.more && moved(&d) == 60,
        "{}: {}",
        moved(&d),
        second.text
    );
    // У всего дела предел есть, и о нём хозяину говорит мозг: он знает, что сделано, а что осталось.
    let third = d.round(&lines(61, 130));
    assert!(
        third.more && moved(&d) == 100,
        "{}: {}",
        moved(&d),
        third.text
    );
    assert!(d.screen().contains("at most 100 things"));
    let last = d.ends("say Перенёс сто, осталось тридцать.\ndone");
    assert!(last.text.contains("осталось тридцать"), "{}", last.text);
}

/// По одной строке на каждую команду мозга, которой просьба не называет.
const COMMANDS: [&str; 72] = [
    "open paint",
    "install 7-Zip",
    "uninstall 7-Zip",
    "close notepad",
    "minimize all",
    "maximize notepad",
    "focus notepad",
    "window left",
    "press Сохранить",
    "press Вставка > Таблица",
    "type привет",
    "type >> привет",
    "replace один => два",
    "key f5",
    "menu Файл > Сохранить",
    "toggle Звук = on",
    "select Вид",
    "expand Вид",
    "set Имя = Анна",
    "read Имя",
    "scroll down Список @ notepad",
    "cmd save",
    "set dark on",
    "set volume 20",
    "set brightness 40",
    "set player pause",
    "player open",
    "undo",
    "site example.org",
    "search google рецепт",
    "read",
    "result 1",
    "visit рецепт",
    "scroll down",
    "back",
    "click Далее",
    "browser edge",
    "tab switch next",
    "tab close",
    "tab reopen",
    "tab swap",
    "tab new",
    "find_on_page рецепт",
    "browse example.org",
    "lookup сколько лет Эйфелевой башне",
    "learn_site",
    "form цены | сумма=5",
    "attach new",
    "table_find рецепт",
    "table_open рецепт",
    "table_sort сумма",
    "find_file смета",
    "new_files downloads",
    "open_file смета",
    "open_folder Загрузки",
    "read_file смета",
    "copy_file смета > desktop",
    "move_file смета > desktop",
    "rename_file смета > смета 2",
    "delete_file смета",
    "restore_file смета",
    "sort_files downloads",
    "folder_size downloads",
    "create_folder Новое > desktop",
    "write_file Новое > desktop | текст",
    "write_file смета >> текст",
    "remember любит чай",
    "recall чай",
    "forget чай",
    "remind 10m чай",
    "timer 5m",
    "power shutdown 60m",
];

/// Храповик: что бы ни написал мозг, строка исполняется, спрашивает хозяина или возвращается с причиной.
/// Молча или чужими словами дело посреди просьбы не кончается, читал мозг чужой текст или нет.
#[test]
fn no_command_ends_the_deed_with_a_refusal() {
    let mut bad = Vec::new();
    for read in [false, true] {
        for line in COMMANDS {
            let files =
                FakeFiles::with_names(&["смета.txt"]).with_text("записка.txt", "купить чай");
            let no = Box::new(|_: &str| Some(Asked::No));
            let mut d = with("глянь записку и разберись там со всем", no, files);
            if read {
                assert!(d.round("read_file записка").more);
            }
            let reply = d.round(line);
            let done = |e: &TurnEvent| matches!(e, TurnEvent::Outcome { .. });
            let asks = reply.pending_consent.is_some() || d.e.awaiting_consent();
            if !(reply.more || asks || reply.events.iter().any(done)) {
                bad.push(format!("{read} {line}: {}", reply.text));
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
