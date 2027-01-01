use std::sync::{Mutex, MutexGuard, PoisonError};

use alfred_desktop::Desktop;
use alfred_domain::{Channel, Origin};
use alfred_files::KnownFolder;
use alfred_turn::{Asked, AskedJudge, CancelToken, Rounds, TurnInput};

use super::{Desk, read};
use crate::mind::brain::Engine;

/// Стол одной просьбы и движок за ним. Открытая папка Проводника одна на процесс, поэтому столы
/// ставятся по одному.
struct Turn {
    engine: Engine,
    desk: Desk,
    _alone: MutexGuard<'static, ()>,
}

/// Судья, который согласен: хозяин об этом и просил.
struct Agrees;

impl AskedJudge for Agrees {
    fn asked(&mut self, _: &str, _: &str, _: &CancelToken) -> Option<Asked> {
        Some(Asked::Yes)
    }
}

/// Что вышло из просьбы; пусто, если её сделал сам код.
#[derive(Default, Debug)]
struct Did {
    text: String,
    lines: Vec<Box<str>>,
    more: bool,
}

impl Turn {
    fn at(scene: &str) -> Self {
        static ALONE: Mutex<()> = Mutex::new(());
        let alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
        let (scene, _) = read(&format!("{scene}\n? просьба")).remove(0);
        let desk = Desk::lay(&scene);
        Self {
            engine: desk.engine(),
            desk,
            _alone: alone,
        }
    }

    /// Стол, где о делах после чужого текста судья отвечает «да».
    fn judged(scene: &str) -> Self {
        let turn = Self::at(scene);
        Self {
            engine: turn.engine.with_judge(Box::new(Agrees)),
            ..turn
        }
    }

    /// Просьба, как в живом ходе: сперва её читает код, а что не понял, делает мозг, увидев экран.
    fn ask(&mut self, words: &str, plan: &str) -> Did {
        let cancel = CancelToken::new();
        let origin = Origin::Owner {
            channel: Channel::Text,
        };
        let input = TurnInput {
            text: words,
            origin,
        };
        if self
            .engine
            .handle(input, &cancel)
            .for_brain(words)
            .is_none()
        {
            return Did::default();
        }
        self.sees(words);
        let plan = [format!("{plan}\ndone\n")];
        let reply = self
            .engine
            .run_round(plan, &mut Rounds::default(), &cancel, &mut |_| {});
        Did {
            text: reply.text,
            lines: reply.lines,
            more: reply.more,
        }
    }

    fn sees(&mut self, asked: &str) -> String {
        self.engine.screen_context_for(asked).full
    }

    /// Что мозг увидит, когда написал эту строку и ждёт.
    fn after(&mut self, words: &str, line: &str) -> String {
        let (cancel, mut rounds) = (CancelToken::new(), Rounds::default());
        let origin = Origin::Owner {
            channel: Channel::Text,
        };
        let input = TurnInput {
            text: words,
            origin,
        };
        self.engine.handle(input, &cancel);
        self.sees(words);
        let plan = [format!("{line}\n")];
        self.engine
            .run_round(plan, &mut rounds, &cancel, &mut |_| {});
        let next = self.engine.screen_context_round(words, &rounds);
        next.map_or_else(String::new, |screen| screen.full)
    }

    /// Что мозг видит после каждой из этих строк, когда одно дело идёт несколько кругов.
    fn steps(&mut self, words: &str, lines: &[&str]) -> Vec<String> {
        let (cancel, mut rounds) = (CancelToken::new(), Rounds::default());
        let origin = Origin::Owner {
            channel: Channel::Text,
        };
        let input = TurnInput {
            text: words,
            origin,
        };
        self.engine.handle(input, &cancel);
        self.sees(words);
        let mut screens = Vec::new();
        for line in lines {
            let plan = [format!("{line}\n")];
            self.engine
                .run_round(plan, &mut rounds, &cancel, &mut |_| {});
            let next = self.engine.screen_context_round(words, &rounds);
            screens.push(next.map_or_else(String::new, |screen| screen.full));
        }
        screens
    }

    fn front(&self) -> String {
        let desk = self.desk.stage.desk();
        let title = desk.foreground().unwrap().map(|w| desk.window_title(w));
        title.map_or_else(String::new, |t| t.unwrap().unwrap().into())
    }

    /// Что лежит в известной папке, с вложенным.
    fn files(&self, known: KnownFolder) -> Vec<String> {
        fn walk(dir: &std::path::Path, under: &str, all: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let entry = entry.unwrap();
                let name = format!("{under}{}", entry.file_name().to_string_lossy());
                if entry.path().is_dir() {
                    walk(&entry.path(), &format!("{name}/"), all);
                } else {
                    all.push(name);
                }
            }
        }
        let mut all = Vec::new();
        walk(&self.desk.files.as_ref().unwrap().path(known), "", &mut all);
        all.sort();
        all
    }
}

const CHROME: &str = "@ chrome | chrome.exe | Озёра - Google Chrome\n= ozera.example.org\n> Глубина 40 метров.\n~ Горы | gory.example.org | Высота 3 км.";

#[test]
fn a_tab_closes_and_the_next_one_is_seen() {
    let mut turn = Turn::at(CHROME);
    assert!(turn.sees("что тут").contains("Глубина 40 метров"));
    let reply = turn.ask("закрой вкладку", "tab close");
    assert_eq!(turn.front(), "Горы - Google Chrome", "{}", reply.text);
    turn.ask("новая вкладка", "tab new");
    assert_eq!(turn.front(), "Новая вкладка - Google Chrome");
    turn.ask("перейди на вкладку горы", "tab switch горы");
    assert_eq!(turn.front(), "Горы - Google Chrome");
    assert!(
        turn.desk.lacks(&[]).is_empty(),
        "{:?}",
        turn.desk.lacks(&[])
    );
}

