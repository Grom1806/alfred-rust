//! Охрана круга целиком: шаги без сдвига, повтор того же шага, честный итог без проверки.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use alfred_desktop::{
    Desktop as _, ElementState, FakeDesktop, FakeUiHands, LaunchScript, Patterns, ToggleState,
    UiElement, UiRect, UiRole, UiScript, WindowEyes, WindowFrame,
};
use alfred_domain::{AppId, Channel, Origin, ProtectionLevel, TurnEvent, WindowRef};
use alfred_exec::{
    CancelToken, Clock as _, ExecConfig, FakeFiles, FakeWeb, HandsError, ManualClock,
    MemoryIntentLog,
};
use alfred_turn::{
    FinalMode, LOST, Looked, PlanReply, Rounds, StepCheck, TurnConfig, TurnEngine, TurnInput,
};

type Engine = TurnEngine<FakeDesktop, ManualClock, MemoryIntentLog>;

const TASK: &str = "нажми Далее и Назад";

fn app() -> AppId {
    program("notepad")
}

fn program(slug: &str) -> AppId {
    AppId::new(slug).unwrap_or_else(|| unreachable!("имя в тесте верное"))
}

fn button(id: i32, name: &str) -> UiElement {
    UiElement::new(vec![9, id].into_boxed_slice(), name, UiRole::Button, true)
}

/// Проверяющий отвечает всегда одно и то же.
struct Fixed(Looked);

impl StepCheck for Fixed {
    fn check(&mut self, _: WindowRef, _: &str, _: &str, _: &CancelToken) -> Looked {
        self.0.clone()
    }
}

fn engine(check: Option<Looked>) -> (Engine, Arc<FakeUiHands>) {
    let d = FakeDesktop::new();
    d.install(app(), LaunchScript::OpensWindowAfter { polls: 1 });
    let w = d.add_window(app());
    d.set_foreground(w);
    d.set_title(w, "Без имени").set_exe(w, "notepad.exe");
    let hands = Arc::new(FakeUiHands::new());
    hands
        .add(button(1, "Далее"), UiScript::Done)
        .add(button(2, "Назад"), UiScript::Done);
    let cfg = TurnConfig {
        protection: ProtectionLevel::Free,
        final_mode: FinalMode::AllClauses,
        exec: ExecConfig {
            press_deadline: Duration::from_millis(30),
            ..ExecConfig::default()
        },
        ..TurnConfig::default()
    };
    let mut e = TurnEngine::new(d, ManualClock::new(), MemoryIntentLog::new(), cfg)
        .with_hands(Arc::<FakeUiHands>::clone(&hands));
    if let Some(answer) = check {
        e = e.with_check(Box::new(Fixed(answer)));
    }
    // Фраза хозяина становится заданием для проверок и защиты.
    e.handle(
        TurnInput {
            text: TASK,
            origin: Origin::Owner {
                channel: Channel::Text,
            },
        },
        &CancelToken::new(),
    );
    (e, hands)
}

/// Что мозг видит после захода.
fn screen_after(e: &mut Engine, wish: &str, rounds: &Rounds) -> String {
    e.screen_context_round(wish, rounds)
        .unwrap_or_else(|| unreachable!("окно наше"))
        .full
}

fn round(e: &mut Engine, rounds: &mut Rounds, lines: &str) -> PlanReply {
    e.run_round([lines], rounds, &CancelToken::new(), &mut |_| {})
}

/// Мозг ответил не по протоколу: один раз пишет план заново, потом хозяин слышит, что не вышло.
#[test]
fn an_unreadable_plan_is_written_again_and_then_admitted() {
    let (mut e, hands) = engine(None);
    let mut rounds = Rounds::default();
    e.screen_context_for(TASK);
    let first = round(&mut e, &mut rounds, "Сейчас сделаю бюджет в таблице\n");
    assert!(first.more && first.text.is_empty());
    let screen = e
        .screen_context_round(TASK, &rounds)
        .unwrap_or_else(|| unreachable!("окно наше"))
        .full;
    assert!(screen.contains("not a protocol line"), "{screen}");
    let second = round(&mut e, &mut rounds, "press Далее\n");
    assert_eq!((second.more, hands.invoked().len()), (false, 1));

    let mut rounds = Rounds::default();
    e.screen_context_for(TASK);
    assert!(round(&mut e, &mut rounds, "Сейчас сделаю\n").more);
    e.screen_context_round(TASK, &rounds);
    let last = round(&mut e, &mut rounds, "Сейчас сделаю\n");
    assert!(!last.more && last.text.contains("Не понял"), "{last:?}");
}

/// `Esc` меняет окно, и номер после него уже не годится. Пока дело движется, мозг получает свежий
/// экран столько раз, сколько нужно; без единого удавшегося шага второй раз не спрашивают.
#[test]
fn an_old_number_does_not_end_a_deed_that_moves() {
    let (mut e, hands) = engine(None);
    hands.allow_keys();
    let mut rounds = Rounds::default();
    e.screen_context_for(TASK);
    for _ in 0..3 {
        let reply = round(&mut e, &mut rounds, "key escape\npress #1\n");
        assert!(reply.more && !reply.text.contains("Экран"), "{reply:?}");
        assert!(screen_after(&mut e, TASK, &rounds).contains("name the button in words"));
    }
    assert_eq!(hands.invoked().len(), 0);
    let last = round(&mut e, &mut rounds, "press #99\n");
    assert!(
        !last.more && last.text.contains("Экран изменился"),
        "{last:?}"
    );
}

/// Та же команда в другой записи исполняется и дальше зовётся по протоколу. Слова хозяину, цитата
/// чужого текста и файл с похожим на адрес именем шагами не становятся, а в журнал от них идёт
/// только слово команды.
#[test]
fn another_notation_is_a_step_but_words_and_quotes_are_not() {
    let (mut e, hands) = engine(None);
    let mut rounds = Rounds::default();
    e.screen_context_for(TASK);
    let plan = "1. press Далее\n2. right click\n";
    let reply = round(&mut e, &mut rounds, plan);
    assert_eq!(hands.invoked().len(), 1);
    assert_eq!(reply.lines, ["press Далее".into()]);
    let screen = e.screen_context_round(TASK, &rounds).map(|s| s.full);
    let why = "right_click - not executed: a right click needs a name or a point";
    assert!(screen.is_some_and(|s| s.contains(why)));

    for (plan, words) in [
        ("Напиши мне, если нужно что-то ещё.", vec![None]),
        ("Введи пароль сам.", vec![None]),
        ("1. Открой Блокнот 2. Нажми Далее", vec![None]),
        ("1. Открой Блокнот\n2. Нажми Далее", vec![None, None]),
        ("> press Назад\n> type чужие слова", vec![None, None]),
        ("`press Назад`", vec![None]),
        ("open README.md", vec![Some("open")]),
        ("key hunter2", vec![Some("key")]),
    ] {
        let (mut e, hands) = engine(None);
        e.screen_context_for(TASK);
        let reply = round(&mut e, &mut Rounds::default(), plan);
        let tried = |e: &TurnEvent| matches!(e, TurnEvent::Intent { .. });
        assert!(!reply.events.iter().any(tried), "{plan}: {reply:?}");
        let done = hands.invoked().len() + e.executor().desktop().typed().len();
        assert_eq!(done, 0, "{plan}");
        let lost = reply.events.iter().filter_map(|e| match e {
            TurnEvent::NotUnderstood { word, .. } => Some(word.as_deref()),
            _ => None,
        });
        assert_eq!(lost.collect::<Vec<_>>(), words, "{plan}");
    }
}

/// Список под `say` это тот же ответ. Раньше звучала одна первая строка.
#[test]
fn a_list_under_say_is_the_same_answer() {
    let (mut e, _) = engine(None);
    e.screen_context_for("какие планеты самые большие");
    let plan = "say Самые большие:\n- Юпитер\n* Saturn\nЗа ними Уран.\nNow I am done.\ndone\n";
    let reply = round(&mut e, &mut Rounds::default(), plan);
    assert_eq!(reply.text, "Самые большие: Юпитер Saturn За ними Уран.");
}

/// Шаг посреди плана записан непонятно: он не пропадает молча за словами «сделал».
#[test]
fn a_lost_step_in_the_middle_goes_back_to_the_brain() {
    let (mut e, hands) = engine(None);
    let mut rounds = Rounds::default();
    e.screen_context_for(TASK);
    let plan = "Вот план:\npress Далее\npress Назад @ нет такой\ndone\n";
    let first = round(&mut e, &mut rounds, plan);
    assert!(first.more, "{first:?}");
    let screen = e
        .screen_context_round(TASK, &rounds)
        .unwrap_or_else(|| unreachable!("окно наше"))
        .full;
    assert!(screen.contains("press Назад @ нет такой - not"), "{screen}");
    assert!(screen.contains("do NOT write them again"), "{screen}");
    // Повторил то же: его спрашивают ещё раз, и только потом о пропаже слышит хозяин.
    assert!(round(&mut e, &mut rounds, plan).more);
    let last = round(&mut e, &mut rounds, plan);
    assert!(!last.more && last.text.contains("не сделал"), "{last:?}");
    // Слова мозга вокруг сделанного плана лишнего круга не стоят.
    let mut rounds = Rounds::default();
    e.screen_context_for(TASK);
    let chat = round(
        &mut e,
        &mut rounds,
        "Set the size first.\npress Назад\ndone\n",
    );
    assert!(!chat.more && !chat.text.contains("не сделал"), "{chat:?}");
    assert_ne!(hands.invoked().len(), 0);
}

