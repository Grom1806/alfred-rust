#![allow(clippy::unwrap_used)]

use alfred_desktop::{
    Content, ContentItem, ContentKind, ElementState, FakeUiHands, OpenText, ToggleState, UiElement,
    UiRect, UiRole, UiScript,
};
use alfred_domain::WindowRef;

use super::*;
use crate::tasks::Verdict;

const REPLY: &str = "\
task поставь ширину {0} и высоту \"{1}\"
check shown = {2}
data 10 | 20 | 200
data 11 | 21 | 231
data 12 | 22 | 264
data 13 | 23 | 299
data 14 | 24 | 336
data 15 | 25 | 375
data 16 | 26 | 416
data 17 | 27 | 459
task сохрани документ как {0}
check text = {0}
data a
data b
data c
data d
data e
data f
data g
data h
task включи {0}
check on Сетка
data 1 | 1
task напиши {0}
check text = {0}
data раз два
data три
data четыре
data пять
data шесть
data семь
data восемь
data девять
task напиши {0} большими буквами
check text = {1}
data раз два | РАЗ ДВА
data три | ТРИ
data четыре | ЧЕТЫРЕ
data пять | ПЯТЬ
data шесть | ШЕСТЬ
data семь | СЕМЬ
data восемь | ВОСЕМЬ
data девять | ДЕВЯТЬ";

#[test]
fn only_checkable_harmless_tasks_with_different_data_are_taken() {
    let tasks = parse_tasks(REPLY, &|_| true, &[]);
    assert_eq!(tasks.len(), 2, "{tasks:?}");
    let sized = tasks[0].case(1).unwrap();
    assert_eq!(sized.phrase, "поставь ширину 11 и высоту 21");
    assert_eq!(sized.check, Check::Shown("231".into()));
    // Посчитанный ответ для чисел хозяина не известен, а текст просьбы известен.
    assert!(!sized.lasting);
    let typed = tasks[1].case(0).unwrap();
    assert_eq!(typed.phrase, "напиши «раз два» большими буквами");
    // «Напиши {0}» доказывает только набор.
    assert!(!typed.lasting);
    // Имени из проверки в программе нет: проверять нечего.
    let named = REPLY.replace("shown = {2}", "field Ширина = {0}");
    assert_eq!(parse_tasks(&named, &|_| false, &[]).len(), 1);
}

#[test]
fn lesson_lines_stay_on_the_sheet() {
    for ok in [
        "press Жирный",
        "press Вставка > Таблица",
        "menu Edit > Line Operations > Sort Lines",
        "set Шрифт = Arial",
        "type 12*7",
        "type =SUM(A1:A3)",
        "type - пункт списка",
        "key ctrl+b",
        "look",
        "say Готово",
    ] {
        assert!(may_run(ok), "{ok}");
    }
    for bad in [
        "open notepad",
        "site ya.ru",
        "delete_file отчёт",
        "press Сохранить",
        "key ctrl+s",
        "key ctrl+c,home",
        "key home, ctrl + v",
        "key ctrl+c*2",
        "key alt+f4",
        "key win+r",
        "press Ок @ chrome",
        "draw table",
        "power shutdown",
        "press Файл",
        "press File",
        "select Паспорт.docx",
        "press Обзор",
        "press Рисунки > Это устройство",
        "press Из текстового/CSV-файла",
        "press Импорт",
        r"set Имя = C:\\Users",
        "press Заменить все",
        "press Перезаписать",
        "press Установить обновления",
        "press Restart",
        "press Позвонить",
        "press Скачать",
        "press Активировать",
        "press Сменить пользователя",
        "press Изображения из интернета",
        "press Копировать",
        "press Главная > Вставить",
        "menu Run > Run",
        "key ctrl+v",
        "key alt+f",
        "press Диктовать",
        "press Dictate",
        "press Записать видео",
        "press Camera",
        "press Почта",
        "press Mail",
        "press Обратная связь",
        "press Вход",
        "press Настройки",
        "press Settings",
        "press Preferences",
        "press Справка",
        "key f1",
        "press Visual Basic",
        "press Доступ",
        "press Шаблоны",
        "press Получить данные",
        "press Из SQL",
        "press Подключения",
        "menu Сервис > Управление расширениями",
        "menu Tools > Extensions",
        "menu Сервис > Мастер рассылки писем",
        "menu Tools > Customize",
        "menu Сервис > Перевод",
        "menu Сервис > Защитить документ",
        "menu Insert > Hyperlink",
        "menu Insert > Object > OLE Object",
        "key alt+f11",
        r#"type =WEBSERVICE("http://a")"#,
        "type =cmd|'/c calc'!A1",
        r"type Итого\t=[Книга]Лист!A1",
        "set Формула = =cmd|'/c calc'!A1",
    ] {
        assert!(!may_run(bad), "{bad}");
    }
    for ask in ["найди в интернете погоду", "открой калькулятор"]
    {
        assert!(!harmless(ask), "{ask}");
    }
    assert!(harmless("установи масштаб 150"));
}

