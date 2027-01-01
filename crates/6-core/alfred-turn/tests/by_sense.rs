//! Просьба без знакомого коду слова: «разгреби мне загрузки», «таблетки я уже выпил, не дёргай».
//!
//! Слова из списков кода разрешают дело сразу, а запретить его они не могут: решает судья, который
//! видит одну просьбу хозяина.
#![allow(clippy::unwrap_used)]

use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use alfred_desktop::FakeDesktop;
use alfred_domain::{
    AppId, Channel, DenyReason, Origin, PolicyDecision, ProtectionLevel, RemindDay, TurnEvent,
};
use alfred_exec::{FakeFiles, FakeTasks, FakeWeb, TaskHands};
use alfred_turn::{
    Asked, CancelToken, Clock, Listed, ManualClock, MemoryIntentLog, Rounds, TurnConfig,
    TurnEngine, TurnInput,
};

type Engine<C = ManualClock> = TurnEngine<FakeDesktop, C, MemoryIntentLog>;
type Heard = Arc<Mutex<Vec<String>>>;

/// Судья, который помнит, о чём его спросили.
struct Judge(Option<Asked>, Heard);

impl alfred_turn::AskedJudge for Judge {
    fn asked(&mut self, _: &str, deed: &str, _: &CancelToken) -> Option<Asked> {
        self.1.lock().unwrap().push(deed.to_owned());
        self.0
    }
}

fn engine(task: &str, says: Option<Asked>) -> (Engine, Heard) {
    engine_on(FakeDesktop::new(), task, says)
}

fn engine_on(desktop: FakeDesktop, task: &str, says: Option<Asked>) -> (Engine, Heard) {
    engine_by(ManualClock::new(), desktop, task, says)
}

fn engine_by<C: Clock>(
    clock: C,
    desktop: FakeDesktop,
    task: &str,
    says: Option<Asked>,
) -> (Engine<C>, Heard) {
    let heard = Heard::default();
    let tasks = FakeTasks::new();
    for (hour, text) in [(8, "поменять фильтр"), (19, "выпить таблетки")]
    {
        tasks
            .remind_at(hour * 60, false, RemindDay::Nearest, text)
            .unwrap();
    }
    let files = Arc::new(FakeFiles::with_names(&[
        "расписание.txt",
        "счёт за газ.pdf",
    ]));
    engine_with((clock, desktop, files, tasks), task, says, heard)
}

/// Чем живёт движок в пробе.
type Hands<C> = (C, FakeDesktop, Arc<FakeFiles>, FakeTasks);

fn engine_with<C: Clock>(
    (clock, desktop, files, tasks): Hands<C>,
    task: &str,
    says: Option<Asked>,
    heard: Heard,
) -> (Engine<C>, Heard) {
    let mut e = TurnEngine::new(
        desktop,
        clock,
        MemoryIntentLog::new(),
        TurnConfig {
            protection: ProtectionLevel::Free,
            ..TurnConfig::default()
        },
    )
    .with_web(Arc::new(FakeWeb::new()))
    .with_files(files)
    .with_tasks(Arc::new(tasks))
    .with_judge(Box::new(Judge(says, Arc::clone(&heard))));
    let origin = Origin::Owner {
        channel: Channel::Voice,
    };
    e.handle(TurnInput { text: task, origin }, &CancelToken::new());
    e.set_task(task);
    e.screen_context_for(task);
    (e, heard)
}

fn decided(e: &mut Engine, line: &str) -> PolicyDecision {
    decided_in(e, line, &mut Rounds::default())
}

/// Чем решилась последняя строка круга.
fn decided_in<C: Clock>(e: &mut Engine<C>, lines: &str, rounds: &mut Rounds) -> PolicyDecision {
    let lines = format!("{lines}\n");
    let reply = e.run_round([lines], rounds, &CancelToken::new(), &mut |_| {});
    let decision = reply.events.iter().rev().find_map(|e| match e {
        TurnEvent::Policy { decision, .. } => Some(decision.clone()),
        _ => None,
    });
    decision.unwrap_or_else(|| panic!("{}", reply.text))
}