/// 23.12: клавиши «по центру» в списке нет, и дело вставало. Мозг узнаёт, что сделать вместо неё,
/// и на каждую новую ошибку отвечает по разу, а одну и ту же не повторяет.
#[test]
fn a_refused_key_names_another_way() {
    let (mut e, hands) = engine(None);
    let mut rounds = Rounds::default();
    e.screen_context_for(TASK);
    for (plan, more) in [
        ("press Далее\nkey ctrl+w\n", true),
        ("key win+d\n", true),
        // Замены опять нет, и мозг спрашивают о ней последний раз.
        ("press Назад\nkey CTRL+W\n", true),
        ("done\n", false),
    ] {
        let reply = round(&mut e, &mut rounds, plan);
        assert_eq!(reply.more, more, "{plan}: {reply:?}");
        let screen = e
            .screen_context_round(TASK, &rounds)
            .unwrap_or_else(|| unreachable!("окно наше"))
            .full;
        assert!(screen.contains("press the button"), "{screen}");
    }
    assert_eq!(hands.invoked().len(), 2);
}

/// Отказ руки не конец дела: мозг читает причину и идёт другим путём. Кончает дело только запрет.
#[test]
fn a_hindered_hand_gives_the_deed_back_and_a_ban_ends_it() {
    for (why, goes_on) in [
        (HandsError::Failed("страница не открылась"), true),
        (HandsError::Refused("адрес отклонён защитой"), false),
    ] {
        let (e, hands) = engine(None);
        let mut e = e.with_web(Arc::new(FakeWeb::new().failing(why)));
        let mut rounds = Rounds::default();
        e.screen_context_for(TASK);
        let reply = round(&mut e, &mut rounds, "site habr.com\npress Далее\n");
        assert_eq!(reply.more, goes_on, "{why:?}: {reply:?}");
        // Остаток плана писался под удачу: до нового ответа мозга он не идёт.
        assert_eq!(hands.invoked().len(), usize::from(!goes_on), "{why:?}");
        let next = e.screen_context_round(TASK, &rounds).map(|s| s.full);
        assert!(!goes_on || next.is_some_and(|s| s.contains("страница не открылась")));
    }
}

/// 25.12: «сохрани это под именем …» настоящий Claude начинал с «Сохранить как» и терял по два круга.
/// Чего в окне нет, и чем это делают, он узнаёт с первого раза.
#[test]
fn a_missing_save_as_names_the_line_that_saves() {
    for (line, saves) in [
        ("press Сохранить как", true),
        ("menu Файл > Сохранить как @ notepad", true),
        ("cmd notepad save_as", true),
        ("press Размер", false),
    ] {
        let (mut e, _) = engine(None);
        let mut rounds = Rounds::default();
        e.screen_context_for(TASK);
        assert!(round(&mut e, &mut rounds, line).more, "{line}");
        let screen = screen_after(&mut e, TASK, &rounds);
        let told = screen
            .lines()
            .find(|l| l.starts_with(line))
            .unwrap_or_default();
        assert!(told.contains("- failed: "), "{line}: {told}");
        assert_eq!(told.contains("| [open]`"), saves, "{line}: {told}");
    }
}

/// 25.12: «сохрани это в папку под следующим номером»: ради номера настоящий Claude открыл папку, и
/// впереди встала она. «Это» осталось в окне, где хозяин просил.
#[test]
fn a_folder_opened_on_the_way_does_not_hide_what_he_calls_this() {
    let (e, hands) = engine(None);
    let files = Arc::new(FakeFiles::with_names(&[]));
    let mut e = e.with_files(Arc::<FakeFiles>::clone(&files));
    let note = e.executor().desktop().foreground().unwrap_or(None);
    let note = note.unwrap_or_else(|| unreachable!("блокнот впереди"));
    hands.set_field(e.executor().desktop().clone(), note, "хлеб\nмолоко");
    let (text, channel) = ("сохрани это в папку викторина", Channel::Text);
    let origin = Origin::Owner { channel };
    e.handle(TurnInput { text, origin }, &CancelToken::new());
    let mut rounds = Rounds::default();
    e.screen_context_for(text);
    let folder = e.executor().desktop().add_window(program("explorer"));
    assert!(round(&mut e, &mut rounds, "focus explorer\nlook\n").more);
    let front = e.executor().desktop().foreground();
    assert_eq!(front, Ok(Some(folder)));
    let saves = "write_file тур 3 > викторина | [open]\ndone\n";
    let reply = round(&mut e, &mut rounds, saves);
    let calls = files.calls();
    let wrote = calls.iter().any(|c| c.ends_with("хлеб\nмолоко"));
    assert!(!reply.more && wrote, "{reply:?} {calls:?}");
}

/// Форма уже ушла на сайт, а ответа о сохранении нет: второй раз её не отправляют.
#[test]
fn a_form_that_may_be_saved_is_not_sent_twice() {
    let (e, _) = engine(None);
    let why = HandsError::Refused("заполнил, но сайт не подтвердил сохранение");
    let web = Arc::new(FakeWeb::new().failing(why));
    let mut e = e.with_web(Arc::<FakeWeb>::clone(&web));
    let mut rounds = Rounds::default();
    let task = "заполни форму имя Иван и сохрани";
    let origin = Origin::Owner {
        channel: Channel::Text,
    };
    e.handle(TurnInput { text: task, origin }, &CancelToken::new());
    e.screen_context_for(task);
    let reply = round(&mut e, &mut rounds, "form | Имя=Иван | save\n");
    assert!(!reply.more, "{reply:?}");
    assert!(reply.text.contains("не подтвердил"), "{reply:?}");
    assert_eq!(web.calls().len(), 1);
}

/// Мозг узнаёт про каждую пропавшую строку, и причина у каждой своя.
#[test]
fn every_lost_line_has_its_own_reason() {
    let (mut e, _) = engine(None);
    let mut rounds = Rounds::default();
    e.screen_context_for(TASK);
    let plan =
        "key ctrl+w\nkey down 500\npress Назад @ нет такой\ntoggle Далее = maybe @ notepad\n";
    assert!(round(&mut e, &mut rounds, plan).more);
    let screen = e
        .screen_context_round(TASK, &rounds)
        .unwrap_or_else(|| unreachable!("окно наше"))
        .full;
    for (line, why) in [
        ("key ctrl+w", "only if the owner"),
        ("key down 500", "at most 20 presses"),
        ("press Назад @ нет такой", "the name after @"),
        ("toggle Далее = maybe @ notepad", "not a protocol line"),
    ] {
        let told = screen.lines().find(|l| l.starts_with(line));
        assert!(told.is_some_and(|l| l.contains(why)), "{line}: {screen}");
    }
}

/// `write_file пчёлы > загрузки |`: текста мозг не назвал, а просили сохранить открытое (25.12, две просьбы
/// из 161). Просили другое или строка не понята из-за другого: она возвращается ему, как раньше.
#[test]
fn saving_without_a_text_saves_what_is_open() {
    const SAVE: &str = "сохрани этот текст в загрузки под именем пчёлы";
    for (wish, line, saves) in [
        (SAVE, "write_file пчёлы > загрузки |", true),
        (SAVE, "write_file пчёлы > загрузки", true),
        (SAVE, "write_file | про пчёл", false),
        // Текст потерял мозг: открытое в «покупках» было бы не тем списком.
        (
            "сохрани список молоко и хлеб в файл покупки",
            "write_file покупки |\nмолоко\nхлеб",
            false,
        ),
        (
            "создай пустой файл пчёлы в загрузках",
            "write_file пчёлы > загрузки |",
            false,
        ),
    ] {
        let desk = FakeDesktop::new();
        let window = desk.add_window(app());
        desk.set_foreground(window);
        desk.set_title(window, "Без имени – Блокнот");
        let hands = Arc::new(FakeUiHands::new());
        hands.set_field(desk.clone(), window, "Пчёлы танцуют.");
        let files = Arc::new(FakeFiles::with_names(&[]));
        let mut e = TurnEngine::new(
            desk,
            ManualClock::new(),
            MemoryIntentLog::new(),
            TurnConfig::default(),
        )
        .with_hands(hands)
        .with_files(Arc::<FakeFiles>::clone(&files));
        let (text, origin) = (wish, Origin::OWNER_VOICE);
        e.handle(TurnInput { text, origin }, &CancelToken::new());
        e.screen_context_for(wish);
        let mut rounds = Rounds::default();
        let reply = round(&mut e, &mut rounds, &format!("{line}\n"));
        let wrote = files.calls().iter().any(|c| c.ends_with("Пчёлы танцуют."));
        assert_eq!(
            wrote,
            saves,
            "{wish}: {line}: {:?} {reply:?}",
            files.calls()
        );
        assert_eq!(files.calls().is_empty(), !saves, "{wish}: {line}");
    }
}

/// Пункт под обычным `type` не напечатан: мозг узнаёт об этом, но потерянным шагом это не
/// считается, потому что чаще это его слова о сделанном.
#[test]
fn chatter_under_typed_text_goes_back_but_owes_nothing() {
    let (mut e, _) = engine(None);
    let mut rounds = Rounds::default();
    e.screen_context_for(TASK);
    let chatter = "type Привет\n- Напечатал приветствие @ Блокнот\nsay Готово\ndone\n";
    let first = round(&mut e, &mut rounds, chatter);
    assert!(first.more && !first.text.contains("Готово"), "{first:?}");
    let screen = e
        .screen_context_round(TASK, &rounds)
        .unwrap_or_else(|| unreachable!("окно наше"))
        .full;
    let told = screen.lines().find(|l| l.starts_with("untyped"));
    assert!(
        told.is_some_and(|l| l.contains("not typed: items under `type`")),
        "{screen}"
    );
    let last = round(&mut e, &mut rounds, "say Готово\ndone\n");
    assert!(!last.more && last.text.contains("Готово"), "{last:?}");
    assert!(!last.text.contains("не сделал"), "{last:?}");
}