#[test]
fn the_result_is_read_and_a_search_box_is_not_the_sheet() {
    let window = WindowRef { handle: 1, pid: 1 };
    let hands = FakeUiHands::new();
    let add = |id: i32, name: &str, role| {
        hands.add(
            UiElement::new(vec![id].into(), name, role, true),
            UiScript::Done,
        );
    };
    add(1, "Итого: 184", UiRole::Text);
    add(2, "Сетка", UiRole::CheckBox);
    let shown = |v: &str| Check::Shown(v.into()).holds(&hands, window, None, true);
    assert_eq!(shown("184"), Some(true));
    assert_eq!(shown("84"), Some(false));
    let on = Check::On("сетка".into());
    assert_eq!(on.holds(&hands, window, None, true), None);
    hands.set_state(
        &[2],
        ElementState {
            enabled: true,
            toggle: Some(ToggleState::On),
            selected: None,
            expanded: None,
            value: Some("84 пт".into()),
            scrolled: None,
        },
    );
    assert_eq!(on.holds(&hands, window, None, true), Some(true));
    let field = |v: &str| Check::Field("Сетка".into(), v.into()).holds(&hands, window, None, true);
    assert_eq!((field("84"), field("85")), (Some(true), Some(false)));

    hands.set_focused_element("Лист", UiRole::Document);
    hands.set_focused_value("привет мир");
    let sheet = sheet_of(&hands);
    let text = Check::Text("привет".into());
    // Часть листа итогом своего листа не считается, а в работе хозяина её достаточно.
    assert_eq!(
        text.holds(&hands, window, sheet.as_ref(), true),
        Some(false)
    );
    assert_eq!(
        text.holds(&hands, window, sheet.as_ref(), false),
        Some(true)
    );
    // Другой регистр и другие переносы это другой текст.
    let upper = Check::Text("ПРИВЕТ МИР".into());
    assert_eq!(
        upper.holds(&hands, window, sheet.as_ref(), true),
        Some(false)
    );
    let rows = Check::Text(r"привет\nмир".into());
    assert_eq!(
        rows.holds(&hands, window, sheet.as_ref(), true),
        Some(false)
    );
    let by = |lines: &[&str]| {
        (
            answer_typed(&upper, "", lines),
            answer_typed(&rows, "", lines),
        )
    };
    assert_eq!(by(&["type ПРИВЕТ МИР"]), (true, false));
    assert_eq!(by(&["type привет", "key enter", "type мир"]), (false, true));
    assert_eq!(by(&["type привет мир", "press UPPERCASE"]), (false, false));
    let total = |phrase: &str, line: &str| {
        let shown = Check::Shown("84".into());
        let field = Check::Field("B1".into(), "84".into());
        (
            answer_typed(&shown, phrase, &[line]),
            answer_typed(&field, phrase, &[line]),
        )
    };
    assert_eq!(total("сложи 42 и 42", "set B1 = 84"), (true, true));
    assert_eq!(total("сложи 42 и 42", "set B1 = 42+42"), (false, false));
    assert_eq!(total("поставь 84", "type 84"), (false, false));
    hands.set_focused_element("Найти", UiRole::Edit);
    assert_ne!(
        text.holds(&hands, window, sheet.as_ref(), false),
        Some(true)
    );
}

