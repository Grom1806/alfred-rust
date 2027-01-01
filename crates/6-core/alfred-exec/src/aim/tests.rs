//! Окно дела: чужое окно не получает ни буквы, своё новое окно дело не рвёт.

#![allow(clippy::expect_used)]

use alfred_desktop::FakeDesktop;
use alfred_domain::{ActionId, ActionRequest, CancelToken, Channel, Origin, TurnId};

use super::*;
use crate::{ExecConfig, ManualClock, MemoryIntentLog};

type Ex<'a> = Executor<&'a FakeDesktop, ManualClock, MemoryIntentLog>;

fn app(name: &str) -> AppId {
    AppId::new(name).expect("каноническое имя")
}

fn owner(id: u64, kind: ActionKind) -> ActionRequest {
    ActionRequest {
        id: ActionId::new(id),
        turn: TurnId::new(1),
        kind,
        origin: Origin::Owner {
            channel: Channel::Text,
        },
    }
}

fn type_(ex: &Ex<'_>, id: u64) -> ActionOutcome {
    let kind = ActionKind::TypeText {
        text: alfred_domain::Target::new("привет"),
    };
    ex.execute(&owner(id, kind), &CancelToken::new())
}

fn started(d: &FakeDesktop) -> Ex<'_> {
    let ex = Executor::new(
        d,
        ManualClock::new(),
        MemoryIntentLog::new(),
        ExecConfig::default(),
    );
    ex.turn_events(true);
    ex
}

/// Хозяин посреди дела ушёл в другую программу: туда не идёт ничего, остаток дела отменён, и
/// следующий круг не принимает чужое окно за своё.
#[test]
fn nothing_is_typed_where_the_owner_went() {
    let d = FakeDesktop::new();
    let (ours, chat) = (d.add_window(app("word")), d.add_window(app("telegram")));
    d.set_foreground(ours);
    let ex = started(&d);
    assert!(type_(&ex, 1).is_success());
    d.set_foreground(chat);
    assert_eq!(type_(&ex, 2), refuse(MOVED));
    d.set_foreground(ours);
    assert_eq!(type_(&ex, 3), cancelled_before());
    ex.turn_events(false);
    assert!(ex.owner_took_over());

    ex.turn_events(true);
    assert!(type_(&ex, 4).is_success());
    assert!(!ex.owner_took_over());
    ex.turn_events(false);
    d.set_foreground(chat);
    ex.begin_round(false);
    assert_eq!(type_(&ex, 5), refuse(MOVED));
    assert_eq!(d.typed().len(), 2);
}

/// Свой шаг открыл окно: дело идёт в нём. Щелчок хозяина своим шагом не считается.
#[test]
fn the_window_our_step_opened_becomes_ours() {
    let d = FakeDesktop::new();
    let ours = d.add_window(app("word"));
    d.set_foreground(ours);
    let ex = started(&d);
    // Новый документ той же программы.
    d.set_foreground(d.add_sibling(ours, app("word")));
    assert!(type_(&ex, 1).is_success());
    // Файл открылся в другой программе.
    let open = owner(2, ActionKind::WebBack);
    ex.aim_after(&open, &ActionOutcome::Unknown, d.owner_hand());
    d.set_foreground(d.add_window(app("excel")));
    assert!(type_(&ex, 3).is_success());
    // То же, но хозяин щёлкнул сам.
    ex.aim_after(&open, &ActionOutcome::Unknown, d.owner_hand());
    d.owner_touches(0, 1);
    d.set_foreground(d.add_window(app("telegram")));
    assert_eq!(type_(&ex, 4), refuse(MOVED));
}

/// Хозяин печатает: дело останавливается. Мышь и отпущенный `Enter` его не трогают.
#[test]
fn the_owners_typing_stops_the_work() {
    let d = FakeDesktop::new();
    d.set_foreground(d.add_window(app("word")));
    let ex = started(&d);
    d.owner_touches(1, 3);
    assert!(type_(&ex, 1).is_success());
    d.owner_touches(1, 0);
    assert_eq!(type_(&ex, 2), refuse(TYPING));
    assert_eq!(type_(&ex, 3), cancelled_before());
}