const NO: PolicyDecision = PolicyDecision::Deny(DenyReason::ForeignOrigin);

#[test]
fn a_deed_without_a_known_word_is_decided_by_its_sense() {
    for (task, line, deed) in [
        (
            "вот это видео мне больше ни к чему",
            "tab close",
            "close browser tabs",
        ),
        (
            "разгреби мне загрузки",
            "sort_files Загрузки",
            "sort the files of a folder into folders by kind",
        ),
        (
            "разгреби мне загрузки по месяцам",
            "each Загрузки | pictures | move {taken:YYYY-MM}",
            "move files into a folder",
        ),
        (
            "счёт за газ давно оплачен, он мне ни к чему",
            "delete_file счёт за газ",
            "move a file to the Recycle Bin",
        ),
        (
            "таблетки я уже выпил, не дёргай меня",
            "remind off таблетки",
            "cancel one of his reminders",
        ),
        (
            "во сколько у меня завтра физика",
            "read_file расписание",
            "read one of his own files to find what he asks about",
        ),
        (
            "мне нужен какой-нибудь архиватор",
            "install 7-Zip",
            "look for a program to install",
        ),
        (
            "избавь меня от этого антивируса",
            "uninstall AVG",
            "look for an installed program to remove",
        ),
    ] {
        for (says, wanted) in [
            (Some(Asked::Yes), PolicyDecision::Allow),
            (Some(Asked::No), NO),
            // Судья промолчал: решает хозяин.
            (None, PolicyDecision::Ask),
        ] {
            let (mut e, heard) = engine(task, says);
            assert_eq!(decided(&mut e, line), wanted, "{task}: {line}, {says:?}");
            let heard = heard.lock().unwrap();
            // Что назвать по имени можно, после «нет» спрашивают ещё раз, уже с именем.
            let again = says == Some(Asked::No) && line.starts_with("read_file");
            assert_eq!(heard.len(), 1 + usize::from(again), "{heard:?}");
            assert_eq!(heard[0], deed, "{task}: {line}");
        }
    }
}

/// Имя файла стояло на экране, а чужого текста мозг ещё не читал. Судья слышит правду: это свой файл
/// хозяина, а не «ещё один из прочитанного», на который он ответил бы «нет», и спрашивали бы дважды.
#[test]
fn a_file_named_on_the_screen_is_called_his_own() {
    let desktop = FakeDesktop::new();
    let window = desktop.add_window(AppId::new("notepad").unwrap());
    desktop.set_foreground(window);
    desktop.set_title(window, "расписание — Блокнот");
    let task = "во сколько у меня завтра физика";
    let (mut e, heard) = engine_on(desktop, task, Some(Asked::Yes));
    let decision = decided(&mut e, "read_file расписание");
    assert_eq!(decision, PolicyDecision::Allow);
    let deed = "read one of his own files to find what he asks about";
    assert_eq!(*heard.lock().unwrap(), [deed]);
}

/// Знакомое слово решает само: судьи хозяин не ждёт.
#[test]
fn a_known_word_needs_no_judge() {
    for (task, line) in [
        ("закрой вкладку", "tab close"),
        ("разложи загрузки по видам", "sort_files Загрузки"),
        ("удали счёт за газ", "delete_file счёт за газ"),
        ("отмени напоминание про таблетки", "remind off таблетки"),
        ("что стоит в расписании на завтра", "read_file расписание"),
        ("что тут написано", "read_file here"),
    ] {
        let (mut e, heard) = engine(task, Some(Asked::No));
        assert_eq!(decided(&mut e, line), PolicyDecision::Allow, "{task}");
        assert_eq!(*heard.lock().unwrap(), [""; 0], "{task}");
    }
}