/// Отвечает заданным на взгляд в конце дела и запоминает, что ему показали; группы хороши.
struct Whole(Looked, Arc<Mutex<String>>);

impl StepCheck for Whole {
    fn check(&mut self, _: WindowRef, _: &str, _: &str, _: &CancelToken) -> Looked {
        Looked::Ok
    }

    fn check_task(&mut self, _: WindowRef, _: &str, steps: &str, _: &CancelToken) -> Looked {
        steps.clone_into(&mut self.1.lock().unwrap_or_else(PoisonError::into_inner));
        self.0.clone()
    }
}

/// 23.12: «по центру» пропало, а хозяин услышал «сделал». 24.12: дело сделано иначе, а хозяин
/// услышал «Не смог проверить». Замену видно на снимке, а не видно, мозг спрашивают один раз; «Готово»
/// ждёт ответа.
#[test]
fn a_lost_step_never_passes_for_a_done_one() {
    let gave_up = "say Готово\ndone\n";
    let other = "press Назад\nsay Готово\ndone\n";
    let prose = || Some(Looked::Fix("Список уже верный".into()));
    let fix = || Some(Looked::Fix("press Назад".into()));
    let lacks = || Some(Looked::Missing(String::new()));
    // Что ответил взгляд, что написал мозг, что услышал хозяин, идёт ли дело дальше и спросили ли мозг.
    for (looked, second, says, more, asked) in [
        // Проверять некому.
        (None, "done\n", "", true, true),
        (None, gave_up, "", true, true),
        (None, other, "", true, true),
        // На снимке всё есть: шаг был не нужен или его заменили.
        (Some(Looked::Ok), gave_up, "Готово", false, false),
        (Some(Looked::Ok), other, "Готово", false, false),
        // По снимку не понять, или проверяющий рассуждает вместо ответа.
        (Some(Looked::Blind), gave_up, "", true, true),
        (Some(Looked::Blind), other, "", true, true),
        (prose(), other, "", true, true),
        // Мозг сам говорит, что вышло не всё.
        (
            Some(Looked::Blind),
            "say Не вышло, нажмите сами.\ndone\n",
            "Не вышло",
            false,
            false,
        ),
        // Или спрашивает хозяина, что делать дальше.
        (
            None,
            "say Дальше перешёл. Кнопки в окне нет, посмотреть в меню?\ndone\n",
            "посмотреть в меню?",
            false,
            false,
        ),
        // И добавляет, какими словами ответить.
        (
            None,
            "say Дальше перешёл. А посмотреть в меню? Скажите: «посмотри в меню».\ndone\n",
            "посмотреть в меню?",
            false,
            false,
        ),
        // Проверка увидела ошибку или не нашла просимого: мозг исправляет.
        (fix(), "press Назад\nsay Готово\ndone\n", "", true, false),
        (lacks(), gave_up, "", true, false),
        (lacks(), other, "", true, false),
    ] {
        for lost in ["key ctrl+w\n", "key ctrl+w\nlook\n", "press По центру\n"] {
            let (mut e, _) = engine(None);
            let shown = Arc::new(Mutex::new(String::new()));
            if let Some(answer) = &looked {
                e = e.with_check(Box::new(Whole(answer.clone(), Arc::clone(&shown))));
            }
            let mut rounds = Rounds::default();
            e.screen_context_for(TASK);
            let first = round(&mut e, &mut rounds, &format!("press Далее\n{lost}"));
            assert!(first.more, "{lost}: {first:?}");
            let screen = e.screen_context_round(TASK, &rounds).map(|s| s.full);
            let line = lost.lines().next().unwrap_or_default();
            assert!(
                screen.is_some_and(|s| s.contains(&format!("{line} - "))),
                "{lost}"
            );
            let last = round(&mut e, &mut rounds, second);
            assert_eq!(last.more, more, "{lost} {second}: {last:?}");
            for part in [
                "Один шаг",
                "Не смог проверить",
                "Готово",
                "Не вышло",
                "посмотреть в меню?",
            ] {
                assert_eq!(last.text.contains(part), says == part, "{second}: {last:?}");
            }
            // Неполное дело способом не запоминается.
            let whole = ["", "Готово"].contains(&says);
            assert_eq!(last.ignored, u32::from(!whole), "{last:?}");
            if looked.is_some() {
                let shown = shown.lock().unwrap_or_else(PoisonError::into_inner).clone();
                assert!(shown.ends_with(&format!("{LOST}{line}")), "{lost}: {shown}");
            }
            let screen = e.screen_context_round(TASK, &rounds).map(|s| s.full);
            let named = screen.is_some_and(|s| s.contains(&format!("`{line}` did not run")));
            assert_eq!(named, asked, "{lost} {second}");
            if asked {
                let end = round(&mut e, &mut rounds, "done\n");
                assert!(!end.more && end.ignored == 0, "{end:?}");
                let ready = usize::from(second.contains("Готово"));
                assert_eq!(end.text.matches("Готово").count(), ready, "{end:?}");
                assert!(!end.text.contains("проверить"), "{end:?}");
            }
        }
    }
}

/// 25.12: о пропаже мозг прочитал и отвечает, чего в документе нет. Дело в просьбе одно, слова о нём, и
/// вопрос «точно ли это всё» стоил лишь круга. Дел два или мозг говорит, будто всё на месте: спросить надо.
#[test]
fn words_after_the_only_lost_deed_are_about_it() {
    const ONE: &str = "сделай картинку со скворечником поменьше";
    const TWO: &str = "сделай картинку поменьше и скажи, сколько в тексте слов";
    for (task, said, asks) in [
        (
            ONE,
            "Картинок тут нет, скворечник есть только в тексте.",
            false,
        ),
        (ONE, "Готово, картинка теперь меньше.", true),
        (ONE, "Картинка на месте.", true),
        (ONE, "Картинка уменьшена, других нет.", true),
        (TWO, "Картинок тут нет.", true),
    ] {
        let (mut e, _) = engine(None);
        let origin = Origin::Owner {
            channel: Channel::Text,
        };
        e.handle(TurnInput { text: task, origin }, &CancelToken::new());
        let mut rounds = Rounds::default();
        e.screen_context_for(task);
        assert!(round(&mut e, &mut rounds, "press Размер\n").more, "{said}");
        e.screen_context_round(task, &rounds);
        let last = round(&mut e, &mut rounds, &format!("say {said}\ndone\n"));
        assert_eq!(
            (last.more, last.text.is_empty()),
            (asks, asks),
            "{said}: {last:?}"
        );
    }
}

/// Спросить нельзя второй раз: пропало ещё что-то, и об этом слышит уже хозяин. Свои новые слова мозга
/// сменяют прежние.
#[test]
fn a_second_doubt_is_told_to_the_owner() {
    for (then, heard) in [
        ("done\n", "Один шаг не сделал"),
        ("say Не нашёл кнопку.\ndone\n", "Не нашёл кнопку."),
    ] {
        let (mut e, _) = engine(None);
        let mut rounds = Rounds::default();
        e.screen_context_for(TASK);
        for plan in [
            "press Далее\npress По центру\n",
            "press Назад\nsay Готово\ndone\n",
            "press Нет такой\n",
        ] {
            assert!(round(&mut e, &mut rounds, plan).more, "{plan}");
            e.screen_context_round(TASK, &rounds);
        }
        let last = round(&mut e, &mut rounds, then);
        assert!(!last.more && last.text.contains(heard), "{last:?}");
    }
}

/// Непроверенная похвала звучала после вопроса о деньгах и посреди дела, которое ещё идёт.
#[test]
fn a_question_is_heard_last_and_praise_waits_for_the_end() {
    const PRAISE: &str = "say Готово, заголовок теперь по центру.\n";
    let run = |lines: [&str; 2]| {
        let (mut e, hands) = engine(None);
        hands.add(button(3, "Оплатить"), UiScript::Done);
        let mut rounds = Rounds::default();
        e.screen_context_for(TASK);
        if !lines[0].is_empty() {
            assert!(round(&mut e, &mut rounds, lines[0]).more);
            e.screen_context_round(TASK, &rounds);
        }
        let last = round(&mut e, &mut rounds, lines[1]);
        assert!(
            hands
                .invoked()
                .iter()
                .all(|id| *id.last().unwrap_or(&0) != 3)
        );
        last
    };
    let lost = "press Далее\nkey ctrl+w\n";
    let pay = format!("{PRAISE}press Оплатить\n");
    // Шаг пропал в прошлом ответе мозга или в этом же.
    for lines in [[lost, pay.as_str()], ["", &format!("{lost}{pay}")]] {
        let asked = run(lines);
        assert!(asked.pending_consent.is_some(), "{asked:?}");
        let (before, question) = asked
            .text
            .split_once("Нажать «Оплатить»?")
            .unwrap_or_default();
        assert!(before.contains("Один шаг не сделал"), "{asked:?}");
        assert!(
            !question.is_empty() && !question.contains("Готово"),
            "{asked:?}"
        );
        assert_eq!(asked.ignored, 1);
    }
    let refused = run([lost, &format!("{PRAISE}delete_file C:\\отчёт.txt\n")]);
    assert!(
        refused.more && !refused.text.contains("Готово"),
        "{refused:?}"
    );
    let goes_on = run([lost, &format!("{PRAISE}press Нет такой\n")]);
    assert!(
        goes_on.more && !goes_on.text.contains("Готово"),
        "{goes_on:?}"
    );
}