/// Слежение не поднялось: печатать вслепую рядом с хозяином нельзя.
#[test]
fn without_the_watch_nothing_is_typed() {
    let d = FakeDesktop::new();
    d.set_foreground(d.add_window(app("word")));
    d.hide_hand();
    let ex = started(&d);
    assert_eq!(type_(&ex, 1), refuse(UNSEEN));
    assert_eq!(d.typed().len(), 0);
}

/// Долгий шаг открывал программу, а хозяин тем временем щёлкнул в другое окно: его экран мозгу не
/// показываем. Без щелчка окно программы ещё ждём.
#[test]
fn a_click_away_during_opening_ends_the_look() {
    for clicked in [0, 1] {
        let d = FakeDesktop::new();
        let (ours, chat) = (d.add_window(app("word")), d.add_window(app("telegram")));
        d.set_foreground(ours);
        let ex = started(&d);
        let open = ActionKind::OpenApp { app: app("word") };
        assert!(
            ex.execute(&owner(1, open), &CancelToken::new())
                .is_success()
        );
        d.owner_touches(0, clicked);
        d.set_foreground(chat);
        assert_eq!(ex.still_ours(), clicked == 0);
    }
}

/// 24.12: Альфред открыл программу, а хозяин до первого набора щёлкнул и открыл второе её окно:
/// текст в него не идёт. Окно, которое сменилось само (заставка, начальный экран), остаётся своим.
#[test]
fn the_owners_second_window_of_the_opened_program_gets_nothing() {
    for clicked in [0, 1] {
        let d = FakeDesktop::new();
        let (_ours, chat) = (d.add_window(app("word")), d.add_window(app("telegram")));
        d.set_foreground(chat);
        let ex = started(&d);
        let open = ActionKind::OpenApp { app: app("word") };
        assert!(
            ex.execute(&owner(1, open), &CancelToken::new())
                .is_success()
        );
        d.owner_touches(0, clicked);
        d.set_foreground(d.add_window(app("word")));
        let typed = type_(&ex, 2);
        assert_eq!(typed.is_success(), clicked == 0);
        assert_eq!(typed == refuse(MOVED), clicked == 1);
        assert_eq!(d.typed().len(), usize::from(clicked == 0));
    }
}

/// 23.12: программа открылась позади прежнего окна, и «на второй экран» досталось прежнему.
#[test]
fn a_window_command_after_opening_goes_to_the_opened_window() {
    let d = FakeDesktop::new();
    let (old, opened) = (d.add_window(app("word")), d.add_window(app("excel")));
    d.set_foreground(old);
    let ex = started(&d);
    let open = ActionKind::OpenApp { app: app("excel") };
    assert!(
        ex.execute(&owner(1, open), &CancelToken::new())
            .is_success()
    );
    d.set_foreground(old);
    let op = alfred_domain::FrontOp::Minimize;
    let out = ex.execute(
        &owner(2, ActionKind::FrontWindow { op }),
        &CancelToken::new(),
    );
    assert!(out.is_success(), "{out:?}");
    assert_eq!(d.observe(opened).map(|s| s.minimized), Ok(true));
    assert_eq!(d.observe(old).map(|s| s.minimized), Ok(false));
}

/// Программа запускается, окна ещё нет, впереди документ хозяина. Ни сразу, ни после
/// несделанного нажатия, ни в следующих кругах в него не попадает ни буквы; окно программы
/// вышло, и дело идёт в нём. Неустановленной программы не ждут.
#[test]
fn nothing_goes_to_the_owners_window_while_the_program_is_starting() {
    let starting = ActionOutcome::Failed(FailReason::StillStarting);
    let missing = ActionOutcome::Failed(FailReason::NotInstalled);
    let front = |ex: &Ex<'_>, id| {
        let target = alfred_domain::Target::new("Далее");
        let op = alfred_domain::FrontOp::Minimize;
        for kind in [
            ActionKind::Press { app: None, target },
            ActionKind::FrontWindow { op },
        ] {
            let out = ex.execute(&owner(id, kind), &CancelToken::new());
            assert!(!out.is_success(), "{out:?}");
        }
        assert!(!type_(ex, id + 1).is_success());
    };
    for came in [&starting, &missing] {
        let d = FakeDesktop::new();
        d.set_foreground(d.add_window(app("word")));
        let ex = started(&d);
        let open = owner(1, ActionKind::OpenApp { app: app("excel") });
        ex.aim_after(&open, came, d.owner_hand());
        front(&ex, 2);
        for id in [4, 6] {
            ex.end_round(true);
            ex.begin_round(false);
            front(&ex, id);
        }
        assert_eq!(d.typed().len(), 0);
        assert_eq!(ex.owner_took_over(), *came == missing);
        if *came == starting {
            d.set_foreground(d.add_window(app("excel")));
            assert!(type_(&ex, 8).is_success());
        }
        // Ход кончился, а дело продолжили: окно впереди всё ещё не той программы.
        let d = FakeDesktop::new();
        d.set_foreground(d.add_window(app("word")));
        let ex = started(&d);
        ex.aim_after(&open, came, d.owner_hand());
        ex.end_round(false);
        ex.begin_round(false);
        front(&ex, 9);
        assert_eq!(d.typed().len(), 0);
    }
}