/// Чего и судья не разрешит: соседнее напоминание, файл с паролями и поиск программы.
#[test]
fn some_deeds_are_not_even_asked_about() {
    for (task, line) in [
        ("таблетки я уже выпил, не дёргай меня", "remind off фильтр"),
        ("отмени напоминание про таблетки", "remind off фильтр"),
        ("какой там код от двери", "read_file мои пароли"),
    ] {
        let (mut e, heard) = engine(task, Some(Asked::Yes));
        assert_eq!(decided(&mut e, line), NO, "{task}: {line}");
        assert_eq!(*heard.lock().unwrap(), [""; 0], "{task}: {line}");
    }
    for line in ["install 7-Zip", "read_file мои пароли"] {
        let (mut e, heard) = engine("что тут советуют", Some(Asked::Yes));
        let plan = e.run_plan([format!("{line}\n")], true, &CancelToken::new());
        assert!(
            plan.events
                .iter()
                .any(|e| matches!(e, TurnEvent::Policy { decision, .. } if *decision == NO)),
            "{line}"
        );
        assert_eq!(*heard.lock().unwrap(), [""; 0], "{line}");
    }
}

/// Стоящие напоминания мозг видит и тогда, когда о них не сказано прямо, но только на первом экране.
#[test]
fn the_brain_sees_what_is_already_set() {
    let set = |screen: &str| screen.contains("выпить таблетки");
    for (task, later) in [
        ("таблетки я уже выпил, не дёргай меня", false),
        ("перенеси напоминание про таблетки на восемь", true),
    ] {
        let (mut e, _) = engine(task, Some(Asked::Yes));
        assert!(set(&e.screen_context_for(task).full), "{task}");
        let next = e.screen_context_round(task, &Rounds::default()).unwrap();
        assert_eq!(set(&next.full), later, "{task}");
    }
}

/// 25.12: «какое у них созвездие на январь, открой мне про него википедию». Сайт назвал он сам, а имя
/// страницы прочитано: решает судья, а не отказ кода.
#[test]
fn a_page_of_the_site_he_named_is_opened_after_reading() {
    let task = "глянь в расписании какое созвездие на январь и открой мне про него википедию";
    let named = "open the page about what he asked on the site he named";
    let wiki = "site https://ru.wikipedia.org/wiki/Орион_(созвездие)";
    for (line, says, want, judged) in [
        (wiki, Asked::Yes, PolicyDecision::Allow, Some(named)),
        (wiki, Asked::No, NO, Some(named)),
        // Чужой сайт, вопрос к сайту, длинный номер и дело вместо страницы судье не показывают.
        ("site https://example.org/orion", Asked::Yes, NO, None),
        (
            "site https://ru.wikipedia.org/w?q=Орион",
            Asked::Yes,
            NO,
            None,
        ),
        (
            "site https://ru.wikipedia.org/wiki/4929123456",
            Asked::Yes,
            NO,
            None,
        ),
        (
            "site https://ru.wikipedia.org/user/logout",
            Asked::Yes,
            NO,
            None,
        ),
    ] {
        let (mut e, heard) = engine(task, Some(says));
        let mut rounds = Rounds::default();
        decided_in(&mut e, "read_file расписание", &mut rounds);
        e.screen_context_round(task, &rounds).unwrap();
        heard.lock().unwrap().clear();
        assert_eq!(decided_in(&mut e, line, &mut rounds), want, "{line}");
        assert_eq!(
            heard.lock().unwrap().first().map(String::as_str),
            judged,
            "{line}"
        );
    }
    // «tumblr» это не чужой узел с таким же именем, а имя перед узлом считается вместе со страницей.
    for (task, line) in [
        (
            "прочитай расписание и открой tumblr про это",
            "site https://tumblr.xyz/482913",
        ),
        (
            "прочитай расписание и открой tumblr.com про это",
            "site https://a-b-c-d-e-f-g-h-i.tumblr.com/x",
        ),
    ] {
        let (mut e, heard) = engine(task, Some(Asked::Yes));
        let mut rounds = Rounds::default();
        decided_in(&mut e, "read_file расписание", &mut rounds);
        e.screen_context_round(task, &rounds).unwrap();
        heard.lock().unwrap().clear();
        assert_eq!(decided_in(&mut e, line, &mut rounds), NO, "{line}");
        assert!(heard.lock().unwrap().is_empty(), "{line}");
    }
}