/// 23.12: в незнакомой программе план молча обрывался на восьмом шаге, а хозяин слышал «сделал».
#[test]
fn a_long_plan_goes_on_from_the_cut_step() {
    let (mut e, hands) = engine(None);
    let mut rounds = Rounds::default();
    e.screen_context_for(TASK);
    let ten = format!("{}done\n", "press Далее\npress Назад\n".repeat(5));
    let first = round(&mut e, &mut rounds, &ten);
    assert!(first.more && first.ignored == 0, "{first:?}");
    assert_eq!(hands.invoked().len(), 8);
    let screen = e
        .screen_context_round(TASK, &rounds)
        .unwrap_or_else(|| unreachable!("окно наше"))
        .full;
    assert!(
        screen.contains("press Далее - not executed: too many"),
        "{screen}"
    );
    // Без кругов продолжать некому: об обрыве говорится вслух.
    let plan = e.run_plan([ten], false, &CancelToken::new());
    assert!(
        plan.ignored == 1 && plan.text.contains("до конца не дошёл"),
        "{plan:?}"
    );
}

/// Каждый шаг доказан, а просьба выполнена не вся: дело всё равно сверяется с просьбой.
#[test]
fn a_deed_of_several_steps_is_compared_with_the_request() {
    let (mut e, _) = engine(Some(Looked::Missing(String::new())));
    let mut rounds = Rounds::default();
    e.screen_context_for(TASK);
    let first = round(
        &mut e,
        &mut rounds,
        "window left\nwindow right\nwindow left\ndone\n",
    );
    assert!(first.more, "{first:?}");
    e.screen_context_round(TASK, &rounds);
    assert!(round(&mut e, &mut rounds, "window right\ndone\n").more);
    e.screen_context_round(TASK, &rounds);
    let last = round(&mut e, &mut rounds, "window left\ndone\n");
    assert!(!last.more && !last.text.is_empty(), "{last:?}");
}

/// 23.12: взгляд ответил рассуждением, а хозяин услышал о верном деле «не вышло».
#[test]
fn a_look_that_only_talks_is_not_a_failure() {
    let (mut e, _) = engine(Some(Looked::Fix("Список уже верный".into())));
    let mut rounds = Rounds::default();
    e.screen_context_for(TASK);
    let steps = "window left\nwindow right\nwindow left\ndone\n";
    assert!(round(&mut e, &mut rounds, steps).more);
    e.screen_context_round(TASK, &rounds);
    let last = round(&mut e, &mut rounds, "done\n");
    assert!(!last.more && last.text.ends_with("Готово."), "{last:?}");
}

/// Круги, где дело только повторяется, а экран тот же: на третьем шаг пропущен, другой шаг ещё
/// можно, а не помог и он, дело остановлено. Дважды подряд то же нажатие бывает нужным
/// («увеличить шрифт»).
#[test]
fn a_task_that_only_repeats_itself_is_stopped() {
    let (mut e, hands) = engine(None);
    let mut rounds = Rounds::default();
    e.screen_context_for(TASK);
    for _ in 0..2 {
        assert!(round(&mut e, &mut rounds, "press Далее\nlook\n").more);
        e.screen_context_round(TASK, &rounds);
    }
    assert_eq!(
        hands.invoked().len(),
        2,
        "два раза подряд нажатие разрешено"
    );
    // Третий раз то же: пропущено, но мозг получает ещё круг.
    assert!(round(&mut e, &mut rounds, "press Далее\nlook\n").more);
    assert_eq!(hands.invoked().len(), 2);
    let screen = e
        .screen_context_round(TASK, &rounds)
        .unwrap_or_else(|| unreachable!("окно наше"))
        .full;
    assert!(screen.contains("skipped: same step"), "{screen}");
    assert!(round(&mut e, &mut rounds, "press Печать\nlook\n").more);
    e.screen_context_round(TASK, &rounds);
    // Экран всё тот же: хозяину сказано, шаги не исполнялись.
    let last = round(&mut e, &mut rounds, "press Назад\nlook\n");
    assert!(
        !last.more && last.text.contains("Экран не меняется"),
        "{last:?}"
    );
    assert_eq!(hands.invoked().len(), 2);
}

/// 25.12, чужие голоса: «перечисли пункты в списке продуктов». Три поиска ничего не нашли, мозг это
/// сказал, а хозяин услышал «шаги ничего не дают»: ответ последнего круга не читали.
#[test]
fn a_stalled_task_still_hears_what_the_brain_did_not_find() {
    let (mut e, _) = engine(None);
    let mut rounds = Rounds::default();
    e.screen_context_for(TASK);
    let mut screen = String::new();
    for button in ["Один", "Два", "Три"] {
        assert!(round(&mut e, &mut rounds, &format!("press {button}\nlook\n")).more);
        let next = e.screen_context_round(TASK, &rounds);
        screen = next.unwrap_or_else(|| unreachable!("окно наше")).full;
    }
    assert!(screen.contains("This is your last reply"), "{screen}");
    let last = round(
        &mut e,
        &mut rounds,
        "say Списка не нашёл, где он лежит?\ndone\n",
    );
    assert_eq!(last.text, "Списка не нашёл, где он лежит?", "{last:?}");
    assert!(!last.more);
}

/// 23.12: поле показало текст позже срока, мозг услышал «не вышло» и набрал его ещё раз: в
/// документе две копии.
#[test]
fn text_sent_but_not_seen_is_not_typed_twice() {
    let typed = |e: &Engine| e.executor().desktop().typed().len();
    let (mut e, hands) = engine(None);
    hands.set_focused_value("");
    let mut rounds = Rounds::default();
    e.screen_context_for(TASK);
    let first = round(&mut e, &mut rounds, "type раз\n");
    assert!(first.more && first.text.is_empty(), "{first:?}");
    let screen = e
        .screen_context_round(TASK, &rounds)
        .unwrap_or_else(|| unreachable!("окно наше"))
        .full;
    // Поле всё ещё без текста: повтор не уходит, а мозг слышит почему.
    let again = round(&mut e, &mut rounds, "type раз\n");
    assert_eq!((again.more, typed(&e)), (true, 1), "{again:?}");
    assert!(screen.contains("do NOT type it again"), "{screen}");
    // Текст пришёл: это уже сделано, и остаток плана идёт дальше.
    hands.set_focused_value("раз");
    hands.add(button(3, "Отменить ввод"), UiScript::Done);
    let screen = e
        .screen_context_round(TASK, &rounds)
        .unwrap_or_else(|| unreachable!("окно наше"))
        .full;
    assert!(screen.contains("- not typed: this text"), "{screen}");
    let last = round(&mut e, &mut rounds, "type раз\ntype два\n");
    assert_eq!(typed(&e), 2, "{last:?}");
}

/// Новые шаги при том же тексте экрана (цвет, шрифт, рисунок) дело не останавливают, но мозг
/// узнаёт, что следа от них не видно: «done» значит только, что нажатие принято.
#[test]
fn new_steps_on_an_unchanged_screen_text_go_on() {
    let (mut e, hands) = engine(None);
    let mut rounds = Rounds::default();
    e.screen_context_for(TASK);
    let mut told = Vec::new();
    for step in ["Далее", "Назад", "Далее", "Назад"] {
        if told.len() == 3 {
            // Четвёртый шаг что-то включил.
            let on = ElementState {
                toggle: Some(ToggleState::On),
                ..ElementState::default()
            };
            hands.set_state(&[9, 2], on);
        }
        let r = round(&mut e, &mut rounds, &format!("press {step}\nlook\n"));
        assert!(r.more, "{r:?}");
        let next = e.screen_context_round(TASK, &rounds);
        told.push(next.is_some_and(|s| s.full.contains("same as before your last steps")));
    }
    assert_eq!(hands.invoked().len(), 4);
    assert_eq!(told, [true, true, true, false]);
}

/// Взгляд не смог разобрать окно: «сделал» без проверки не звучит. Сперва на окно смотрит сам мозг,
/// один раз за дело; сделал ещё шаг, которого никто не видел, тогда об этом слышит хозяин.
#[test]
fn an_unchecked_result_is_said_to_be_unchecked() {
    for (begin, hint) in [
        ("", "has heard"),
        ("press Далее\nlook\n", "hears your last"),
    ] {
        for (answer, unchecked) in [("done\n", false), ("press Далее\ndone\n", true)] {
            let (mut e, _) = engine(Some(Looked::Blind));
            let mut rounds = Rounds::default();
            e.screen_context_for(TASK);
            if !begin.is_empty() {
                assert!(round(&mut e, &mut rounds, begin).more);
                e.screen_context_round(TASK, &rounds);
            }
            let asked = round(&mut e, &mut rounds, "press Назад\nsay Открыл.\ndone\n");
            assert!(asked.more, "{asked:?}");
            let screen = e.screen_context_round(TASK, &rounds).map(|s| s.full);
            assert!(screen.is_some_and(|s| s.contains(hint)), "{begin}");
            let done = round(&mut e, &mut rounds, answer);
            let heard = format!("{} {}", asked.text, done.text);
            assert_eq!(heard.matches("Открыл.").count(), 1, "{heard}");
            assert_eq!(heard.contains("Не смог проверить"), unchecked, "{done:?}");
            assert!(!done.more, "{done:?}");
        }
    }
    // Взгляд ответил «ок»: приписки нет.
    let (mut e, _) = engine(Some(Looked::Ok));
    let done = round(&mut e, &mut Rounds::default(), "press Далее\ndone\n");
    assert!(!done.text.contains("Не смог проверить"), "{}", done.text);
    // Набранного в поле не видно, а мозг кончил дело: увидеть текст должен взгляд.
    for (look, unchecked) in [(Looked::Blind, true), (Looked::Ok, false)] {
        let (mut e, hands) = engine(Some(look));
        hands.set_focused_value("");
        let mut rounds = Rounds::default();
        assert!(round(&mut e, &mut rounds, "type раз\n").more);
        e.screen_context_round(TASK, &rounds);
        let done = round(&mut e, &mut rounds, "say Готово.\ndone\n");
        assert_eq!(done.more, unchecked, "{done:?}");
    }
}