/// 23.12: файл, сайт или настройки открывает сама Windows и отвечает раньше, чем появится окно.
/// «Открой файл отчёт и напечатай» не печатает в документ, который был впереди.
#[test]
fn nothing_goes_to_the_owners_window_before_the_opened_one_comes() {
    let text = |t: &str| alfred_domain::Target::new(t);
    let file = || ActionKind::OpenFile {
        query: text("отчёт.docx"),
        folder: false,
    };
    let site = || ActionKind::OpenSite {
        site: text("example.com"),
    };
    let page = || ActionKind::System {
        op: alfred_domain::SystemOp::RecycleBin,
    };
    // Что открыли, какое окно пришло и под каким заголовком, наше ли оно.
    for (kind, exe, title, ours) in [
        (file(), "winword.exe", "Отчет.docx - Word", true),
        (file(), "viewer.exe", "Просмотр", true),
        (file(), "telegram.exe", "Отчёт", false),
        (site(), "chrome.exe", "Example - Google Chrome", true),
        (site(), "winword.exe", "Письмо - Word", false),
        (page(), "explorer.exe", "Корзина", true),
    ] {
        for clicked in [0, 1] {
            let d = FakeDesktop::new();
            let mine = d.add_window(app("word"));
            d.set_title(mine, "Отчёт за март.docx - Word");
            d.set_foreground(mine);
            let ex = started(&d);
            ex.aim_before(&kind).expect("дело не остановлено");
            let open = owner(1, kind.clone());
            ex.aim_after(&open, &ActionOutcome::Unknown, d.owner_hand());
            let press = ActionKind::Press {
                app: None,
                target: text("Далее"),
            };
            let pressed = ex.execute(&owner(2, press), &CancelToken::new());
            assert!(!pressed.is_success());
            let early = type_(&ex, 3);
            assert_eq!(early, ActionOutcome::Failed(FailReason::StillStarting));
            ex.end_round(true);
            ex.begin_round(false);
            d.owner_touches(0, clicked);
            let new = d.add_window(app("excel"));
            d.set_exe(new, exe).set_title(new, title);
            d.set_foreground(new);
            let typed = type_(&ex, 4).is_success();
            assert_eq!(typed, ours && clicked == 0, "{title} {clicked}");
            assert_eq!(d.typed().len(), usize::from(typed));
        }
    }
    // Файл уже открыт и впереди; страница открылась в том же окне браузера.
    let d = FakeDesktop::new();
    let front = d.add_window(app("word"));
    d.set_foreground(front);
    let ex = started(&d);
    d.set_title(front, "C:\\Дела\\отчёт.docx - Word");
    ex.aim_before(&file()).expect("дело не остановлено");
    ex.aim_after(&owner(1, file()), &ActionOutcome::Unknown, d.owner_hand());
    assert!(type_(&ex, 2).is_success());
    d.set_exe(front, "chrome.exe").set_title(front, "Банк");
    ex.aim_before(&site()).expect("дело не остановлено");
    ex.aim_after(&owner(3, site()), &ActionOutcome::Unknown, d.owner_hand());
    assert!(!type_(&ex, 4).is_success());
    d.set_title(front, "Example");
    assert!(type_(&ex, 5).is_success());
}