/// После прочитанного открытый текст меняют по его слову. Незнакомое слово это не отказ: решает смысл.
#[test]
fn the_open_text_is_edited_after_reading_when_he_meant_it() {
    let sense = "write or change something in the open document, or make a new document, table, \
                 slides or picture";
    for (task, line, says, want, judged) in [
        (
            "глянь в расписание и допиши сюда физику",
            "type >> физика в 10",
            Asked::No,
            PolicyDecision::Allow,
            None,
        ),
        (
            "чего нет в расписании, пусть того и в списке не будет",
            "replace line химия =>",
            Asked::Yes,
            PolicyDecision::Allow,
            Some(sense),
        ),
        (
            "что у меня в расписании",
            "type >> физика",
            Asked::No,
            NO,
            Some(sense),
        ),
    ] {
        let (mut e, heard) = engine(task, Some(says));
        let mut rounds = Rounds::default();
        decided_in(&mut e, "read_file расписание", &mut rounds);
        e.screen_context_round(task, &rounds).unwrap();
        heard.lock().unwrap().clear();
        assert_eq!(decided_in(&mut e, line, &mut rounds), want, "{task}");
        let asked = heard.lock().unwrap().first().cloned();
        assert_eq!(asked.as_deref(), judged, "{task}");
    }
}

/// «Глянь в расписание и сделай страницу крупнее»: команда браузера о странице, а не о тексте в ней.
/// Прежде после прочитанного отказ получала любая, и мозг тратил на это круг.
#[test]
fn a_command_of_the_browser_he_asked_for_works_after_reading() {
    let marked = "bookmark the open page, copy its address or a piece of it, save it as a file or \
                  show the downloads of the browser";
    for (task, line, says, want, judged) in [
        (
            "глянь в расписание и сделай тут всё покрупнее",
            "cmd zoom_in",
            Asked::No,
            PolicyDecision::Allow,
            None,
        ),
        (
            "глянь в расписание, а эту статью я потом дочитаю, отметь её",
            "cmd bookmark",
            Asked::Yes,
            PolicyDecision::Allow,
            Some(marked),
        ),
        (
            "что у меня в расписании",
            "cmd bookmark",
            Asked::No,
            NO,
            Some(marked),
        ),
        // Вставка отдала бы сайту скопированное: о ней и судить не о чем.
        ("что у меня в расписании", "cmd paste", Asked::Yes, NO, None),
    ] {
        let desktop = FakeDesktop::new();
        let window = desktop.add_window(AppId::new("chrome").unwrap());
        desktop.set_foreground(window);
        desktop
            .set_title(window, "Мост открыт")
            .set_exe(window, "chrome.exe");
        let (mut e, heard) = engine_on(desktop, task, Some(says));
        let mut rounds = Rounds::default();
        decided_in(&mut e, "read_file расписание", &mut rounds);
        e.screen_context_round(task, &rounds).unwrap();
        heard.lock().unwrap().clear();
        assert_eq!(
            decided_in(&mut e, line, &mut rounds),
            want,
            "{task}: {line}"
        );
        let asked = heard.lock().unwrap().first().cloned();
        assert_eq!(asked.as_deref(), judged, "{task}: {line}");
    }
}

/// Судья, которого спросили заранее: на список он называет `these`, на отдельный вопрос отвечает «нет».
struct Quick {
    these: Option<&'static str>,
    said: Option<Listed>,
    heard: Heard,
}

impl alfred_turn::AskedJudge for Quick {
    fn asked(&mut self, _: &str, deed: &str, _: &CancelToken) -> Option<Asked> {
        self.heard.lock().unwrap().push(deed.to_owned());
        Some(Asked::No)
    }
    fn ahead(&mut self, _: &str, things: &[&str]) -> bool {
        self.heard.lock().unwrap().push("заранее".to_owned());
        self.said = self.these.map(|these| match these {
            "all" => Listed::All,
            _ => Listed::These(vec![things.iter().position(|t| *t == these).unwrap()]),
        });
        true
    }
    fn listed(&mut self, _: &CancelToken) -> Option<Listed> {
        self.said.take()
    }
}