/// Отправленное второй раз не отправляют: о нём мозг спрашивают, только видно ли, что оно прошло. Об
/// обычном шаге спрашивают прежнее, и рядом с вопросом нет «не сработало, зайди иначе».
#[test]
fn a_step_that_cannot_be_taken_back_is_only_looked_at() {
    const WISH: &str = "допиши письмо и отправь его";
    const WORDS: &str = "say Нажал кнопку.\n";
    let kinds = [("Отправить", true), ("Назад", false)];
    // Мозг увидел сам, промолчал или не взял вопроса.
    let answers = [Some("done\n"), Some(""), None];
    for ((name, sent), answer) in kinds.into_iter().flat_map(|k| answers.map(|a| (k, a))) {
        for words in [WORDS, ""] {
            let (mut e, hands) = engine(Some(Looked::Blind));
            hands.add(button(3, "Отправить"), UiScript::Done);
            let (text, origin) = (WISH, Origin::OWNER_VOICE);
            e.handle(TurnInput { text, origin }, &CancelToken::new());
            let mut rounds = Rounds::default();
            e.screen_context_for(WISH);
            assert!(round(&mut e, &mut rounds, "press Далее\nlook\n").more);
            e.screen_context_round(WISH, &rounds);
            let plan = format!("press {name}\n{words}done\n");
            let mut asked = round(&mut e, &mut rounds, &plan);
            assert!(asked.more && asked.text.is_empty(), "{asked:?}");
            let screen = screen_after(&mut e, WISH, &rounds);
            for (part, there) in [
                (&*format!("whether `press {name}` went through"), sent),
                ("do just that", !sent),
                ("take another way", false),
                // Итог мог сказать и код: второй раз его не просят.
                ("`say` only what he has not heard yet", words.is_empty()),
            ] {
                assert_eq!(screen.contains(part), there, "{part}: {screen}");
            }
            let heard = match answer {
                Some(answer) => round(&mut e, &mut rounds, answer).text,
                None => rounds.last_words(&mut asked).unwrap_or_default(),
            };
            let once = usize::from(!words.is_empty());
            assert_eq!(heard.matches("Нажал кнопку.").count(), once, "{heard}");
            // Без ответа мозга никто так и не видел, вышло ли оно.
            let unseen = answer != Some("done\n");
            assert_eq!(heard.contains("Не смог проверить"), unseen, "{heard}");
        }
    }
}

/// `tab new` гасил `tab close` из того же ответа, и пропажа сходила за сделанное. Заменяет только
/// строка, написанная уже после пропажи.
#[test]
fn a_line_of_the_same_answer_does_not_stand_for_a_lost_one() {
    let shut = "open калькулятор\n";
    let away = "focus калькулятор\n";
    let other = "open блокнот\n";
    let end = "say Готово\ndone\n";
    for (first, second, asked) in [
        // Обе запущены разом, одна не вышла.
        (format!("{shut}{other}"), end.to_owned(), true),
        // Ответ оборван на пропаже, остаток мозг пишет ещё раз.
        (format!("{away}{other}"), format!("{other}{end}"), true),
        // Программа открыта другим именем уже после пропажи.
        (shut.to_owned(), format!("{other}{end}"), false),
    ] {
        let (mut e, _) = engine(None);
        let mut rounds = Rounds::default();
        e.screen_context_for(TASK);
        let begun = round(&mut e, &mut rounds, &first);
        assert!(begun.more, "{first}: {begun:?}");
        e.screen_context_round(TASK, &rounds);
        let last = round(&mut e, &mut rounds, &second);
        assert_eq!(last.more, asked, "{first} {second}: {last:?}");
        assert_eq!(last.text.contains("Готово"), !asked, "{last:?}");
    }
}

/// Записывает, что показали проверяющему.
struct Shown(Arc<Mutex<Vec<String>>>);

impl StepCheck for Shown {
    fn check(&mut self, _: WindowRef, _: &str, step: &str, _: &CancelToken) -> Looked {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(step.to_owned());
        Looked::Ok
    }
}

/// Дело в два круга в конце сверяется с просьбой одним взглядом на все шаги, и слова ждут его. Если
/// после слов дело идёт дальше, на сделанное смотрят сразу, а слова звучат до следующего шага. На
/// «ОК» отдельно смотрят только перед следующим шагом: конец дела увидит итоговый взгляд, а
/// следующий круг сам мозг (23.12, Paint: два взгляда подряд, 3,5 секунды).
#[test]
fn a_task_of_several_rounds_is_checked_as_a_whole_at_the_end() {
    const BOTH: &str = "press Далее\npress Назад";
    for (second, order) in [
        ("press Назад\ndone\n", vec![BOTH, "Готово."]),
        ("press Назад\nsay Готово\ndone\n", vec![BOTH, "Готово"]),
        (
            "press Назад\nsay Вернулся.\nwait 1\nsay Готово\ndone\n",
            vec!["press Назад", "Вернулся.", "Готово", BOTH],
        ),
        (
            "press Назад\nsay Сохранить?\ndone\n",
            vec!["press Назад", "Сохранить?", BOTH],
        ),
        (
            "press ОК\nsay Готово\ndone\n",
            vec!["press Далее\npress ОК", "Готово"],
        ),
        (
            "press ОК\npress Назад\ndone\n",
            vec!["press ОК", "press Далее\npress ОК\npress Назад", "Готово."],
        ),
        ("press ОК\nlook\n", vec![]),
    ] {
        let (e, hands) = engine(None);
        hands.add(button(3, "ОК"), UiScript::Done);
        let shown = Arc::new(Mutex::new(Vec::new()));
        let mut e = e.with_check(Box::new(Shown(Arc::clone(&shown))));
        let log = |s: &str| {
            let mut all = shown.lock().unwrap_or_else(PoisonError::into_inner);
            all.push(s.to_owned());
        };
        let mut rounds = Rounds::default();
        e.screen_context_for(TASK);
        round(&mut e, &mut rounds, "press Далее\nlook\n");
        e.screen_context_round(TASK, &rounds);
        log("второй круг");
        e.run_round([second], &mut rounds, &CancelToken::new(), &mut |said| {
            if said != "Делаю." {
                log(said);
            }
        });
        let seen = shown.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let last = seen.rsplit(|s| s == "второй круг").next();
        assert_eq!(last.unwrap_or_default(), order, "{second}");
    }
}

/// Отказ защиты в последней строке без перевода строки возвращается мозгу: итоговый взгляд рано.
#[test]
fn a_refusal_in_an_unterminated_last_line_goes_back_without_a_final_look() {
    let (e, _) = engine(None);
    let shown = Arc::new(Mutex::new(Vec::new()));
    let mut e = e.with_check(Box::new(Shown(Arc::clone(&shown))));
    let mut rounds = Rounds::default();
    e.screen_context_for(TASK);
    round(&mut e, &mut rounds, "press Далее\nlook\n");
    e.screen_context_round(TASK, &rounds);
    // Адрес собран из слов с экрана, хозяин их не называл: строка не от него, без `\n` в конце.
    let r = round(&mut e, &mut rounds, "press Назад\nsite notepad.example/x7");
    assert!(r.more && r.text.is_empty(), "{}", r.text);
    let seen = shown.lock().unwrap_or_else(PoisonError::into_inner).clone();
    assert!(
        seen.iter().all(|s| s != "press Далее\npress Назад"),
        "итоговый взгляд после отказа: {seen:?}"
    );
}

/// Глаза, у которых снимок окна всегда готов.
struct Photo;

impl WindowEyes for Photo {
    fn picture(&self, _: &WindowFrame) -> Option<Vec<u8>> {
        Some(vec![7])
    }

    fn frame(&self, _: WindowRef) -> Option<WindowFrame> {
        Some(WindowFrame {
            rect: UiRect {
                left: 0,
                top: 0,
                right: 64,
                bottom: 64,
            },
            width: 64,
            bgrx: vec![255; 64 * 64 * 4],
        })
    }
}

/// 24.12: вслух звучало «Нажал. Напечатал, проверить не могу. Нажал.» по десять раз. Слышны начало
/// и итог; без проверяющего, который назовёт недоказанное, звучит каждый шаг.
#[test]
fn a_deed_is_heard_by_its_beginning_and_its_end() {
    const DEED: &str = "press Далее\npress Назад\npress Далее\n";
    let ok = || Some(Looked::Ok);
    for (check, plan, heard) in [
        (ok(), "done\n", "Делаю. Готово."),
        (ok(), "say Всё на месте.\ndone\n", "Делаю. Всё на месте."),
        (
            None,
            "done\n",
            "Нажал «Далее». Нажал «Назад». Нажал «Далее».",
        ),
    ] {
        let (mut e, _) = engine(check);
        let mut rounds = Rounds::default();
        e.screen_context_for(TASK);
        let r = round(&mut e, &mut rounds, &format!("{DEED}{plan}"));
        assert_eq!(r.text, heard, "{plan}: {r:?}");
    }
    // Шаг один, и мозг смолчал: шаг назван своими словами. Слова мозга заменяют их.
    for (plan, heard) in [
        ("press Далее\ndone\n", "Нажал «Далее»."),
        ("press Далее\nsay Открыл.\ndone\n", "Открыл."),
        ("press Далее\nlook\n", "Делаю."),
    ] {
        let (mut e, _) = engine(ok());
        e.screen_context_for(TASK);
        let r = round(&mut e, &mut Rounds::default(), plan);
        assert_eq!(r.text, heard, "{plan}: {r:?}");
    }
}