/// Сайт, который открыл этот же заход, выходит вперёд не сразу: следующий экран ждёт его, иначе
/// мозг увидел бы прежнюю страницу, а впереди переписка и вовсе закрыла бы ему экран. Не вышел
/// вовсе: ждать бросаем, один раз на все вопросы. Что сайт открыт этим шагом, помнится и потом:
/// его вкладку уже видно, а страница в ней только приходит. Хозяин щёлкнул сам: не ждём.
#[test]
fn the_next_screen_waits_for_the_site_just_opened() {
    struct Slow<'a>(ManualClock, &'a FakeDesktop, WindowRef, u64);
    impl Clock for Slow<'_> {
        fn now(&self) -> Duration {
            self.0.now()
        }
        fn sleep(&self, d: Duration) {
            self.0.sleep(d);
            if self.now() >= Duration::from_millis(self.3) {
                self.1.set_title(self.2, "Example - Google Chrome");
                self.1.set_foreground(self.2);
            }
        }
    }
    let site = ActionKind::OpenSite {
        site: alfred_domain::Target::new("example.com"),
    };
    for (first, clicked, comes, waited) in [
        ("chrome", 0, 700, 700),
        ("telegram", 0, 700, 700),
        ("chrome", 0, 60_000, 3000),
        ("telegram", 1, 60_000, 0),
    ] {
        let d = FakeDesktop::new();
        let (chat, tab) = (d.add_window(app("telegram")), d.add_window(app("chrome")));
        d.set_exe(tab, "chrome.exe")
            .set_title(tab, "Мост - Google Chrome");
        d.set_foreground(if first == "chrome" { tab } else { chat });
        let clock = Slow(ManualClock::new(), &d, tab, comes);
        let ex = Executor::new(&d, clock, MemoryIntentLog::new(), ExecConfig::default());
        ex.begin_round(true);
        ex.aim_before(&site).expect("дело не остановлено");
        let open = owner(1, site.clone());
        ex.aim_after(&open, &ActionOutcome::Unknown, d.owner_hand());
        ex.end_round(true);
        d.owner_touches(0, clicked);
        assert_eq!(ex.still_ours(), clicked == 0, "{first} {clicked}");
        // По окну впереди сейчас решат, можно ли показать экран.
        let there = d.foreground() == Ok(Some(tab));
        assert_eq!(there, clicked == 0 && (comes < 3000 || first == "chrome"));
        let opened = (clicked == 0).then_some(Duration::ZERO);
        assert_eq!(ex.let_page_show(), opened, "{first} {clicked}");
        let took = ex.clock.now();
        let near = Duration::from_millis(waited)..Duration::from_millis(waited + 200);
        assert!(near.contains(&took), "{first} {clicked}: {took:?}");
    }
}

/// Шаг открывал сайт, круг кончился, и пока мозг думает, хозяин щёлкнул в переписку: щелчок
/// помнится до следующего круга, и текст дела туда не уходит. Без щелчка новое окно своё.
#[test]
fn a_click_between_rounds_is_not_forgotten() {
    for clicked in [0, 1] {
        let d = FakeDesktop::new();
        d.set_foreground(d.add_window(app("word")));
        let ex = started(&d);
        let open = owner(1, ActionKind::WebBack);
        ex.aim_after(&open, &ActionOutcome::Unknown, d.owner_hand());
        ex.end_round(true);
        d.owner_touches(0, clicked);
        d.set_foreground(d.add_window(app("telegram")));
        ex.begin_round(false);
        assert_eq!(type_(&ex, 2).is_success(), clicked == 0);
        ex.end_round(false);
        assert_eq!(ex.owner_took_over(), clicked == 1);
    }
}

/// В общей рамке Магазина процесс у всех один: новые «Параметры» посреди дела в Калькуляторе
/// чужие, а второе окно Калькулятора своё.
#[test]
fn the_store_frame_does_not_make_programs_one() {
    for (name, ours) in [("settings", false), ("calculator", true)] {
        let d = FakeDesktop::new();
        let calc = d.add_window(app("calculator"));
        d.set_foreground(calc);
        let ex = started(&d);
        let new = d.add_sibling(calc, app(name));
        d.set_exe(new, "applicationframehost.exe");
        d.set_foreground(new);
        assert_eq!(type_(&ex, 1).is_success(), ours);
    }
}

