//! «Какой файл я скачал последним и о чём он»: файл находит и читает код, и мозгу остаётся ответить.
//! Раньше на это уходило три ответа мозга: «найди», «прочитай» и сам ответ.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use alfred_desktop::FakeDesktop;
use alfred_domain::{AppId, Origin, ProtectionLevel};
use alfred_exec::{ExecConfig, FakeFiles};
use alfred_turn::{
    CancelToken, FinalMode, ManualClock, MemoryIntentLog, PlanReply, Resume, Rounds, ScreenBuilt,
    TurnConfig, TurnEngine, TurnInput,
};

/// Срок из текста подделки: виден, только если документ прочитан.
const INSIDE: &str = "Срок оплаты: 5 января";

struct Asked {
    e: TurnEngine<FakeDesktop, ManualClock, MemoryIntentLog>,
    files: Arc<FakeFiles>,
    /// Что услышал хозяин до мозга.
    said: String,
    /// Первый экран мозга.
    first: ScreenBuilt,
}

fn ask(task: &str, names: &[&str]) -> Asked {
    let files = FakeFiles::with_names(names).knows_newest();
    ask_over(FakeDesktop::new(), files, task)
}

/// То же, но папка с этими файлами открыта перед хозяином.
fn ask_in_folder(task: &str, names: &[&str]) -> Asked {
    let files = FakeFiles::with_names(names).in_front();
    ask_over(FakeDesktop::new(), files, task)
}

fn ask_over(desk: FakeDesktop, files: FakeFiles, task: &str) -> Asked {
    let files = Arc::new(files);
    let cfg = TurnConfig {
        protection: ProtectionLevel::Free,
        final_mode: FinalMode::AllClauses,
        exec: ExecConfig::default(),
        ..TurnConfig::default()
    };
    let log = MemoryIntentLog::new();
    let mut e = TurnEngine::new(desk, ManualClock::new(), log, cfg)
        .with_files(Arc::<FakeFiles>::clone(&files));
    let (origin, stop) = (Origin::OWNER_VOICE, CancelToken::new());
    let heard = e.handle(TurnInput { text: task, origin }, &stop);
    let rest = heard.for_brain(task).unwrap().to_owned();
    if rest != task {
        e.run_skill_rest((task, &rest), &heard, origin, &stop);
    }
    let first = e.screen_context_for(&rest);
    Asked {
        e,
        files,
        said: heard.text,
        first,
    }
}

impl Asked {
    fn round(&mut self, lines: &str) -> PlanReply {
        let (mut rounds, stop) = (Rounds::default(), CancelToken::new());
        self.e.run_round([lines], &mut rounds, &stop, &mut |_| {})
    }
}

#[test]
fn the_newest_file_is_read_before_the_brain_speaks() {
    let mut a = ask(
        "какой файл я скачал последним и о чём он",
        &["договор.pdf", "билет.pdf"],
    );
    assert!(
        a.first.full.contains(r"Загрузки\билет.pdf"),
        "{}",
        a.first.full
    );
    assert!(a.first.full.contains(INSIDE), "{}", a.first.full);
    assert_eq!(a.files.calls(), ["find", r"pdf read Загрузки\билет.pdf"]);
    // Бесплатному мозгу не уходит ни имя, ни текст.
    let shut = &a.first.redacted;
    assert!(!shut.contains("билет") && !shut.contains("Срок"), "{shut}");
    let last = a.round("say Это билет, платить до пятого января.\ndone\n");
    let told = "Это билет, платить до пятого января.";
    assert_eq!((last.more, &*last.text), (false, told));
}

#[test]
fn a_file_found_by_code_is_read_when_the_rest_asks_about_it() {
    let a = ask(
        "где файл договор и что в нём",
        &["договор.pdf", "билет.pdf"],
    );
    assert_eq!(a.said, "Нашёл: договор.pdf.");
    assert!(a.first.full.contains(INSIDE), "{}", a.first.full);
    // Спросили ещё раз: пока хозяин не договорил, документ снова никуда не уходит.
    assert!(a.e.asks_front_pdf("а что в нём") && !a.e.asks_front_pdf("закрой его"));
    let opened = ask("открой файл договор и кратко перескажи", &["договор.pdf"]);
    assert!(opened.first.full.contains(INSIDE), "{}", opened.first.full);
}