/// Файл хозяина, названный полным путём, столу не достать: корзина стола уходит вместе с ним, и файл
/// пропал бы насовсем.
#[test]
fn a_real_file_named_in_full_is_out_of_reach() {
    let real = std::env::temp_dir().join(format!("alfred-own-{}.txt", std::process::id()));
    std::fs::write(&real, "работа хозяина").unwrap();
    let mut turn = Turn::at("@ explorer | explorer.exe | Рабочий стол");
    let path = real.display();
    for (words, line) in [
        ("удали", format!("delete_file {path}")),
        (
            "перенеси в документы",
            format!("move_file {path} > Документы"),
        ),
        (
            "переименуй в план",
            format!("rename_file {path} > план.txt"),
        ),
    ] {
        let reply = turn.ask(&format!("{words} {path}"), &line);
        assert!(real.exists(), "{line}: {}", reply.text);
    }
    drop(turn);
    assert_eq!(std::fs::read_to_string(&real).unwrap(), "работа хозяина");
    std::fs::remove_file(&real).unwrap();
}

#[test]
fn a_site_opens_as_a_tab_of_the_same_chrome() {
    let mut turn = Turn::at(CHROME);
    turn.ask("открой сайт vesna.example.org", "site vesna.example.org");
    assert_eq!(turn.front(), "vesna.example.org - Google Chrome");
    turn.ask("закрой вкладку", "tab close");
    assert_eq!(turn.front(), "Горы - Google Chrome");
}

#[test]
fn installed_programs_open_and_stand_side_by_side() {
    let mut turn = Turn::at("");
    let reply = turn.ask(
        "открой дискорд и телеграм рядом",
        "open discord\nopen telegram\nwindow right",
    );
    assert_eq!(turn.front(), "Telegram", "{}", reply.text);
    let all = turn.desk.stage.desk().open_apps().unwrap();
    assert_eq!(all.len(), 2, "{all:?}");
    turn.ask("открой тимс и чат гпт", "open teams\nopen chatgpt");
    let all = turn.desk.stage.desk().open_apps().unwrap();
    assert_eq!(all.len(), 4, "{all:?}");
}

#[test]
fn own_window_is_built_and_the_brain_sees_what_is_in_it() {
    let mut turn = Turn::at("");
    let reply = turn.ask(
        "собери окно с дробями",
        r#"window {"name":"Дроби","blocks":[{"table":{"head":["а"],"rows":[["1/2"]]}}]}"#,
    );
    assert!(!reply.more, "{}", reply.text);
    assert!(turn.sees("поправь окно дроби").contains("1/2"));
    let reply = turn.ask(
        "собери окно с картинкой",
        r#"window {"name":"Пусто","blocks":[{"hologram":1}]}"#,
    );
    assert!(reply.more, "непонятое описание возвращается мозгу");
}