/// Нажатие закрыло окно, и впереди чужая программа. Окно, которое своя открыла позади, выходит
/// вперёд, и текст идёт в него. Нового окна нет: ждём две секунды, но один раз.
#[test]
fn a_window_opened_behind_after_a_press_comes_to_the_front() {
    for (comes, clicked) in [(true, 0), (true, 1), (false, 0)] {
        let d = FakeDesktop::new();
        d.keep_launch_alive();
        let (other, asks) = (d.add_window(app("paint")), d.add_window(app("dxdiag")));
        d.set_foreground(asks);
        let ex = started(&d);
        let target = alfred_domain::Target::new("Да");
        let press = owner(1, ActionKind::Press { app: None, target });
        assert_eq!(d.close(asks), Ok(()));
        d.set_foreground(other);
        ex.aim_after(&press, &ActionOutcome::Unknown, d.owner_hand());
        d.owner_touches(0, clicked);
        let new = comes.then(|| d.add_sibling(asks, app("dxdiag")));
        let raised = new.filter(|_| clicked == 0);
        // В своё новое окно текст идёт сразу, на чужое мозг сперва смотрит.
        let sure = raised.is_some();
        assert_eq!(type_(&ex, 2).is_success(), sure);
        assert_eq!(d.foreground(), Ok(Some(raised.unwrap_or(other))));
        let waited = if comes { 0 } else { 2000 };
        assert_eq!(ex.clock.now().as_millis(), waited);
        assert!(ex.still_ours());
        ex.aim.screen_taken();
        assert!(type_(&ex, 3).is_success());
        assert_eq!(ex.clock.now().as_millis(), waited);
    }
}

/// Нажатие закрыло окно, и открылась переписка хозяина, стоявшая за ним: туда не идёт ни буквы,
/// пока мозг не увидел экрана. Окно могло закрыться и позже, пока ждали занятую программу.
#[test]
fn nothing_is_typed_into_a_window_a_press_uncovered() {
    for (alive, late) in [(false, false), (false, true), (true, false), (true, true)] {
        let d = FakeDesktop::new();
        if alive {
            d.keep_launch_alive();
        }
        let (chat, asks) = (d.add_window(app("telegram")), d.add_window(app("launcher")));
        d.set_foreground(asks);
        let ex = started(&d);
        let target = alfred_domain::Target::new("Запустить");
        let press = owner(1, ActionKind::Press { app: None, target });
        ex.aim_after(&press, &ActionOutcome::Unknown, d.owner_hand());
        let text = alfred_domain::Target::new("привет");
        let text = ActionKind::TypeText { text };
        if late {
            assert!(ex.aim_before(&text).is_ok());
        }
        assert_eq!(d.close(asks), Ok(()));
        d.set_foreground(chat);
        assert_eq!(ex.may_write(&text), Err(refuse(TURNED)));
        assert_eq!(type_(&ex, 2), refuse(TURNED));
        assert_eq!(d.typed().len(), 0);
        ex.aim.screen_taken();
        assert!(type_(&ex, 3).is_success());
    }
}

/// Между проверкой и набором, после другого дела и при новом окне самой переписки: чужое окно впереди
/// остаётся чужим, пока мозг его не увидел.
#[test]
fn a_covered_chat_stays_foreign_until_it_is_seen() {
    for case in ["поздно", "нагрузка", "её окно"] {
        let d = FakeDesktop::new();
        d.keep_launch_alive();
        let (chat, asks) = (d.add_window(app("telegram")), d.add_window(app("launcher")));
        d.set_foreground(asks);
        let ex = started(&d);
        let target = alfred_domain::Target::new("Запустить");
        let press = owner(1, ActionKind::Press { app: None, target });
        let uncover = || {
            assert_eq!(d.close(asks), Ok(()));
            d.set_foreground(chat);
        };
        if case != "поздно" {
            uncover();
        }
        ex.aim_after(&press, &ActionOutcome::Unknown, d.owner_hand());
        let text = alfred_domain::Target::new("привет");
        let text = ActionKind::TypeText { text };
        match case {
            "поздно" => {
                assert!(ex.may_write(&text).is_ok());
                uncover();
                assert_eq!(ex.aimed(), Err(refuse(TURNED)));
            }
            "нагрузка" => {
                let op = alfred_domain::SystemOp::Load;
                let load = owner(2, ActionKind::System { op });
                ex.aim_after(&load, &ActionOutcome::Unknown, d.owner_hand());
            }
            _ => d.set_foreground(d.add_sibling(chat, app("telegram"))),
        }
        assert_eq!(type_(&ex, 3), refuse(TURNED), "{case}");
        assert_eq!(d.typed().len(), 0);
        ex.aim.screen_taken();
        assert!(type_(&ex, 4).is_success(), "{case}");
    }
}