/// Шаги прошли, а просимого нет: дело дважды возвращается мозгу, потом об этом говорится.
struct NotAll;

impl StepCheck for NotAll {
    fn check(&mut self, _: WindowRef, _: &str, _: &str, _: &CancelToken) -> Looked {
        Looked::Ok
    }

    fn check_task(&mut self, _: WindowRef, _: &str, _: &str, _: &CancelToken) -> Looked {
        Looked::Missing("прямоугольник зелёный,\nа не синий".into())
    }
}

#[test]
fn an_unfinished_task_goes_back_to_the_brain_twice() {
    let (e, _) = engine(None);
    let mut e = e.with_check(Box::new(NotAll));
    let mut rounds = Rounds::default();
    e.screen_context_for(TASK);
    for step in ["press Далее\ndone\n", "press Назад\ndone\n"] {
        assert!(round(&mut e, &mut rounds, step).more, "{step}");
        let screen = e
            .screen_context_round(TASK, &rounds)
            .unwrap_or_else(|| unreachable!("окно наше"));
        // Мозг знает, чего не хватило, и сразу идёт к этому.
        let lacks = "«прямоугольник зелёный, а не синий»";
        assert!(screen.full.contains(lacks), "{}", screen.full);
        assert!(!screen.redacted.contains("зелёный"), "{}", screen.redacted);
    }
    let last = round(&mut e, &mut rounds, "press Далее\ndone\n");
    assert!(!last.more);
    assert!(last.text.contains("не всё"), "{}", last.text);
}

/// 24.12: взгляд увидел в полях не те числа, поправить одной строкой не смог, и дело стояло,
/// хотя мозг мог выбрать другой путь. Он видит, что вышло не то, и продолжает.
#[test]
fn a_wrong_result_goes_back_to_the_brain() {
    let (e, hands) = engine(Some(Looked::Fix("press Отправить".into())));
    let mut e = e.with_eyes(Arc::new(Photo));
    for (id, name) in (20..).zip(["Копировать", "Вставить", "Найти"]) {
        hands.add(button(id, name), UiScript::Done);
    }
    let mut rounds = Rounds::default();
    e.screen_context_for(TASK);
    let first = round(&mut e, &mut rounds, "press Далее\npress Назад\ndone\n");
    assert!(first.more && !first.text.contains("Не вышло"), "{first:?}");
    let screen = e
        .screen_context_round(TASK, &rounds)
        .unwrap_or_else(|| unreachable!("окно наше"));
    assert!(screen.full.contains("not right"), "{}", screen.full);
    // Кнопок в окне хватает, а снимок всё равно ушёл: просить его мозг тратил отдельный круг.
    assert!(screen.image.is_some());
    assert!(round(&mut e, &mut rounds, "press Далее\ndone\n").more);
    e.screen_context_round(TASK, &rounds);
    let last = round(&mut e, &mut rounds, "press Назад\ndone\n");
    assert!(!last.more && last.text.contains("Не вышло"), "{last:?}");
}

/// Настоящее дело в незнакомой программе: взгляд после каждого шага, двенадцать раз, и до конца.
#[test]
fn a_deed_of_twelve_looks_is_done_to_the_end() {
    let (mut e, hands) = engine(None);
    let mut rounds = Rounds::default();
    e.screen_context_for(TASK);
    for i in 0..12 {
        hands.add(button(10 + i, &format!("Лист {i}")), UiScript::Done);
        let r = round(&mut e, &mut rounds, &format!("press Лист {i}\nlook\n"));
        assert!(r.more, "{i}: {r:?}");
        e.screen_context_round(TASK, &rounds);
    }
    let last = round(&mut e, &mut rounds, "press Назад\ndone\n");
    assert!(!last.more && !last.text.contains("не дошёл"), "{last:?}");
    assert_eq!(hands.invoked().len(), 13);
}

/// Открыл, закрыл, открыл снова: мозг слышит, что вернулся туда же, а потом дело кончается.
/// Долгое ожидание программы кругом не считается.
#[test]
fn a_deed_that_walks_in_circles_is_warned_and_stopped() {
    let (mut e, _) = engine(None);
    let window = e.executor().desktop().foreground();
    let window = window.ok().flatten().unwrap_or(WindowRef::NONE);
    let mut rounds = Rounds::default();
    e.screen_context_for(TASK);
    let (mut warned, mut ended) = (false, None);
    for n in 0..10 {
        let (title, step) = [
            ("Окно", "press Далее\nlook\n"),
            ("Без имени", "press Назад\nlook\n"),
        ][n % 2];
        let r = round(&mut e, &mut rounds, step);
        if !r.more {
            ended = Some((n, r.text));
            break;
        }
        e.executor().desktop().set_title(window, title);
        let screen = e.screen_context_round(TASK, &rounds);
        warned |= screen.is_some_and(|s| s.full.contains("came back to it"));
    }
    let (n, text) = ended.unwrap_or_default();
    assert!(
        warned && (5..=7).contains(&n) && text.contains("по кругу"),
        "{warned} {n} {text}"
    );

    let mut rounds = Rounds::default();
    e.screen_context_for(TASK);
    for _ in 0..10 {
        assert!(round(&mut e, &mut rounds, "wait 5\nlook\n").more);
        e.screen_context_round(TASK, &rounds);
    }
}

/// Кнопка не переключатель, поле не пишется, окно сменилось: это не запрет, мозг берёт другой путь.
#[test]
fn a_step_that_the_control_cannot_do_goes_back_to_the_brain() {
    let (mut e, hands) = engine(None);
    let mut flat = button(3, "Плоская");
    flat.patterns = Patterns::INVOKE;
    hands.add(flat, UiScript::Done);
    let mut rounds = Rounds::default();
    e.screen_context_for(TASK);
    let first = round(
        &mut e,
        &mut rounds,
        "toggle Плоская = on\npress Назад\ndone\n",
    );
    assert!(first.more && first.text.is_empty(), "{first:?}");
    let screen = e
        .screen_context_round(TASK, &rounds)
        .unwrap_or_else(|| unreachable!("окно наше"))
        .full;
    assert!(screen.contains("не переключается"), "{screen}");
    assert!(
        !screen.contains("press Назад - done"),
        "остаток плана ждёт: {screen}"
    );
}

/// Программа не открылась (имя незнакомо): остаток плана писался для её окна, и чужое окно
/// впереди не двигается и не нажимается. Мозг слышит, что имя другое, и зовёт ещё раз.
#[test]
fn after_a_program_that_did_not_open_the_window_in_front_is_left_alone() {
    let (mut e, hands) = engine(None);
    let mut rounds = Rounds::default();
    e.screen_context_for(TASK);
    let r = round(
        &mut e,
        &mut rounds,
        "open Неведомая\nwindow other_screen\npress Далее\ncmd select_all\n",
    );
    assert!(r.more && r.text.is_empty(), "{r:?}");
    assert_eq!(hands.invoked().len(), 0);
    let screen = e
        .screen_context_round(TASK, &rounds)
        .unwrap_or_else(|| unreachable!("окно наше"))
        .full;
    assert!(
        screen.contains("no program is found by this name"),
        "{screen}"
    );
    // То же с шагами, где программа, папка или страница не названа: они взяли бы открытое.
    for line in [
        "draw таблица расходов",
        "read Поле",
        "click #1",
        "sort",
        "tab close",
    ] {
        let mut rounds = Rounds::default();
        let r = round(&mut e, &mut rounds, &format!("open Неведомая\n{line}\n"));
        assert!(r.lines.is_empty(), "{line}: {r:?}");
    }
    // Открылась другим именем: шаги снова разрешены.
    round(&mut e, &mut rounds, "open notepad\npress Далее\n");
    assert_eq!(hands.invoked().len(), 1);
}

/// Считает работу, которая легла в Office, и помнит куда.
#[derive(Default)]
struct Office(Mutex<Vec<String>>);

impl alfred_exec::DrawHands for Office {
    fn draw(
        &self,
        app: Option<&AppId>,
        _by_hand: bool,
        _topic: &str,
        _cancel: &dyn Fn() -> bool,
    ) -> Result<alfred_exec::Drew, alfred_exec::HandsError> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(app.map_or_else(String::new, ToString::to_string));
        Ok(alfred_exec::Drew::Made {
            place: "Word".into(),
            failed: 0,
        })
    }
}