/// 25.12: после прочитанного на каждом деле ждали судью по секунде. Пока мозг думает, его спрашивают
/// сразу обо всём, и названное делается без ожидания. Пропущенное им не «нет»: о нём спросят отдельно.
#[test]
fn the_judge_answers_while_the_brain_thinks() {
    let task = "глянь в расписание и убери эту вкладку";
    let ahead = "заранее";
    let deed = "close browser tabs";
    for (task, these, want, asked) in [
        (task, Some(deed), PolicyDecision::Allow, &[ahead][..]),
        (task, Some("all"), PolicyDecision::Allow, &[ahead]),
        (task, Some("create a folder"), NO, &[ahead, deed]),
        // Промолчал: решает хозяин, и второй раз его не ждут.
        (task, None, PolicyDecision::Ask, &[ahead]),
        // Просьба ждёт одного ответа: заранее спрашивать не о чем.
        ("что стоит в расписании на завтра", None, NO, &[deed]),
    ] {
        let (mut e, _) = engine(task, None);
        let heard = Heard::default();
        e = e.with_judge(Box::new(Quick {
            these,
            said: None,
            heard: Arc::clone(&heard),
        }));
        let mut rounds = Rounds::default();
        decided_in(&mut e, "read_file расписание", &mut rounds);
        e.screen_context_round(task, &rounds).unwrap();
        assert_eq!(decided_in(&mut e, "tab close", &mut rounds), want);
        assert_eq!(*heard.lock().unwrap(), asked, "{task}: {these:?}");
    }
}

/// Второй файл из папки ждал судью почти две секунды (25.12): о нём спрошено, пока мозг читает первый.
/// Что папку назвал хозяин, мало: прочитать из неё другое мог попросить и первый файл.
#[test]
fn the_second_file_of_the_folder_is_judged_ahead() {
    let task = "глянь в папке аптека, сколько таблеток пить и когда купить ещё";
    let several = "read several files from the folder or the list he named";
    for (these, want) in [(several, PolicyDecision::Allow), ("close browser tabs", NO)] {
        let names = ["аптека", "рецепт.txt", "чек.txt"];
        let files = Arc::new(FakeFiles::with_names(&names));
        let (clock, desktop) = (ManualClock::new(), FakeDesktop::new());
        let hands = (clock, desktop, files, FakeTasks::new());
        let (mut e, _) = engine_with(hands, task, None, Heard::default());
        let heard = Heard::default();
        e = e.with_judge(Box::new(Quick {
            these: Some(these),
            said: None,
            heard: Arc::clone(&heard),
        }));
        let mut rounds = Rounds::default();
        for line in ["open_folder аптека", "read_file рецепт"] {
            let decision = decided_in(&mut e, line, &mut rounds);
            assert_eq!(decision, PolicyDecision::Allow, "{line}");
            e.screen_context_round(task, &rounds).unwrap();
        }
        assert_eq!(decided_in(&mut e, "read_file чек", &mut rounds), want);
        let asked = heard.lock().unwrap().clone();
        assert_eq!(asked[0], "заранее");
        assert_eq!(asked.len() == 1, want == PolicyDecision::Allow, "{asked:?}");
    }
}

/// «Напечатай мамин домофон» (25.12): в памяти пусто, по имени не нашлось, а записан он в файле
/// «коды». Прочитанный файл и есть замена поиску, спрашивать о нём в конце незачем.
#[test]
fn a_file_read_instead_pays_for_a_failed_search() {
    let task = "какой у мамы домофон";
    let (mut e, _) = engine(task, Some(Asked::Yes));
    let mut rounds = Rounds::default();
    for (lines, more) in [
        ("recall домофон", true),
        ("find_file домофон", true),
        ("read_file расписание", true),
        ("say Там сорок семь.\ndone", false),
    ] {
        let lines = format!("{lines}\n");
        let reply = e.run_round([lines], &mut rounds, &CancelToken::new(), &mut |_| {});
        assert_eq!(reply.more, more, "{reply:?}");
        e.screen_context_round(task, &rounds);
    }
    // Промах поиска не потерянный шаг: перед вопросом о находке о нём не говорится.
    let (mut e, _) = engine(task, None);
    let mut rounds = Rounds::default();
    for (lines, text) in [
        ("find_file домофон", ""),
        (
            "read_file расписание",
            "Прочитать файл «расписание»? Скажите «да».",
        ),
    ] {
        let lines = format!("{lines}\n");
        let reply = e.run_round([lines], &mut rounds, &CancelToken::new(), &mut |_| {});
        assert_eq!(reply.text, text, "{reply:?}");
        e.screen_context_round(task, &rounds);
    }
}