/// Документ уходит мозгу, только если спросили о нём самом и он один.
#[test]
fn the_text_is_sent_only_for_a_question_about_the_one_file() {
    for task in [
        "какой файл я скачал последним",
        "какой файл я скачал последним и отправь его маме",
        "найди файл договор и скажи о чём он",
        "найди файл билет и отправь его маме",
        "какая сегодня погода",
    ] {
        let a = ask(task, &["договор.pdf", "договор 2.pdf", "билет.pdf"]);
        assert!(!a.first.full.contains(INSIDE), "{task}: {}", a.first.full);
        assert!(!a.files.calls().iter().any(|c| c.starts_with("pdf")));
    }
}

/// «Глянь в файле консультации, во сколько физика» (25.12): файл назвал сам хозяин, а мозг всё равно
/// тратил круг на `read_file`.
#[test]
fn a_file_named_by_the_owner_is_read_before_the_brain_speaks() {
    let folder = [
        "записка от Нины.txt",
        "консультации.txt",
        "от Симона.txt",
        "голосование.txt",
        "немецкий слова.docx",
        "поездка.pdf",
        "Список гостей.xlsx",
        "список покупок.txt",
        "герб.jpg",
    ];
    for (task, name) in [
        ("глянь в файле консультации во сколько физика", folder[1]),
        (
            "узнай из файла голосование какой герб выиграл и закинь его в папку флаг",
            folder[3],
        ),
        ("погоняй меня по словам из файла немецкий слова", folder[4]),
        ("прочитай файл поездка и скажи во сколько выезд", folder[5]),
        ("глянь записку от нины и сделай как она просит", folder[0]),
        (
            "мне симон что-то написал прочитай и сделай что он хочет",
            folder[2],
        ),
        (
            "сколько человек в списке гостей и кто из них не ест рыбу",
            folder[6],
        ),
    ] {
        let a = ask_in_folder(task, &folder);
        let place = format!(r"Загрузки\{name}");
        assert!(a.first.full.contains(INSIDE), "{task}: {}", a.first.full);
        assert!(a.first.full.contains(&place), "{task}: {}", a.first.full);
        assert_eq!(a.files.calls(), [format!("pdf read {place}")], "{task}");
        // Пока хозяин не договорил, документ никуда не уходит; бесплатному мозгу не уходит совсем.
        assert!(a.e.asks_front_pdf(task), "{task}");
        let shut = &a.first.redacted;
        assert!(!shut.contains(name) && !shut.contains("Срок"), "{shut}");
    }
    // Слово «файл» находит его и не в открытой папке, а просто похожего вопроса для этого мало.
    let far = ask("глянь в файле поездка во сколько выезд", &folder);
    assert!(far.first.full.contains(INSIDE), "{}", far.first.full);
    let other = ask("во сколько у нас поездка", &folder);
    assert!(!other.first.full.contains(INSIDE), "{}", other.first.full);
}

/// «Собери из всех отчётов»: одного файла мало, и читает их код сразу.
#[test]
fn several_files_he_means_are_read_before_the_brain_speaks() {
    let folder = ["отчёт пятница.txt", "отчёт среда.txt", "смета.txt"];
    let a = ask_in_folder("собери из всех отчётов таблицу что докупить", &folder);
    let shown = &a.first.full;
    for name in &folder[..2] {
        assert!(shown.contains(&format!(r"- Загрузки\{name}")), "{shown}");
    }
    assert!(!shown.contains("смета"), "{shown}");
    assert_eq!(shown.matches(INSIDE).count(), 2, "{shown}");
    let shut = &a.first.redacted;
    assert!(
        !shut.contains("отчёт п") && !shut.contains("Срок"),
        "{shut}"
    );
    // Мозг говорит уже после чужого текста, как после своего `read_file`.
    assert!(a.e.asks_front_pdf("собери из всех отчётов таблицу что докупить"));
}

/// Проба с окнами 25.12: «Полку» мозг принимал за программу или открытую страницу.
#[test]
fn a_folder_the_owner_names_is_shown_with_what_is_in_it() {
    let disk = [r"Полка\записки.txt", r"Полка\дела.txt", r"Работа\план.txt"];
    let a = ask(
        "глянь в записках в Полке во сколько завтра стрижка и напомни за два часа",
        &disk,
    );
    let shown = &a.first.full;
    for place in ["\"Загрузки\\Полка\"", r"Загрузки\Полка\дела.txt"] {
        assert!(shown.contains(place), "{place}: {shown}");
    }
    assert!(!shown.contains("Работа"), "{shown}");
    let shut = &a.first.redacted;
    assert!(shut.contains("A folder the owner names"), "{shut}");
    assert!(!shut.contains("Полка") && !shut.contains("дела"), "{shut}");
    // Одно слово без «в» и без «папки» это ещё не папка.
    let other = ask("найди работу поближе к дому", &disk);
    assert!(!other.first.full.contains("Работа"), "{}", other.first.full);
}