/// 23.12: «открой Writer и сделай там список» мозг открыл Writer, а список положил в Word.
#[test]
fn work_does_not_move_to_a_program_the_owner_did_not_name() {
    let draw = "draw список дел @ word\ndone\n";
    for (task, plan, stays) in [
        ("открой блокнот и сделай список дел", "open notepad\n", true),
        // Программу открыл код или сам хозяин, мозг пишет сразу строку.
        ("сделай в блокноте список дел", "", true),
        // Word назван, или о программе впереди речи не было: лишнего круга нет.
        (
            "открой блокнот, а список дел сделай в ворде",
            "open notepad\n",
            false,
        ),
        ("сделай красивое письмо", "", false),
    ] {
        let office = Arc::new(Office::default());
        let (e, _) = engine(None);
        let mut e = e.with_draw(Arc::<Office>::clone(&office));
        let made = || {
            office
                .0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .len()
        };
        e.set_task(task);
        let mut rounds = Rounds::default();
        e.screen_context_for(task);
        let first = round(&mut e, &mut rounds, &format!("{plan}{draw}"));
        assert_eq!(
            (first.more, made()),
            (stays, usize::from(!stays)),
            "{task}: {first:?}"
        );
        if !stays {
            continue;
        }
        let screen = e
            .screen_context_round(task, &rounds)
            .unwrap_or_else(|| unreachable!("окно наше"))
            .full;
        assert!(
            screen.contains("the request is about notepad, not word"),
            "{screen}"
        );
        // Мозг настаивает: значит, другая программа и правда нужна.
        let last = round(&mut e, &mut rounds, draw);
        assert_eq!(made(), 1, "{task}");
        // Хозяин слышит, что вышло не там, где он просил.
        assert!(last.text.contains("Блокнот не вышло"), "{last:?}");
        // Следующая просьба о том же листе программу уже не называет.
        if !plan.is_empty() {
            e.set_task("замени второй пункт на позвонить маме");
            let next = round(&mut e, &mut Rounds::default(), draw);
            assert_eq!((next.more, made()), (true, 1), "{next:?}");
        }
    }
}

/// Хозяин назвал программу и дело в ней.
const NAMED: &str = "открой блокнот и сделай презентацию про осень";

impl Office {
    fn made(&self) -> usize {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).len()
    }
}

/// Программа открыта по его слову, остаток просьбы ждёт мозга.
fn named_program() -> (Engine, Arc<FakeUiHands>, Arc<Office>) {
    let office = Arc::new(Office::default());
    let (e, hands) = engine(None);
    let mut e = e.with_draw(Arc::<Office>::clone(&office));
    let said = e.handle(
        TurnInput {
            text: NAMED,
            origin: Origin::Owner {
                channel: Channel::Text,
            },
        },
        &CancelToken::new(),
    );
    assert_eq!(
        said.for_brain(NAMED),
        Some("сделай презентацию про осень"),
        "{said:?}"
    );
    (e, hands, office)
}

/// 24.12: числа уже стояли в названной таблице, а мозг, приняв цвет за чужой, сделал всё ещё раз в
/// Excel.
#[test]
fn work_begun_in_the_named_program_is_not_doubled_in_another() {
    let (mut e, hands, office) = named_program();
    let draw = "draw презентация про осень @ powerpoint\ndone\n";
    e.screen_context_for(NAMED);
    let mut rounds = Rounds::default();
    round(&mut e, &mut rounds, draw);
    screen_after(&mut e, NAMED, &rounds);
    round(&mut e, &mut rounds, "press Далее\n");
    assert_eq!(hands.invoked().len(), 1);
    screen_after(&mut e, NAMED, &rounds);
    let last = round(&mut e, &mut rounds, draw);
    assert_eq!((last.more, office.made()), (true, 0), "{last:?}");
    let screen = screen_after(&mut e, NAMED, &rounds);
    assert!(screen.contains("is already in notepad"), "{screen}");
}

/// 24.12: «открой Impress и сделай презентацию». Впереди был вопрос другого окна, мозг о программе не
/// знал и сделал слайд в `PowerPoint`.
#[test]
fn the_program_the_owner_opened_is_not_swapped_in_silence() {
    const WISH: &str = NAMED;
    let (mut e, hands, office) = named_program();
    let screen = e.screen_context_for(WISH).full;
    assert!(!screen.contains("focus notepad"), "{screen}");
    // Вперёд вышло окно с вопросом.
    let d = e.executor().desktop();
    let other = d.add_window(program("calculator"));
    d.set_title(other, "Выбор шаблона");
    d.set_foreground(other);
    let screen = e.screen_context_for(WISH).full;
    assert!(screen.contains("`focus notepad` first"), "{screen}");

    let draw = "draw презентация про осень @ powerpoint\ndone\n";
    let mut rounds = Rounds::default();
    let first = round(&mut e, &mut rounds, draw);
    assert_eq!((first.more, office.made()), (true, 0), "{first:?}");
    let screen = screen_after(&mut e, WISH, &rounds);
    assert!(
        screen.contains("the request is about notepad, not powerpoint"),
        "{screen}"
    );
    let last = round(&mut e, &mut rounds, draw);
    assert_eq!(office.made(), 1);
    assert!(last.text.contains("Блокнот не вышло"), "{last:?}");
    assert_eq!(hands.invoked().len(), 0);
}

/// Новую программу держит вопрос уже открытой. Мозг видит его и отвечает, а не ждёт «ещё
/// запускается».
#[test]
fn the_question_that_holds_a_launch_can_be_answered() {
    let (mut e, hands) = engine(None);
    let d = e.executor().desktop();
    d.install(program("calculator"), LaunchScript::NothingAppears);
    d.keep_launch_alive();
    let Ok(Some(question)) = d.foreground() else {
        unreachable!("окно впереди есть")
    };
    d.set_class(question, alfred_desktop::DIALOG);
    d.pass_launches_to(question);
    let mut rounds = Rounds::default();
    e.screen_context_for(TASK);
    let first = round(&mut e, &mut rounds, "open calculator\npress Далее\n");
    assert!(first.more && first.text.is_empty(), "{first:?}");
    assert_eq!(hands.invoked().len(), 0);
    let screen = screen_after(&mut e, TASK, &rounds);
    assert!(
        screen.contains("waits for an answer in the window in front"),
        "{screen}"
    );
    let next = round(&mut e, &mut rounds, "press Далее\n");
    assert_eq!(hands.invoked().len(), 1, "{next:?}");
}

/// Вопрос вперёд не вышел, впереди документ хозяина: ответ на вопрос туда не пишется.
#[test]
fn a_question_that_stays_behind_is_not_answered_in_the_owners_document() {
    let (mut e, _) = engine(None);
    let d = e.executor().desktop();
    d.install(program("calculator"), LaunchScript::NothingAppears);
    let question = d.add_window(program("wordpad"));
    d.keep_launch_alive()
        .pass_launches_to(question)
        .make_question(question)
        .refuse_focus();
    let mut rounds = Rounds::default();
    e.screen_context_for(TASK);
    round(&mut e, &mut rounds, "open calculator\nlook\n");
    e.screen_context_round(TASK, &rounds);
    let next = round(&mut e, &mut rounds, "type Пустой документ\n");
    let typed = e.executor().desktop().typed();
    assert!(typed.is_empty(), "{typed:?} {next:?}");
}

/// 23.12: «open snipping tool» не находилось в русской Windows, мозг звал наугад ещё раз, и дело
/// кончалось словами «не понял». Теперь он видит настоящие имена и выбирает из них.
#[test]
fn an_unknown_program_name_is_answered_with_the_installed_ones() {
    let (mut e, _) = engine(None);
    let named = |slug: &str, shown: &str| {
        let id = AppId::new(slug).unwrap_or_else(|| unreachable!("имя в тесте верное"));
        (id, shown.into(), vec![shown.into()], false)
    };
    e.extend_apps([
        named("snip", "Ножницы"),
        named("camera", "Камера"),
        named("kee", "KeePass 2"),
    ]);
    let mut rounds = Rounds::default();
    let screen = |e: &mut Engine, rounds: &Rounds| {
        e.screen_context_round(TASK, rounds)
            .unwrap_or_else(|| unreachable!("окно наше"))
            .full
    };
    e.screen_context_for(TASK);
    // Три промаха по имени прощаются: после каждого у мозга есть список.
    for wrong in [
        "open snipping tool\n",
        "press Создать @ screen snip\n",
        "focus screenshot tool\n",
    ] {
        let r = round(&mut e, &mut rounds, wrong);
        assert!(r.more && r.text.is_empty(), "{wrong}: {r:?}");
        let full = screen(&mut e, &rounds);
        assert!(full.contains("no program is found by this name"), "{full}");
        assert!(full.contains("Ножницы; Камера"), "{full}");
        // Хранилище паролей мозгу не называется.
        assert!(!full.contains("KeePass"), "{full}");
    }
    let last = round(&mut e, &mut rounds, "open snip & sketch\n");
    assert!(!last.more && !last.text.is_empty(), "{last:?}");
}

/// Помнит, когда проверяющего поднимали и отпускали.
struct Raised(Arc<Mutex<Vec<&'static str>>>, bool);

impl Raised {
    fn note(&self, what: &'static str) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(what);
    }
}

impl StepCheck for Raised {
    fn begin(&mut self, _: &str) {
        self.note("поднят");
        self.1 = false;
    }

    fn check(&mut self, _: WindowRef, _: &str, _: &str, _: &CancelToken) -> Looked {
        self.note("взгляд");
        self.1 = true;
        Looked::Ok
    }

    fn end(&mut self) {
        self.note("отпущен");
    }

    fn used(&self) -> bool {
        self.1
    }
}

/// Чистый проверяющий готов ещё до следующего круга, а после дела не остаётся. Перед `look` второй
/// взгляд нужен только словам, которые его ждут: сделанное ведущий мозг сейчас увидит сам.
#[test]
fn the_next_round_finds_a_fresh_checker_ready_and_the_last_leaves_none() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (e, _hands) = engine(None);
    let mut e = e.with_check(Box::new(Raised(Arc::clone(&seen), false)));
    let mut rounds = Rounds::default();
    e.screen_context_for(TASK);
    let first = round(&mut e, &mut rounds, "press Далее\nlook\n");
    assert!(first.more);
    let calls = || seen.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let begun = calls().iter().filter(|c| **c == "поднят").count();
    assert!(begun > 0 && begun == calls().len(), "{:?}", calls());
    e.screen_context_round(TASK, &rounds);
    let second = round(&mut e, &mut rounds, "press Назад\nsay Готово.\nlook\n");
    assert!(second.more);
    let start = calls();
    assert!(
        start.ends_with(&["взгляд", "отпущен", "поднят"]),
        "{start:?}"
    );
    // Второго круга не случилось: хозяин сказал «стоп» или мозг пропал.
    e.end_rounds();
    assert_eq!(calls(), [&start[..], &["отпущен"]].concat());
}