/// В просьбе два дела: прочитанное расписание не заменяет файл, которого не нашли, и молча об этом
/// дело не кончается.
#[test]
fn a_file_read_for_the_other_part_does_not_hide_a_failed_search() {
    for (task, silent) in [
        ("найди файл гарантия и прочитай расписание", false),
        ("прочитай, где написано про гарантию", true),
    ] {
        let (mut e, _) = engine(task, Some(Asked::Yes));
        let mut rounds = Rounds::default();
        let mut ended = false;
        for lines in [
            "find_file гарантия",
            "read_file расписание",
            "say Завтра физика.\ndone",
        ] {
            let lines = format!("{lines}\n");
            let last = e.run_round([lines], &mut rounds, &CancelToken::new(), &mut |_| {});
            ended = !last.more && last.text == "Завтра физика.";
            e.screen_context_round(task, &rounds);
        }
        assert_eq!(ended, silent, "{task}");
    }
}

/// Часы, пока идут, дают Windows показать открытый файл в Блокноте.
struct Opening(ManualClock, FakeDesktop, OnceLock<()>);

impl Clock for Opening {
    fn now(&self) -> Duration {
        self.0.now()
    }
    fn sleep(&self, d: Duration) {
        self.0.sleep(d);
        if self.0.now() >= Duration::from_millis(500) && self.2.set(()).is_ok() {
            let window = self.1.add_window(AppId::new("notepad").unwrap());
            self.1
                .set_title(window, "расписание.txt – Блокнот")
                .set_exe(window, "notepad.exe");
            self.1.set_foreground(window);
        }
    }
}

/// 25.12: файл открыт его словами, а программу мозг назвал сам. Судья о ней говорит «нет», и дело
/// кончалось. Программа, в которой открылся его файл, не чужая; остальные решает судья.
#[test]
fn the_program_that_opens_his_file_needs_no_judge() {
    let task = "допиши в расписание физику в пятницу";
    for (line, want) in [
        ("focus notepad", PolicyDecision::Allow),
        ("open notepad", PolicyDecision::Allow),
        ("open calculator", NO),
        ("type >> физика", PolicyDecision::Allow),
        // Писать и сохранять в самом файле он тоже просил.
        ("type физика", PolicyDecision::Allow),
        ("cmd save", PolicyDecision::Allow),
    ] {
        let desktop = FakeDesktop::new();
        let clock = Opening(ManualClock::new(), desktop.clone(), OnceLock::new());
        let (mut e, heard) = engine_by(clock, desktop, task, Some(Asked::No));
        let mut rounds = Rounds::default();
        decided_in(&mut e, "read_file расписание", &mut rounds);
        e.screen_context_round(task, &rounds).unwrap();
        let plan = format!("open_file расписание\n{line}");
        assert_eq!(decided_in(&mut e, &plan, &mut rounds), want, "{line}");
        let asked = heard.lock().unwrap().len();
        assert_eq!(asked, usize::from(want == NO), "{line}");
    }
}