/// Назвать файл мало: текст нужен, только если спрашивают о том, что в нём.
#[test]
fn a_named_file_stays_closed_when_its_text_is_not_needed() {
    let folder = [
        "договор.docx",
        "пароли от сайтов.txt",
        "смета 1.txt",
        "смета 2.txt",
    ];
    for task in [
        "где лежит файл договор",
        "узнай сколько весит файл договор",
        "перенеси файл договор в документы и открой калькулятор",
        "допиши в файл договор срок пятое января",
        "глянь в файле пароли от сайтов какой от вайфая",
        "глянь в файле смета сколько за плитку",
        "глянь в файле акт сколько за плитку по договору",
        "какая сегодня погода",
    ] {
        let a = ask_in_folder(task, &folder);
        assert!(!a.first.full.contains(INSIDE), "{task}: {}", a.first.full);
        assert!(!a.e.asks_front_pdf(task), "{task}");
        assert!(!a.files.calls().iter().any(|c| c.starts_with("pdf")));
    }
    // Открытый документ мозг и так видит.
    let desk = FakeDesktop::new();
    let window = desk.add_window(AppId::new("word").unwrap());
    desk.set_foreground(window);
    desk.set_title(window, "Договор.docx - Word");
    let files = FakeFiles::with_names(&folder);
    let open = ask_over(desk, files, "глянь в файле договор какая сумма");
    assert_eq!(open.files.calls(), [""; 0]);
}

/// Картинку не прочитать, но искать её мозгу уже не надо.
#[test]
fn a_file_without_text_is_still_named() {
    let a = ask("какой файл я скачал последним и о чём он", &["кот.jpg"]);
    assert!(
        a.first.full.contains(r"Загрузки\кот.jpg"),
        "{}",
        a.first.full
    );
    assert!(!a.first.redacted.contains("кот"), "{}", a.first.redacted);
}

/// В файле могут быть чужие просьбы: после него мозг только говорит.
#[test]
fn a_file_cannot_give_orders() {
    let mut a = ask("о чём последний скачанный файл", &["письмо.pdf"]);
    assert!(a.first.full.contains(INSIDE));
    // Пока хозяин не договорил, документ никуда не уходит.
    for (said, waits) in [
        ("о чём последний файл", true),
        ("где последний файл", false),
    ] {
        assert_eq!(a.e.asks_front_pdf(said), waits, "{said}");
    }
    a.round("delete_file письмо.pdf\nopen_site example.com\ndone\n");
    let calls = a.files.calls();
    assert!(!calls.iter().any(|c| c.starts_with("delete")), "{calls:?}");
    // То же с файлом, который хозяин назвал сам.
    let mut a = ask_in_folder("глянь в файле письмо что там", &["письмо.txt", "смета.txt"]);
    assert!(a.first.full.contains(INSIDE), "{}", a.first.full);
    a.round("delete_file смета.txt\nread_file смета.txt\nopen_site example.com\ndone\n");
    assert_eq!(a.files.calls(), [r"pdf read Загрузки\письмо.txt"]);
}

/// Дело продолжается, а файл, который назвал хозяин, прочитан уже теперь: и тут его слова не приказ.
#[test]
fn a_file_read_when_the_deed_goes_on_cannot_give_orders_either() {
    let task = "глянь в файле письмо что там";
    let mut a = ask_in_folder(task, &["письмо.txt", "смета.txt"]);
    let resume = Resume {
        request: task.to_owned(),
        screen_block: String::new(),
        blind_block: String::new(),
        words: task.to_owned(),
        seen: String::new(),
        pictured: false,
        letters: false,
        foreign: false,
    };
    let screen = a.e.screen_context_resume(&resume);
    assert!(screen.full.contains(INSIDE), "{}", screen.full);
    a.round("move_file смета.txt > documents\nread_file смета.txt\ndone\n");
    // Экран собран дважды, а кроме самого файла не тронуто ничего.
    assert_eq!(a.files.calls(), [r"pdf read Загрузки\письмо.txt"; 2]);
}