/// Шаг в названном окне в итоговый взгляд не входит: на «ОК» там смотрят до следующего круга.
#[test]
fn a_risky_step_that_the_final_look_would_miss_is_looked_at_before_the_next_round() {
    for (plan, looks) in [("press ОК\nlook\n", 0), ("press ОК @ notepad\nlook\n", 1)] {
        let (e, hands) = engine(None);
        hands.add(button(3, "ОК"), UiScript::Done);
        let shown = Arc::new(Mutex::new(Vec::new()));
        let mut e = e.with_check(Box::new(Shown(Arc::clone(&shown))));
        e.screen_context_for(TASK);
        assert!(round(&mut e, &mut Rounds::default(), plan).more, "{plan}");
        let shown = shown.lock().unwrap_or_else(PoisonError::into_inner);
        assert_eq!(shown.len(), looks, "{plan}: {shown:?}");
    }
}

/// После «ОК» впереди оказалось личное окно: мозг пойдёт дальше вслепую, и ошибку увидит только взгляд.
#[test]
fn a_risky_step_is_looked_at_before_a_blind_round() {
    let d: &'static FakeDesktop = Box::leak(Box::new(FakeDesktop::new()));
    let (w, chat) = (d.add_window(app()), d.add_window(program("telegram")));
    d.set_title(w, "Без имени").set_exe(w, "notepad.exe");
    d.set_title(chat, "Анна").set_exe(chat, "telegram.exe");
    d.set_foreground(w);
    let hands = Arc::new(FakeUiHands::new());
    hands.add(button(3, "ОК"), UiScript::Done);
    let cfg = TurnConfig {
        protection: ProtectionLevel::Free,
        ..TurnConfig::default()
    };
    let shown = Arc::new(Mutex::new(Vec::new()));
    let mut e = TurnEngine::new(d, ManualClock::new(), MemoryIntentLog::new(), cfg)
        .with_hands(hands)
        .with_check(Box::new(Shown(Arc::clone(&shown))));
    let task = TurnInput {
        text: TASK,
        origin: Origin::Owner {
            channel: Channel::Text,
        },
    };
    e.handle(task, &CancelToken::new());
    e.screen_context_for(TASK);
    let plan = ["press ОК\n", "look\n"].into_iter().inspect(|line| {
        if line.starts_with("look") {
            d.set_foreground(chat);
        }
    });
    let mut rounds = Rounds::default();
    let r = e.run_round(plan, &mut rounds, &CancelToken::new(), &mut |_| {});
    assert!(r.more, "{r:?}");
    let shown = shown.lock().unwrap_or_else(PoisonError::into_inner);
    assert_eq!(*shown, ["press ОК"]);
}

/// Диалог опоздал: ненайденную кнопку мозг ищет следующим кругом по новому окну и нажимает. После
/// последнего круга смотреть некому, и её ждут сразу.
#[test]
fn a_late_button_is_pressed_in_the_next_round_and_waited_for_in_the_last() {
    let (mut e, hands) = engine(None);
    let mut rounds = Rounds::default();
    let mut go = |e: &mut Engine, plan: &str| {
        e.screen_context_round(TASK, &rounds);
        let began = e.executor().clock().now();
        let r = round(e, &mut rounds, plan);
        let took = e.executor().clock().now().saturating_sub(began);
        (r, took)
    };
    let (missed, took) = go(&mut e, "press ОК\n");
    assert!(missed.more && took < Duration::from_millis(100), "{took:?}");
    hands.add(button(3, "ОК"), UiScript::Done);
    let (found, _) = go(&mut e, "press ОК\nlook\n");
    let pressed =
        |e: &TurnEvent| matches!(e, TurnEvent::Outcome { outcome, .. } if outcome.is_success());
    assert!(found.events.iter().any(pressed), "{found:?}");
    // Одно и то же на том же экране: следующий круг последний.
    for _ in 0..3 {
        assert!(go(&mut e, "look\n").0.more);
    }
    let (last, took) = go(&mut e, "press Нет такой\n");
    assert!(!last.more && took >= Duration::from_secs(1), "{took:?}");
}

/// Помнит окна и шаги, о которых его спросили заранее (`true`) и в конце дела.
struct Ahead(Arc<Mutex<Vec<(bool, String)>>>);

impl Ahead {
    fn note(&self, early: bool, window: WindowRef, steps: &str) {
        let about = format!("{window:?} {steps}");
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        all.push((early, about));
    }
}

impl StepCheck for Ahead {
    fn check(&mut self, _: WindowRef, _: &str, _: &str, _: &CancelToken) -> Looked {
        Looked::Ok
    }

    fn check_task(&mut self, w: WindowRef, _: &str, steps: &str, _: &CancelToken) -> Looked {
        self.note(false, w, steps);
        Looked::Ok
    }

    fn look_ahead(&mut self, w: WindowRef, _: &str, steps: &str) {
        self.note(true, w, steps);
    }
}

/// Ввёл просимое и смотрит, что вышло: чаще всего это конец дела, и взгляд на всё дело начинается,
/// пока мозг думает. Спрашивают ровно о том, о чём спросят в конце. После одних нажатий, неудачи
/// или пропавшей строки дело обычно идёт дальше, и заранее не смотрят.
#[test]
fn the_final_look_starts_while_the_brain_is_still_reading_the_screen() {
    let filled = "type раз\nlook\n";
    // Планы кругов и для каждого взгляда заранее: о том же ли спросили в конце.
    for (plans, early) in [
        (vec![filled], vec![true]),
        (vec![filled, "look\n"], vec![true, true]),
        (vec![filled, "press Далее\nlook\n"], vec![false]),
        (vec!["press Далее\nlook\n"], vec![]),
        (vec!["type раз\npress Нет такой\n"], vec![]),
        (vec!["type раз\nkey ctrl+w\nlook\n"], vec![]),
    ] {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let mut e = engine(None)
            .0
            .with_check(Box::new(Ahead(Arc::clone(&seen))));
        let mut rounds = Rounds::default();
        e.screen_context_for(TASK);
        for plan in &plans {
            assert!(round(&mut e, &mut rounds, plan).more, "{plan}");
            e.screen_context_round(TASK, &rounds);
        }
        let last = round(&mut e, &mut rounds, "say Готово\ndone\n");
        assert!(!last.more, "{last:?}");
        let seen = seen.lock().unwrap_or_else(PoisonError::into_inner);
        let (end, ahead) = seen.split_last().unwrap_or_else(|| unreachable!());
        assert!(!end.0 && ahead.iter().all(|a| a.0), "{plans:?}: {seen:?}");
        let same: Vec<bool> = ahead.iter().map(|a| a.1 == end.1).collect();
        assert_eq!(same, early, "{plans:?}: {seen:?}");
    }
}

/// Срок в `wait` мозг называет наугад: окно открылось и стоит, ждать больше нечего, и мозг об этом
/// знает. Просит подождать ещё или время назвал хозяин: идёт весь срок.
#[test]
fn a_wait_ends_with_the_window_unless_the_time_is_meant() {
    for (task, short) in [
        (TASK, true),
        ("открой блокнот и подожди три секунды", false),
    ] {
        let mut e = engine(None).0.with_eyes(Arc::new(Photo));
        let origin = Origin::Owner {
            channel: Channel::Text,
        };
        let cancel = CancelToken::new();
        e.handle(TurnInput { text: task, origin }, &cancel);
        let mut rounds = Rounds::default();
        e.screen_context_for(task);
        let mut waits = |lines: &str| {
            let from = e.executor().clock().now();
            assert!(round(&mut e, &mut rounds, lines).more);
            let took = e.executor().clock().now().saturating_sub(from);
            let screen = e.screen_context_round(task, &rounds);
            let said = screen.is_some_and(|s| s.full.contains("wait 3 - ended early"));
            (took < Duration::from_secs(3), said)
        };
        assert_eq!(
            waits("open notepad\nwait 3\nlook\n"),
            (short, short),
            "{task}"
        );
        assert_eq!(waits("wait 3\nlook\n"), (false, short), "{task}");
    }
}

/// Новую просьбу сделал выученный способ, экрана для мозга не было: «это» прошлой просьбы в файл не идёт.
#[test]
fn this_of_the_last_request_is_not_saved_by_the_next_one() {
    let (e, hands) = engine(None);
    let files = Arc::new(FakeFiles::with_names(&[]));
    let mut e = e.with_files(Arc::<FakeFiles>::clone(&files));
    let note = e.executor().desktop().foreground().unwrap_or(None);
    let note = note.unwrap_or_else(|| unreachable!("блокнот впереди"));
    hands.set_field(e.executor().desktop().clone(), note, "дневник");
    let (cancel, origin) = (
        CancelToken::new(),
        Origin::Owner {
            channel: Channel::Text,
        },
    );
    let text = "сохрани это в папку викторина";
    e.handle(TurnInput { text, origin }, &cancel);
    e.screen_context_for(text);
    let folder = e.executor().desktop().add_window(program("explorer"));
    e.executor().desktop().set_foreground(folder);
    e.handle(TurnInput { text, origin }, &cancel);
    let reply = e.run_plan(
        ["write_file тур 4 > викторина | [open]\ndone\n"],
        false,
        &cancel,
    );
    assert!(files.calls().is_empty(), "{reply:?} {:?}", files.calls());
}