/// Стол, где через 700 мс ожидания выходит окно открытого файла: Windows открывает его не сразу.
struct Late<'a> {
    clock: ManualClock,
    d: &'a FakeDesktop,
    /// Программа, которая показала файл, и её заголовок.
    shows: (&'static str, &'static str),
    came: std::sync::OnceLock<WindowRef>,
}

impl Clock for Late<'_> {
    fn now(&self) -> Duration {
        self.clock.now()
    }
    fn sleep(&self, d: Duration) {
        self.clock.sleep(d);
        if self.now() >= Duration::from_millis(700) && self.came.get().is_none() {
            let (name, title) = self.shows;
            let window = self.d.add_window(app(name));
            self.d
                .set_title(window, title)
                .set_exe(window, &format!("{name}.exe"));
            self.d.set_foreground(window);
            let _ = self.came.set(window);
        }
    }
}

/// Открыть «что купить» и сразу позвать программу строкой `call`: чем кончилось и куда лёг набор.
fn open_then(
    d: &FakeDesktop,
    shows: (&'static str, &'static str),
    call: ActionKind,
) -> (Duration, Option<u64>, Option<u64>) {
    let clock = Late {
        clock: ManualClock::new(),
        d,
        shows,
        came: std::sync::OnceLock::new(),
    };
    let ex = Executor::new(d, clock, MemoryIntentLog::new(), ExecConfig::default());
    ex.turn_events(true);
    let open = ActionKind::OpenFile {
        query: alfred_domain::Target::new("что купить"),
        folder: false,
    };
    ex.aim_before(&open).expect("дело не остановлено");
    ex.aim_after(&owner(1, open), &ActionOutcome::Unknown, d.owner_hand());
    let out = ex.execute(&owner(2, call), &CancelToken::new());
    assert!(out.is_success(), "{out:?}");
    let waited = ex.clock.now();
    let text = ActionKind::TypeText {
        text: alfred_domain::Target::new("молоко"),
    };
    let typed = ex.execute(&owner(3, text), &CancelToken::new());
    assert!(typed.is_success(), "{typed:?}");
    let file = ex.clock.came.get().map(|w| w.handle);
    let into = d.typed_after(0).first().and_then(|(w, _)| *w);
    (waited, file, into)
}

/// 25.12: «допиши в файл», мозг пишет `open_file` и сразу `focus notepad`. Окна файла ещё нет, а
/// Блокнот хозяина с его записями стоит: набор идёт в файл, а не в записи, и второй, пустой,
/// Блокнот не запускается.
#[test]
fn a_program_called_after_its_file_is_the_files_window() {
    let notepad = || app("notepad");
    let calls = || {
        let (open, focus) = (notepad(), notepad());
        [
            ActionKind::OpenApp { app: open },
            ActionKind::FocusApp { app: focus },
        ]
    };
    for (stands, call) in [true, false]
        .into_iter()
        .flat_map(|s| calls().map(|c| (s, c)))
    {
        let d = FakeDesktop::new();
        if stands {
            let notes = d.add_window(notepad());
            d.set_title(notes, "заметки.txt – Блокнот")
                .set_exe(notes, "notepad.exe");
        }
        d.set_foreground(d.add_window(app("word")));
        let case = format!("{stands} {call:?}");
        let shows = ("notepad", "что купить.txt – Блокнот");
        let (_, file, into) = open_then(&d, shows, call);
        assert!(file.is_some() && into == file, "{case}");
        assert_eq!(d.launches(&notepad()), 0, "{case}");
    }
}

/// Файл показала другая программа, и имени в заголовке нет: названную программу дольше не держат.
/// Переписка файлов не правит, её зовут сразу.
#[test]
fn another_program_called_after_a_file_does_not_wait_long() {
    for (name, most) in [("notepad", 1000), ("telegram", 0)] {
        let d = FakeDesktop::new();
        let called = d.add_window(app(name));
        d.set_title(called, "записи")
            .set_exe(called, &format!("{name}.exe"));
        d.set_foreground(d.add_window(app("word")));
        let call = ActionKind::FocusApp { app: app(name) };
        let (waited, _, into) = open_then(&d, ("photos", "Фотографии"), call);
        assert!(waited <= Duration::from_millis(most), "{name}: {waited:?}");
        assert_eq!(into, Some(called.handle), "{name}");
    }
}