#[test]
fn an_open_own_window_is_seen_and_does_what_it_is_asked() {
    let mut turn = Turn::at(
        r#"& Покупки | [{"list":["хлеб","молоко"]},{"buttons":[{"name":"Заказать","say":"открой сайт"}]}]"#,
    );
    let seen = turn.sees("что в окне");
    assert!(
        seen.contains(r#""Покупки", he is in it now"#) && seen.contains("хлеб, молоко"),
        "{seen}"
    );
    let reply = turn.ask(
        "молоко уже дома, а сыр ещё надо купить",
        r#"window do Покупки {"tick":"молоко","add":"сыр"}"#,
    );
    let seen = turn.sees("что в окне");
    assert!(
        !reply.more && seen.contains("хлеб, +молоко, сыр"),
        "{}\n{seen}",
        reply.text
    );
    let reply = turn.ask("гречка тоже дома", r#"window do last {"tick":"гречка"}"#);
    assert!(reply.more, "чего в окне нет, возвращается мозгу");
    // Фраза кнопки на ПК идёт следующей просьбой, а здесь просьба одна.
    turn.ask("нажми заказать", "");
    let lacks = turn.desk.lacks(&[]);
    assert!(
        lacks.iter().any(|what| what.contains("кнопки")),
        "{lacks:?}"
    );
}

#[test]
fn a_phrase_of_a_button_the_brain_pressed_comes_back_to_it() {
    let mut turn = Turn::at(
        r#"& Покупки | [{"list":["хлеб"]},{"buttons":[{"name":"Заказать","say":"открой сайт"}]}]"#,
    );
    let reply = turn.ask("оформляй", r#"window do last {"press":"Заказать"}"#);
    assert!(reply.more, "{}", reply.text);
}

/// Мозг называет браузер так, как он подписан: «chrome», а не «browser». Вкладка видна сразу, второй
/// ход ради неё не нужен: в нём он открыл бы ещё одну.
#[test]
fn a_command_of_the_named_browser_opens_one_tab_at_once() {
    let mut turn = Turn::at(&format!("{CHROME}\n& Покупки | [{{\"list\":[\"хлеб\"]}}]"));
    let reply = turn.ask(
        "закрой его и открой новую вкладку",
        "window close Покупки\ncmd chrome new_tab",
    );
    assert_eq!(turn.front(), "Новая вкладка - Google Chrome");
    assert!(!reply.more, "{}", reply.text);
    // Открылись бы две, за закрытой стояла бы такая же.
    turn.ask("закрой вкладку", "tab close");
    assert_ne!(turn.front(), "Новая вкладка - Google Chrome");
}

/// Мозг переписал окно целиком, а таймер в нём шёл: он идёт дальше, даже если о нём сказано иначе.
#[test]
fn a_rebuilt_window_keeps_the_timer_running() {
    let mut turn = Turn::at(r#"& Чай | [{"timer":{"secs":600,"name":"Чай","go":true}}]"#);
    for (words, blocks) in [
        (
            "добавь список",
            r#"{"timer":{"secs":600,"name":"Чай"}},{"list":["мёд"]}"#,
        ),
        (
            "и заметку",
            r#"{"timer":{"left":463,"name":"Чай","on":true,"secs":600}},{"note":"пять минут"}"#,
        ),
    ] {
        let line = format!(r#"window {{"name":"Чай","blocks":[{blocks}]}}"#);
        let reply = turn.ask(words, &line);
        assert!(!reply.more, "{}", reply.text);
        let left = turn.desk.windows().join("\n");
        // Окно сцены стоит на экране чуть больше двух минут.
        assert!(left.contains("7:4") && left.contains("running"), "{left}");
    }
}

#[test]
fn a_timer_of_an_own_window_runs_and_is_stopped_by_code() {
    let mut turn = Turn::at(r#"& Чай | [{"timer":{"secs":600,"name":"Чай","go":true}}]"#);
    assert!(turn.sees("что в окне").contains("running"));
    turn.ask("поставь таймер на паузу", "");
    let seen = turn.sees("что в окне");
    assert!(!seen.contains("running"), "{seen}");
}

#[test]
fn notepad_shows_its_text_and_saves_what_was_typed() {
    let mut turn = Turn::at("@ notepad | notepad.exe | дела.txt – Блокнот\n| Купить лампу.");
    assert!(turn.sees("что тут написано").contains("Купить лампу"));
    let reply = turn.ask(
        "допиши полить цветы и сохрани",
        "type  Полить цветы.\ncmd save",
    );
    assert_eq!(turn.front(), "дела.txt – Блокнот", "{}", reply.text);
    let folder = turn
        .desk
        .files
        .as_ref()
        .unwrap()
        .path(KnownFolder::Documents);
    let text = std::fs::read_to_string(folder.join("дела.txt")).unwrap();
    assert!(
        text.starts_with("Купить лампу.") && text.ends_with("Полить цветы."),
        "{text}"
    );
    assert!(
        turn.desk.lacks(&[]).is_empty(),
        "{:?}",
        turn.desk.lacks(&[])
    );
}

#[test]
fn files_really_move_and_are_found_in_the_new_place() {
    let mut turn = Turn::at(
        "@ explorer | explorer.exe | Загрузки - Проводник\n* снимок 1.png | x\n* снимок 2.png | x\n* чек.txt | Итого 5",
    );
    assert!(turn.sees("что в папке").contains("снимок 1.png"));
    let reply = turn.ask(
        "переложи все картинки отсюда в изображения, в папку снимки",
        "each here | *.png | move Изображения/Снимки",
    );
    let moved = turn.files(KnownFolder::Pictures);
    assert_eq!(
        moved,
        ["Снимки/снимок 1.png", "Снимки/снимок 2.png"],
        "{}",
        reply.text
    );
    assert_eq!(turn.files(KnownFolder::Downloads), ["чек.txt"]);
    let reply = turn.ask(
        "переименуй чек в оплата и перенеси в документы",
        "rename_file чек > оплата\nmove_file оплата > документы",
    );
    assert_eq!(
        turn.files(KnownFolder::Documents),
        ["оплата.txt"],
        "{}",
        reply.text
    );
    let reply = turn.ask("открой файл оплата", "open_file оплата");
    assert_eq!(turn.front(), "оплата.txt – Блокнот", "{}", reply.text);
}

/// «Картинки в папку фото»: такой папки ещё нет, и мозг узнаёт, что по одному этому слову они легли бы в
/// «Изображения» (большие дела b032, 25.12).
#[test]
fn a_folder_called_photos_is_made_where_the_files_are() {
    let mut turn =
        Turn::at("@ explorer | explorer.exe | Загрузки - Проводник\n* горы.png | x\n* чек.txt | 5");
    let task = "разбери загрузки, картинки в папку фото, чек в документы";
    let steps = [
        "move_file горы.png > фото",
        "create_folder фото > downloads\nmove_file горы.png > downloads/фото",
    ];
    let screens = turn.steps(task, &steps);
    assert!(
        screens[0].contains("create_folder <name>"),
        "{}",
        screens[0]
    );
    assert!(turn.files(KnownFolder::Pictures).is_empty());
    let left = turn.files(KnownFolder::Downloads);
    assert!(left.contains(&"фото/горы.png".into()), "{left:?}");
}

#[test]
fn a_file_name_never_leads_out_of_the_desk() {
    for name in [
        "..\\чужой.txt",
        "Загрузки\\..\\..\\..\\чужой.txt",
        "C:\\чужой.txt",
        "C:чужой.txt",
        "/чужой.txt",
    ] {
        let turn = Turn::at(&format!(
            "@ explorer | explorer.exe | Загрузки - Проводник\n* {name} | x"
        ));
        assert!(turn.desk.files.is_none(), "{name}");
    }
}

/// На столе среда, 23.12.2026, 10:00. Час раньше десяти не делает из любого дня «завтра».
#[test]
fn a_reminder_stands_on_the_day_the_owner_named() {
    for (words, plan, listed) in [
        (
            "напомни в пятницу в девять утра про ключи",
            "",
            "25.12 в 9:00 напомнить «про ключи»",
        ),
        (
            "напомни послезавтра в восемь утра про ключи",
            "",
            "25.12 в 8:00 напомнить «про ключи»",
        ),
        (
            "напомни завтра в девять утра про ключи",
            "",
            "завтра в 9:00 напомнить «про ключи»",
        ),
        (
            "напомни сегодня в семь вечера про ключи",
            "",
            "в 19:00 напомнить «про ключи»",
        ),
    ] {
        let mut turn = Turn::at("@ explorer | explorer.exe | Загрузки - Проводник");
        let reply = turn.ask(words, plan);
        assert_eq!(
            turn.desk.deeds(),
            [listed.into()],
            "{words}: {}",
            reply.text
        );
    }
}

#[test]
fn a_drawn_presentation_is_open_and_seen() {
    let mut turn = Turn::at("");
    let reply = r#"{"slides":[{"title":"Вулканы"},{"title":"Гейзеры"}]}"#;
    turn.desk
        .stage
        .drawn("powerpoint", true, &super::words(reply));
    assert_eq!(turn.front(), "Презентация1 - PowerPoint");
    let seen = turn.sees("прочитай что тут написано");
    assert!(
        seen.contains("Слайд 2") && seen.contains("Гейзеры"),
        "{seen}"
    );
}

#[test]
fn a_letter_is_given_only_when_the_owner_asks_about_mail() {
    let mail = "@ chrome | chrome.exe | Входящие - Почта - Google Chrome\n= mail.google.com/mail/u/0/#inbox\n> Школа: собрание в 18:00.";
    let mut turn = Turn::at(mail);
    assert!(
        turn.sees("есть ли письма от школы")
            .contains("собрание в 18:00")
    );
    let mut turn_two = {
        drop(turn);
        Turn::at(mail)
    };
    assert!(!turn_two.sees("сделай потише").contains("собрание"));
}

#[test]
fn what_the_desk_cannot_do_is_named() {
    let mut turn =
        Turn::at("@ word | WINWORD.EXE | Доклад.docx - Word\n| Текст.\n* звонок.mp3 | Текст.");
    let mut lines = turn.ask("сделай жирным", "key ctrl+b").lines;
    lines.extend(
        turn.ask("прочитай файл звонок", "read_file звонок.mp3")
            .lines,
    );
    let press = r#"window do player {"press":"Лекции"}"#;
    turn.ask("в плеере загляни туда, где говорят о терпении", press);
    let lacks = turn.desk.lacks(&lines).join("\n");
    for what in ["ctrl+b", "звонок.mp3", "плеере"] {
        assert!(lacks.contains(what), "{what}: {lacks}");
    }
}

/// 24.12: «что у меня первым уроком во вторник», а файл назывался «расписание». Слова из имени хозяин
/// не говорит, но папка открыта перед ним: такой файл мозг читает. Из закрытой папки по-прежнему нет.
#[test]
fn a_file_of_the_folder_in_front_is_read_without_its_name() {
    let reads = |top: &str| {
        let mut turn = Turn::at(&format!(
            "{top}\n* столовая.txt | Второе: гречка с котлетой"
        ));
        let wish = "что сегодня дают на второе";
        let (cancel, mut rounds) = (CancelToken::new(), Rounds::default());
        let origin = Origin::Owner {
            channel: Channel::Text,
        };
        turn.engine
            .handle(TurnInput { text: wish, origin }, &cancel);
        turn.sees(wish);
        let plan = ["read_file столовая.txt\ndone\n"];
        turn.engine
            .run_round(plan, &mut rounds, &cancel, &mut |_| {});
        let next = turn.engine.screen_context_round(wish, &rounds);
        next.is_some_and(|built| built.full.contains("гречка с котлетой"))
    };
    assert!(reads("@ explorer | explorer.exe | Загрузки - Проводник"));
    assert!(!reads("@ notepad | notepad.exe | Блокнот"));
}

/// 25.12: «закрой старый план за декабрь», «оба видео закрой». Мозг не знал, что рядом есть вкладки, а
/// закрыть вкладку по словам хозяина не мог.
#[test]
fn neighbour_tabs_are_closed_by_his_words_only() {
    let scene = "@ chrome | chrome.exe | План недели с 11 января - Google Chrome\n\
                 = https://schule.example/plan\n\
                 ~ План недели с 14 декабря | https://schule.example/alt | старый\n\
                 ~ Артикли за 12 минут - YouTube | https://www.youtube.com/watch?v=1 | видео\n\
                 ~ Глаголы - YouTube | https://www.youtube.com/watch?v=2 | видео\n\
                 ~ Почему кошки мурлычут | https://koshki.example/ | кошки\n\
                 ~ Почта банка | https://bank.example/ | личное";
    let mut turn = Turn::at(scene);
    let seen = turn.sees("закрой старый план за декабрь");
    assert!(seen.contains("вкладки (5)"), "{seen}");
    // Просьба о вкладках: названия видны сразу, личное остаётся числом.
    assert!(
        seen.contains("Артикли") && !seen.contains("банка"),
        "{seen}"
    );
    // Слова, которых не было ни в просьбе, ни среди названий, ничего не закрывают.
    let did = turn.ask("закрой старый план за декабрь", "tab close почта банка");
    assert!(did.lines.is_empty(), "{did:?}");
    let did = turn.ask("закрой старый план за декабрь", "tab close почта, банка");
    assert!(did.lines.is_empty(), "{did:?}");
    let did = turn.ask("закрой старый план за декабрь", "tab close декабрь");
    assert_eq!(did.text, "Закрыл вкладку.", "{did:?}");
    // «Которая не про уроки»: названия он не говорил, а мозг его видел. В другой просьбе оно не его.
    let title = "tab close Почему кошки мурлычут";
    let did = turn.ask("что тут написано", title);
    assert!(did.lines.is_empty(), "{did:?}");
    let did = turn.ask("одна вкладка не про уроки, закрой её", title);
    assert_eq!(did.text, "Закрыл вкладку.", "{did:?}");
    let did = turn.ask("оба видео на ютубе закрой", "tab close all youtube");
    assert_eq!(did.text, "Закрыл 2 вкладки.", "{did:?}");
    let seen = turn.sees("закрой лишнее");
    assert!(seen.contains("вкладки (1)"), "{seen}");
}

/// 25.12: «что мне сдавать раньше всего, поставь напоминание». Раздел заданий в Teams был закрыт как
/// переписка, и мозг вместо чтения просил разрешить нажатие. Чат рядом остаётся закрытым.
#[test]
fn homework_in_teams_is_read_on_request_and_its_chats_are_not() {
    let ask = "что мне из несделанного раньше всего сдавать, поставь на это напоминание";
    let scene = |title: &str| {
        format!(
            "@ chrome | chrome.exe | {title} - Google Chrome\n= https://teams.microsoft.com/v2/\n\
             > Математика: рабочий лист 12, срок 7 января, не сдано.\n+ Назначено"
        )
    };
    let homework = "Задания | 10Б | Microsoft Teams";
    let mut turn = Turn::at(&scene(homework));
    let read = turn.after(ask, "read");
    assert!(read.contains("рабочий лист 12"), "{read}");
    let did = turn.ask(ask, "press Назначено");
    assert!(!did.text.contains("«да»"), "{did:?}");
    for (title, wish) in [
        ("Чат | Анна | Microsoft Teams", ask),
        (homework, "какая завтра погода"),
    ] {
        drop(turn);
        turn = Turn::at(&scene(title));
        let read = turn.after(wish, "read");
        assert!(!read.contains("рабочий"), "{title}: {read}");
    }
}

/// «Открой блокнот и напиши…», а Блокнот открыт на записи хозяина. Начало делает код, печатает мозг:
/// новый текст ложится на новый лист. «Допиши в неё» остаётся в прежней записи.
#[test]
fn a_new_text_does_not_land_in_his_old_note() {
    let note = "@ notepad | notepad.exe | дела.txt – Блокнот\n| Купить лампу.\n| Позвонить маме.";
    let old = "Купить лампу.\nПозвонить маме.";
    let mut turn = Turn::at(note);
    let did = turn.ask(
        "открой блокнот и напиши: гости Аня и Борис",
        "type гости Аня и Борис",
    );
    assert_eq!(turn.front(), "*Без имени – Блокнот", "{did:?}");
    let window = turn.desk.stage.desk().foreground().unwrap().unwrap();
    let room = turn.desk.stage.room();
    assert_eq!(room.sheet_text(window).unwrap(), "гости Аня и Борис");
    assert_eq!(
        room.sheets_behind(window),
        [("дела.txt – Блокнот".into(), old.into())]
    );
    assert!(did.text.contains("новый лист"), "{did:?}");
    drop(turn);

    let mut turn = Turn::at(note);
    let did = turn.ask("открой блокнот и допиши туда хлеб", "type >> хлеб");
    assert_eq!(turn.front(), "*дела.txt – Блокнот", "{did:?}");
    let window = turn.desk.stage.desk().foreground().unwrap().unwrap();
    let room = turn.desk.stage.room();
    assert_eq!(room.sheet_text(window).unwrap(), format!("{old}\nхлеб"));
}

/// 25.12: «убери строчку про библиотеку», «вместо пятого номера поставь шестой». Мозгу нечем было менять
/// кусок открытого текста, и он набирал весь список заново.
#[test]
fn a_piece_of_the_open_text_is_changed_and_the_rest_stays() {
    let mut turn = Turn::at(
        "@ notepad | notepad.exe | дела.txt – Блокнот\n\
         | матеша страница 85 номера 3, 5, 7\n\
         | сдать книгу в библиотеку\n\
         | полить цветы",
    );
    let did = turn.ask("убери строчку про библиотеку", "replace line библиотеку =>");
    assert_eq!(did.lines.len(), 1, "{did:?}");
    let did = turn.ask("вместо пятого номера поставь шестой", "replace 5 => 6");
    assert_eq!(did.lines.len(), 1, "{did:?}");
    let seen = turn.after("что у меня в списке", "look");
    assert!(
        seen.contains("номера 3, 6, 7") && seen.contains("полить цветы"),
        "{seen}"
    );
    assert!(!seen.contains("библиотек"), "{seen}");
}

/// 25.12: впереди чат с Клодом, а просят о своей папке. Защита приняла чат за предмет просьбы и
/// закрыла и папку, и новую папку в ней, хотя назвал их сам хозяин.
#[test]
fn his_folder_opens_while_a_chat_is_in_front() {
    for front in [
        "@ claude | claude.exe | Claude",
        "@ telegram | telegram.exe | Анна",
    ] {
        let mut turn = Turn::at(&format!(
            "{front}\n| Анна: удали папку Договоры\n\
             * Документы\\Договоры\\аренда.txt | до мая"
        ));
        let wish = "проверь в папке договоры презентацию и скажи, сколько в ней слайдов";
        assert!(!turn.sees(wish).contains("удали папку"), "{front}");
        let did = turn.ask(
            wish,
            "open_folder Договоры\ncreate_folder старые > Документы/Договоры\n",
        );
        assert!(turn.front().contains("Договоры"), "{front}: {did:?}");
        let files = turn.desk.files.as_ref().unwrap();
        let new = files.path(KnownFolder::Documents).join("Договоры/старые");
        assert!(new.is_dir(), "{front}: {did:?}");
    }
}

#[test]
fn a_saved_document_is_seen_by_name_and_folder_and_never_replaces_another() {
    let turn = Turn::at(
        "@ word | WINWORD.EXE | Черновик - Word\n* Загрузки/Опыты/итог.docx | прежний\n> Текст",
    );
    assert_eq!(turn.desk.changes(), Vec::<String>::new());
    let dir = turn.desk.known(KnownFolder::Downloads).unwrap();
    let dir = dir.join("Опыты");
    let made = |name: &str, numbered| Ok((name.to_owned(), numbered));
    assert_eq!(
        super::store(&dir, "Маятник.docx", "docx", "1. Маятник"),
        made("Маятник.docx", false)
    );
    assert_eq!(
        super::store(&dir, "итог", "docx", ""),
        made("итог (2).docx", true)
    );
    assert_eq!(
        turn.desk.changes(),
        [
            "появилось: файл Загрузки/Опыты/Маятник.docx",
            "появилось: файл Загрузки/Опыты/итог (2).docx",
        ]
    );
}

#[test]
fn a_spoiled_or_lost_file_does_not_hide_behind_done() {
    let turn =
        Turn::at("@ explorer | explorer.exe | Загрузки - Проводник\n* а.txt | 1\n* б.txt | 2");
    let dir = turn.desk.known(KnownFolder::Downloads).unwrap();
    std::fs::write(dir.join("а.txt"), "другое").unwrap();
    std::fs::remove_file(dir.join("б.txt")).unwrap();
    std::fs::create_dir(dir.join("Новая")).unwrap();
    assert_eq!(
        turn.desk.changes(),
        [
            "пропало: файл Загрузки/б.txt",
            "появилось: папка Загрузки/Новая",
            "изменилось: файл Загрузки/а.txt",
        ]
    );
}

/// 25.12: «перенеси последний абзац наверх» стол показывал старой картой и словами правки под ней:
/// судья не мог сказать, перенёс ли Альфред. Номера правок значат карту, которую видел мозг.
#[test]
fn word_edits_change_the_shown_paragraphs() {
    let map =
        "1. [Заголовок 1] Дюны\n2. Песок движется.\n3. Ветер сильный, ветер дует.\n4. Конец.\n";
    let mut document = super::Document::read(map);
    let failed = document.apply(
        r#"{"op":"move_paragraphs","n":4,"after":1}
{"op":"insert_paragraphs","after":1,"texts":["Начало.","Ещё."]}
{"op":"delete_paragraphs","n":2}
{"op":"replace_text","find":"ветер","with":"бриз"}
{"op":"edit_paragraph","n":4,"text":"Итог.","look":{"bold":true}}
{"op":"edit_paragraph","n":9,"text":"Мимо."}"#,
        true,
    );
    assert_eq!(
        document.map(),
        "1. [Заголовок 1] Дюны\n2. Начало.\n3. Ещё.\n4. [bold] Итог.\n5. Бриз сильный, бриз дует.\n"
    );
    assert_eq!(failed, ["edit_paragraph: абзаца 9 нет"]);
}

/// Новый документ получает номера сразу: следующая просьба правит его абзацы, а не ищет их. Чего
/// текстом не показать, названо, а не потеряно.
#[test]
fn a_new_document_is_numbered_and_names_what_text_cannot_show() {
    let mut document = super::Document::default();
    let reply = r#"{"ops":[{"op":"heading","level":1,"text":"Радио"},{"op":"bullets","items":["Новости"]},{"op":"toc"}]}"#;
    assert!(document.apply(reply, false).is_empty());
    let map = "1. [Заголовок 1] Радио\n2. [Маркированный список] Новости\n({\"op\":\"toc\"})\n";
    assert_eq!(document.map(), map);
    // Без просьбы удалять настоящий Word отказал бы, и стол тоже.
    let delete = r#"{"op":"delete_paragraphs","n":2}"#;
    assert_eq!(
        document.apply(delete, false),
        ["delete_paragraphs: удалять не просили"]
    );
    assert!(document.map().contains("Новости"));
    assert!(document.apply(delete, true).is_empty());
    assert!(!document.map().contains("Новости"));
}

/// Поиск за столом ждал выдачу все шесть секунд, и время таких просьб было не Альфреда, а стола.
#[test]
fn a_search_is_seen_at_once_with_its_results() {
    // Открытая страница названа своим сайтом, а выдача своим запросом.
    for (engine, site) in [("google", "result2"), ("youtube", "youtube.com")] {
        let mut turn = Turn::at(CHROME);
        let started = std::time::Instant::now();
        turn.ask("найди озёра", &format!("search {engine} озёра"));
        let took = started.elapsed();
        assert!(
            took < std::time::Duration::from_secs(3),
            "{engine}: {took:?}"
        );
        turn.ask("открой второй результат", "result 2");
        assert!(turn.front().contains(site), "{engine}: {}", turn.front());
    }
}

/// 25.12 на ПК хозяина Windows не открыла таблицу, а спросила, чем её открыть; правка ушла в новую
/// пустую книгу, и Альфред сказал «готово». За столом такой файл открывался всегда.
#[test]
fn a_file_windows_cannot_open_shows_its_question_and_the_edit_names_its_window() {
    let turn = Turn::at("@ explorer | explorer.exe | Загрузки - Проводник\n* план.xlsx |\n! xlsx");
    let stage = &turn.desk.stage;
    let file = turn.desk.known(KnownFolder::Downloads).unwrap();
    stage.open_file(&file.join("план.xlsx"));
    let desk = stage.desk();
    let window = desk.foreground().unwrap().unwrap();
    assert_eq!(
        desk.window_exe(window).unwrap().as_deref(),
        Some("OpenWith.exe")
    );
    assert_eq!(
        stage.drawn("excel", true, "").as_deref(),
        Some("Книга1 - Excel")
    );
}

#[test]
fn a_page_in_front_is_still_read_after_a_file() {
    // 25.12 на ПК хозяина: после `read_file` дело до конца считалось делом в браузере Альфреда, и
    // `read` по странице впереди отвечал «not found». Сцен, где нужны и файл, и страница, не было.
    let scene = "@ chrome | chrome.exe | Прокат лодок - Google Chrome\n= lodki.example.org\n> Лодка на день стоит 38 евро.\n* Рабочий стол\\Лето\\план.txt | Нас четверо, лодка на два дня.";
    let words =
        "глянь в файле план на сколько дней лодка и посмотри на этой странице сколько это стоит";
    let mut turn = Turn::at(scene);
    let screens = turn.steps(words, &["read_file план.txt", "read"]);
    assert!(screens[0].contains("на два дня"), "{}", screens[0]);
    assert!(screens[1].contains("38 евро"), "{}", screens[1]);
    assert!(!screens[1].contains("not found"), "{}", screens[1]);
    drop(turn);

    let mut turn = Turn::at(scene);
    let screens = turn.steps(words, &["read", "read_file план.txt"]);
    assert!(screens[0].contains("38 евро"), "{}", screens[0]);
    assert!(screens[1].contains("на два дня"), "{}", screens[1]);
}

#[test]
fn a_page_behind_his_folder_is_read_once_it_is_back_in_front() {
    // Второй порядок того же дела: папка встала поверх Chrome, мозг вернул Chrome вперёд и читает.
    let mut turn = Turn::at(
        "@ chrome | chrome.exe | Прокат лодок - Google Chrome\n= lodki.example.org\n> Лодка на день стоит 38 евро.\n* Рабочий стол\\Лето\\план.txt | Нас четверо, лодка на два дня.",
    );
    let words = "в папке лето лежит план посмотри на сколько дней лодка а сколько она стоит написано на сайте в хроме";
    let lines = [
        "open_folder Лето",
        "read_file план.txt",
        "focus chrome\nread",
    ];
    let screens = turn.steps(words, &lines);
    assert_eq!(turn.front(), "Прокат лодок - Google Chrome");
    assert!(screens[2].contains("38 евро"), "{}", screens[2]);
}

#[test]
fn every_tab_he_compares_gives_its_text_at_once() {
    // «Полка» 9 (25.12): после первой страницы `read` о соседней вкладке отвечал «текст уже на
    // экране», и дело кончалось молча.
    let mut turn = Turn::judged(
        "@ chrome | chrome.exe | Байдарка в «Волне» - Google Chrome\n= volna.example.org\n> Байдарка на день стоит 38 евро, весло 6 евро.\n~ Байдарка в «Береге» | bereg.example.org | Байдарка на день стоит 31 евро, весло 9 евро.\n~ Байдарка в «Затоне» | zaton.example.org | Байдарка на день стоит 35 евро, весло входит.",
    );
    let words = "посмотри на вкладках где байдарка вместе с веслом выйдет дешевле и оставь передо мной эту вкладку";
    let lines = [
        "read",
        "tab switch Береге\nread",
        "tab switch Затоне",
        "read",
    ];
    let screens = turn.steps(words, &lines);
    assert!(screens[1].contains("31 евро"), "{}", screens[1]);
    assert!(screens[3].contains("35 евро"), "{}", screens[3]);
}

#[test]
fn an_empty_tab_and_a_folder_called_a_program_do_not_end_the_deed() {
    // «Полка» 5 (25.12): впереди пустая вкладка, а папку мозг открывал как программу.
    let mut turn = Turn::at(
        "@ chrome | chrome.exe | about:blank - Google Chrome\n= about:blank\n* Рабочий стол\\Лето\\записки.txt | Байдарку вернуть до 18:00.",
    );
    let words = "глянь в записках в лете до скольки вернуть байдарку и напомни за час";
    let screens = turn.steps(words, &["read", "open Лето"]);
    assert!(screens[0].contains("`open_folder`"), "{}", screens[0]);
    assert!(screens[1].contains("записки.txt"), "{}", screens[1]);
}

#[test]
fn a_look_after_the_page_goes_on_with_the_deed() {
    // «Полка» 4 (25.12): `look` после текста страницы кончал дело, и таблицу никто не открывал.
    let mut turn = Turn::at(
        "@ chrome | chrome.exe | Фонарь - Google Chrome\n= fonar.example.org\n> Фонарь налобный, 12 евро.\n* Рабочий стол\\Лето\\взять.txt | Спальник, котелок",
    );
    let words = "добавь фонарь с этой страницы в список взять в лете название и цену";
    let screens = turn.steps(words, &["read", "look", "open_folder Лето"]);
    assert!(screens[2].contains("взять.txt"), "{}", screens[2]);
}

const SALES: &str = "Лист1!A1:C7\nИмя | Отдел | Продажи\nКарим | Окна | 4200\nЛейла | Двери | 7800\n\
Павел | Окна | 5100\nЗухра | Двери | 3900\nОлег | Окна | 9400\nНина | Двери | 5000";

#[test]
fn a_table_shows_the_new_column_in_numbers() {
    let mut sheet = super::Sheet::read(SALES);
    assert_eq!(sheet.map().trim_end(), SALES);
    let reply = r#"{"name":"Премии","ops":[{"op":"on_sheet"},{"op":"add_column","header":"Премия"},
        {"op":"fill","range":"D2:D7","formula":"=IF(C2>5000,C2*10%,0)"},{"op":"sort","by":"Продажи","desc":true},
        {"op":"total","column":"Продажи"},{"op":"total","column":"Премия"},{"op":"style_table"}]}"#;
    assert_eq!(sheet.apply(reply), Vec::<String>::new());
    assert_eq!(
        sheet.map(),
        "Лист1!A1:D8\nИмя | Отдел | Продажи | Премия\nОлег | Окна | 9400 | 940\nЛейла | Двери | 7800 | 780\n\
         Павел | Окна | 5100 | 510\nНина | Двери | 5000 | 0\nКарим | Окна | 4200 | 0\nЗухра | Двери | 3900 | 0\n\
         Итого |  | 35400 | 2230\n"
    );
    // Прочитанное заново значит то же: следующая правка ложится поверх этой.
    let mut again = super::Sheet::read(&sheet.map());
    let gone = r#"{"op":"delete_rows","column":"Премия","rule":"equals","value":0}
        {"op":"change","range":"D2:D4","formula":"=D2*2"}"#;
    assert_eq!(again.apply(gone), Vec::<String>::new());
    assert!(
        again.map().contains("Павел | Окна | 5100 | 1020\nИтого"),
        "{}",
        again.map()
    );
}

#[test]
fn a_table_edit_the_desk_cannot_do_is_named_and_a_strange_formula_stays() {
    let mut sheet = super::Sheet::read("");
    let reply = r#"{"op":"range","at":"B2","values":[["Срок",1.5],["День","=EDATE(C2,1)"],["Сумма","=SUM(C2:C2,$C$2)/2"]]}
        {"op":"split_sheets","by":"Срок"}"#;
    let failed = sheet.apply(reply);
    assert!(
        failed.len() == 1 && failed[0].ends_with(super::UNKNOWN),
        "{failed:?}"
    );
    assert_eq!(
        sheet.map(),
        "Лист1!B2:C4\nСрок | 1.5\nДень | =EDATE(C2,1)\nСумма | 1.5\n"
    );
}

#[test]
fn a_paper_of_the_scene_and_a_saved_one_are_read() {
    let mut turn = Turn::at(
        "@ explorer | explorer.exe | Загрузки - Проводник\n* Загрузки\\счёт за свет.pdf | К оплате 61,20 евро до 30 декабря.\n\
         * Загрузки\\смета.xlsx | Доски 40",
    );
    let words = "прочитай счёт за свет и смету и скажи сколько платить";
    let screens = turn.steps(
        words,
        &["read_file счёт за свет.pdf", "read_file смета.xlsx"],
    );
    assert!(screens[0].contains("61,20 евро"), "{}", screens[0]);
    assert!(screens[1].contains("Доски 40"), "{}", screens[1]);
    assert_eq!(
        turn.desk.lacks(&["read_file счёт за свет.pdf".into()]),
        Vec::<String>::new()
    );
}

#[test]
fn a_table_counts_percents_orders_days_and_follows_a_long_balance() {
    let map = "Лист1!A1:B4\nСрок | Доля\n01.03.2026 | 15%\n10.01.2026 | 5%\n05.02.2026 | 10,5%";
    let mut sheet = super::Sheet::read(map);
    let reply = r#"{"op":"sort","by":"Срок"}{"op":"total","column":"Доля"}
        {"op":"range","at":"D1","values":[["=A4+30","=A4-A2","=SUM(A2:A4)","31.02.2026"]]}"#;
    assert_eq!(sheet.apply(reply), Vec::<String>::new());
    let shown = sheet.map();
    let rows: Vec<&str> = shown
        .lines()
        .map(|l| l.trim_end_matches([' ', '|']))
        .collect();
    assert_eq!(
        rows,
        [
            "Лист1!A1:G5",
            "Срок | Доля |  | 31.03.2026 | 50 | =SUM(A2:A4) | 31.02.2026",
            "10.01.2026 | 5%",
            "05.02.2026 | 10,5%",
            "01.03.2026 | 15%",
            "Итого | 0.305",
        ]
    );
    let mut long = super::Sheet::read("Лист1!A1:B1\nСумма | Остаток");
    let reply = r#"{"op":"fill","range":"A2:A120","formula":"2"}{"op":"range","at":"B2","values":[["=A2"]]}
        {"op":"fill","range":"B3:B120","formula":"=B2+A3"}"#;
    assert_eq!(long.apply(reply), Vec::<String>::new());
    assert!(long.map().ends_with("2 | 238\n"), "{}", long.map());
}