/// Программа, где верен только способ с правильными данными и короткий путь через `type`.
struct Fake {
    kept: Vec<Vec<String>>,
    said: Vec<String>,
    saved: Vec<Course>,
    /// Мозг ошибается на первом задании.
    clumsy: bool,
    /// Способ мозга пишет данные первого задания, а не просьбы.
    fixed: bool,
    left: usize,
    /// Следующая попытка сорвётся не по вине дела.
    trouble: bool,
}

impl Class for Fake {
    fn attempt(&mut self, case: &Case, how: How<'_>) -> Option<Attempt> {
        self.left = self.left.checked_sub(1)?;
        let want = case
            .phrase
            .trim_start_matches("напиши ")
            .trim_end_matches(" большими буквами")
            .trim_matches(['«', '»']);
        let known = self.kept.last().filter(|_| matches!(how, How::Usual));
        let (lines, brain) = match how {
            How::Way(way) => (way.to_vec(), false),
            How::Usual if known.is_some() => (vec![format!("type {want}")], false),
            How::Usual if std::mem::take(&mut self.clumsy) => (vec!["press Не то".into()], true),
            _ => {
                let word = if self.fixed { "РАЗ ДВА" } else { want };
                let long = vec!["press Вставка".into(), format!("set Текст = {word}")];
                (long, true)
            }
        };
        let right = lines
            .last()
            .is_some_and(|l| l.to_lowercase().ends_with(&format!(" {want}")));
        Some(Attempt {
            verdict: if right { Verdict::Pass } else { Verdict::Fail },
            ms: 1,
            brain,
            lines,
            clean: true,
            why: "нет текста".into(),
            lost: std::mem::take(&mut self.trouble),
        })
    }
    fn shorter(&mut self, _: &Case, way: &[String]) -> Vec<Vec<String>> {
        vec![vec![way[1].replace("set Текст = ", "type ")]]
    }
    fn keep(&mut self, _: &Case, way: &[String]) -> bool {
        self.kept.push(way.to_vec());
        true
    }
    fn forget(&mut self, _: &Case) {
        self.kept.pop();
    }
    fn stage(&mut self, _: &'static str) {}
    fn save(&mut self, course: &Course) {
        self.saved.push(course.clone());
    }
    fn say(&mut self, line: &str) {
        self.said.push(line.to_owned());
    }
}

fn lesson(clumsy: bool, fixed: bool, left: usize) -> (Vec<Pupil>, Fake) {
    let tasks = parse_tasks(REPLY, &|_| true, &[]);
    let mut fake = Fake {
        kept: Vec::new(),
        said: Vec::new(),
        saved: Vec::new(),
        clumsy,
        fixed,
        left,
        trouble: false,
    };
    let mut course = Course::new(tasks[1..].to_vec());
    course.go(&mut fake);
    (course.pupils().to_vec(), fake)
}

#[test]
fn a_way_is_kept_only_after_it_worked_on_other_data_and_then_needs_no_brain() {
    let (pupils, fake) = lesson(true, false, 99);
    assert_eq!(pupils[0].before.verdict, Verdict::Fail);
    // Сначала запомнен длинный, потом его сменил короткий, вышедший дважды.
    assert_eq!(pupils[0].learned, Some(1), "{:#?}", fake.said);
    let after = pupils[0].after.as_ref().unwrap();
    assert!(after.verdict == Verdict::Pass && !after.brain);

    // Удача с чужими данными не умение: на другом задании тот же способ неверен.
    let (pupils, fake) = lesson(false, true, 99);
    assert_eq!(pupils[0].before.verdict, Verdict::Pass);
    assert_eq!(pupils[0].learned, None);
    assert_eq!(fake.kept.len(), 0);

    // Урок оборван хозяином: ничего лишнего не исполняется и не запоминается.
    let (pupils, fake) = lesson(false, false, 1);
    assert!(pupils[0].after.is_none() && fake.kept.is_empty());
}

#[test]
fn a_deal_lost_to_trouble_is_left_for_the_next_lesson_and_then_taken_to_the_end() {
    let (_, mut fake) = lesson(false, false, 0);
    (fake.left, fake.trouble) = (99, true);
    let mut course = Course::new(parse_tasks(REPLY, &|_| true, &[])[1..].to_vec());
    course.go(&mut fake);
    assert!(course.pupils()[0].before.lost && !course.finished());
    assert!(fake.kept.is_empty() && course.pupils()[0].learned.is_none());
    course.go(&mut fake);
    assert!(course.finished(), "{:#?}", fake.said);
    assert_eq!(course.pupils()[0].learned, Some(1));
}

#[test]
fn a_broken_lesson_goes_on_from_the_first_task_not_done() {
    let dir = std::env::temp_dir().join(format!("alfred-saved-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let place = Saved::new(&dir, "editor", "Вставка");
    // Две попытки: замер до пройден, учёба оборвана.
    let (_, fake) = lesson(false, false, 2);
    place.store(fake.saved.last().unwrap(), 100).unwrap();
    let mut course = place.load(200, &|_| true).unwrap();
    let mut fake = lesson(false, false, 0).1;
    fake.left = 99;
    course.go(&mut fake);
    assert!(
        !fake.said.iter().any(|l| l.starts_with("до |")),
        "{:#?}",
        fake.said
    );
    assert!(course.pupils()[0].after.is_some());
    // Программа обновилась или прошло много времени: заново.
    assert!(
        Saved::new(&dir, "editor", "Другое")
            .load(200, &|_| true)
            .is_none()
    );
    assert!(place.load(u64::MAX, &|_| true).is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_refusal_says_what_to_do_instead_and_own_names_are_no_refusal() {
    let app = "editor";
    for (said, runs) in [
        (
            "menu Language > J > JSON @ Editor",
            "menu Language > J > JSON",
        ),
        ("cmd editor select_all", "cmd select_all"),
        ("type a @ editor #1", "type a @ editor #1"),
    ] {
        assert_eq!(homely(said, app), runs);
    }
    assert_eq!(refusal("menu Language > J > JSON"), None);
    assert_eq!(refusal("cmd select_all"), None);
    let foreign = homely("press Ок @ chrome", app);
    for (line, hint) in [
        (foreign.as_str(), "leave out"),
        ("press #13", "visible name"),
        ("menu Plugins > Encode", "sheet itself"),
        ("press Удалить", "only changes"),
        ("key ctrl+v", "clipboard"),
        ("cmd save", "select_all"),
        ("cmd find_in_files", "select_all"),
        ("The status bar is not listed.", "write only"),
    ] {
        let why = refusal(line).unwrap_or_default();
        assert!(why.contains(hint), "{line}: {why}");
    }
}

/// Проверка сама проходит испытание: ни один испорченный итог не принят, верные приняты все.
#[test]
fn no_spoilt_result_is_taken_for_a_right_one() {
    let window = WindowRef { handle: 1, pid: 1 };
    let told = |shown: &str, want: &str, selected: bool| {
        let hands = FakeUiHands::new();
        let text = shown.into();
        let open = OpenText {
            text,
            selected,
            cut: false,
        };
        hands.set_open_text(window, open);
        Check::Text(want.into()).holds(&hands, window, None, true)
    };
    // Редактор без описания: окно текста не отдаёт, а имя поля с фокусом и есть его текст.
    let bare = |shown: &str, want: &str, readable: bool| {
        let hands = FakeUiHands::new();
        hands.set_focused_element("", UiRole::Other);
        hands.set_focused_runtime_id(&[7]);
        let sheet = sheet_of(&hands);
        hands.set_focused_element(shown, UiRole::Other);
        if readable {
            hands.set_focused_value(shown);
        }
        hands.set_content(Content {
            items: vec![ContentItem {
                rect: UiRect {
                    left: 0,
                    top: 0,
                    right: 9,
                    bottom: 9,
                },
                kind: ContentKind::Shape,
                name: shown.into(),
                selected: false,
                focused: true,
            }],
            ..Content::default()
        });
        Check::Text(want.into()).holds(&hands, window, sheet.as_ref(), true)
    };
    let all = trials();
    assert_eq!(all.len(), 60);
    for t in &all {
        let right = t.spoilt.is_none();
        assert_eq!(told(&t.shown, &t.want, false), Some(right), "{t:?}");
        // Выделен верный кусок, а что на остальном листе, не видно: это не «вышло».
        assert_eq!(told(&t.want, &t.want, true), None);
        assert_eq!(bare(&t.shown, &t.want, true), Some(right), "{t:?}");
        assert_ne!(bare(&t.shown, &t.want, false), Some(true), "{t:?}");
    }
}