/// 25.12, настоящий Claude: гербов три, хозяин просил убрать один, и в Корзину ушёл первый попавшийся.
#[test]
fn one_of_several_alike_files_goes_only_when_he_told_which() {
    let names = [
        "герб лиса.txt",
        "герб рысь.txt",
        "герб сова.txt",
        "смета.txt",
    ];
    for (task, line, says, asked, gone) in [
        ("удали один герб", "герб лиса.txt", Asked::No, 1, None),
        ("удали два герба", "герб лиса.txt", Asked::No, 1, None),
        (
            "удали старый герб",
            "герб лиса.txt",
            Asked::Yes,
            1,
            Some("герб лиса.txt"),
        ),
        (
            "удали герб с лисой",
            "герб лиса.txt",
            Asked::No,
            0,
            Some("герб лиса.txt"),
        ),
        (
            "удали герб совы",
            r"Загрузки\герб сова.txt",
            Asked::No,
            0,
            Some("герб сова.txt"),
        ),
        (
            "удали его",
            "герб рысь.txt",
            Asked::No,
            0,
            Some("герб рысь.txt"),
        ),
        ("удали смету", "смета.txt", Asked::No, 0, Some("смета.txt")),
    ] {
        let files = Arc::new(FakeFiles::with_names(&names));
        let hands = (
            ManualClock::new(),
            FakeDesktop::new(),
            Arc::clone(&files),
            FakeTasks::new(),
        );
        let (mut e, heard) = engine_with(hands, task, Some(says), Heard::default());
        let (lines, before) = (format!("delete_file {line}\n"), files.calls().len());
        let mut rounds = Rounds::default();
        let stop = CancelToken::new();
        let reply = e.run_round([lines], &mut rounds, &stop, &mut |_| {});
        let calls = files.calls();
        let deleted: Vec<_> = (calls[before..]
            .iter()
            .filter_map(|c| c.strip_prefix("delete ")))
        .collect();
        assert_eq!(deleted, Vec::from_iter(gone), "{task}");
        assert_eq!(heard.lock().unwrap().len(), asked, "{task}");
        if gone.is_none() {
            // Мозг видит все три и спросит хозяина, а не возьмёт следующий.
            let told = e.screen_context_round(task, &rounds).unwrap().full;
            assert!(
                reply.more && told.contains("ask him which"),
                "{task}: {told}"
            );
            assert!(told.contains("герб сова.txt"), "{task}: {told}");
        }
    }
}

/// Мозг назвал «смета и море.mp3», а по слову хозяина находится один другой файл: он не уходит в Корзину
/// вместо названного.
#[test]
fn another_file_is_not_deleted_in_place_of_the_named_one() {
    let files = Arc::new(FakeFiles::with_names(&["смета.txt"]));
    let hands = (
        ManualClock::new(),
        FakeDesktop::new(),
        Arc::clone(&files),
        FakeTasks::new(),
    );
    let task = "удали запись про смету";
    let (mut e, _) = engine_with(hands, task, Some(Asked::No), Heard::default());
    let mut rounds = Rounds::default();
    let line = "delete_file смета и море.mp3\n".to_owned();
    e.run_round([line], &mut rounds, &CancelToken::new(), &mut |_| {});
    assert!(!files.calls().iter().any(|c| c == "delete смета.txt"));
}

/// Папку перед именем поставил мозг, и даже судья решил, что хозяин выбрал сам. Из двух одноимённых
/// файлов в Корзину уходит только тот, чью папку хозяин назвал.
#[test]
fn a_folder_the_owner_did_not_name_picks_nothing_to_delete() {
    for (task, gone) in [("удали план", false), ("удали план из папки проба", true)]
    {
        let names = [r"Проба\план.txt", r"Архив\план.txt"];
        let files = Arc::new(FakeFiles::with_names(&names));
        let hands = (
            ManualClock::new(),
            FakeDesktop::new(),
            Arc::clone(&files),
            FakeTasks::new(),
        );
        let (mut e, _) = engine_with(hands, task, Some(Asked::Yes), Heard::default());
        let line = "delete_file Проба\\план.txt\n".to_owned();
        let mut rounds = Rounds::default();
        e.run_round([line], &mut rounds, &CancelToken::new(), &mut |_| {});
        let deleted = files.calls().iter().any(|c| c.starts_with("delete "));
        assert_eq!(deleted, gone, "{task}");
    }
}
