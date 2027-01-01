//! Руки внутри программ: нажать, напечатать, пройти по меню. Всё на поддельном столе.

#![allow(clippy::assert_is_empty)]

use std::sync::Arc;
use std::time::Duration;

use alfred_desktop::{
    ElementState, FakeDesktop, FakeUiHands, InputAt, UiElement, UiHands, UiRole, UiScript,
};
use alfred_domain::{
    ActionId, ActionKind, ActionOutcome, ActionRequest, AppId, Channel, FailReason, Origin, Proof,
    Target, TurnId, WindowRef,
};
use alfred_exec::{CancelToken, ExecConfig, Executor, IntentLog, ManualClock, MemoryIntentLog};

type Exec = Executor<FakeDesktop, ManualClock, MemoryIntentLog>;

fn app(n: &str) -> AppId {
    AppId::new(n).unwrap_or_else(|| unreachable!("имя в тесте верное"))
}

fn el(id: i32, name: &str, role: UiRole) -> UiElement {
    UiElement::new(vec![7, id].into_boxed_slice(), name, role, true)
}

fn req(id: u64, kind: ActionKind) -> ActionRequest {
    ActionRequest {
        id: ActionId::new(id),
        turn: TurnId::new(1),
        kind,
        origin: Origin::Owner {
            channel: Channel::Text,
        },
    }
}

fn press(name: &str) -> ActionKind {
    ActionKind::Press {
        app: None,
        target: Target::new(name),
    }
}

fn typed(text: &str) -> ActionKind {
    ActionKind::TypeText {
        text: Target::new(text),
    }
}

fn menu(path: &str) -> ActionKind {
    ActionKind::MenuSelect {
        app: None,
        path: Target::new(path),
    }
}

/// Стол с блокнотом впереди и руки, которые отдают тесту внутренности.
fn setup() -> (Exec, Arc<FakeUiHands>, WindowRef) {
    let d = FakeDesktop::new();
    let w = d.add_window(app("notepad"));
    d.set_foreground(w);
    let hands = Arc::new(FakeUiHands::new());
    let cfg = ExecConfig {
        // Фальшивое зависание спит настоящее время: срок держим коротким.
        press_deadline: Duration::from_millis(40),
        ..ExecConfig::default()
    };
    let ex = Executor::new(d, ManualClock::new(), MemoryIntentLog::new(), cfg).with_hands(Arc::<
        FakeUiHands,
    >::clone(
        &hands
    ));
    (ex, hands, w)
}

fn proof(o: &ActionOutcome) -> Option<Proof> {
    match o {
        ActionOutcome::Done { evidence } => Some(evidence.proof),
        _ => None,
    }
}

#[test]
fn press_invokes_the_one_matching_button() {
    let (ex, hands, w) = setup();
    hands.add(el(1, "&Сохранить", UiRole::Button), UiScript::Done);
    hands.add(el(2, "Отмена", UiRole::Button), UiScript::Done);
    let out = ex.execute(&req(1, press("сохранить")), &CancelToken::new());
    assert_eq!(proof(&out), Some(Proof::Invoked), "{out:?}");
    assert_eq!(hands.invoked(), vec![vec![7, 1].into_boxed_slice()]);
    if let ActionOutcome::Done { evidence } = &out {
        assert_eq!(evidence.window, w);
        assert_eq!(evidence.observed.app, app("notepad"));
    }
    // Намерение записано и закрыто итогом.
    assert_eq!(ex.log().len(), 1);
    assert_eq!(ex.log().outcome_of(ActionId::new(1)), Some(out));
}

#[test]
fn exact_name_beats_longer_names_and_several_is_ambiguous() {
    let (ex, hands, _) = setup();
    hands.add(el(1, "Сохранить", UiRole::Button), UiScript::Done);
    hands.add(el(2, "Сохранить как…", UiRole::Button), UiScript::Done);
    let out = ex.execute(&req(1, press("сохранить")), &CancelToken::new());
    assert_eq!(proof(&out), Some(Proof::Invoked));
    assert_eq!(hands.invoked(), vec![vec![7, 1].into_boxed_slice()]);

    let (ex, hands, _) = setup();
    hands.add(el(1, "Сохранить как", UiRole::Button), UiScript::Done);
    hands.add(el(2, "Сохранить всё", UiRole::Button), UiScript::Done);
    let out = ex.execute(&req(1, press("сохранить")), &CancelToken::new());
    assert_eq!(out, ActionOutcome::Ambiguous { candidates: 2 });
    assert!(hands.invoked().is_empty());
    assert!(ex.log().is_empty());
}

/// Ссылка с адресом, как её отдаёт браузер.
fn link(hands: &FakeUiHands, id: i32, name: &str, to: &str) {
    let value = Some(format!("https://site.example/{to}").into());
    let state = ElementState {
        value,
        ..ElementState::default()
    };
    hands.add(el(id, name, UiRole::Hyperlink), UiScript::Done);
    hands.set_state(&[7, id], state);
}

/// В статье о городе «Неккар» стоит несколько раз и ведёт в одно место, а «Подробнее» у каждой
/// новости своё: первое нажимается сразу, о втором спрашивают.
#[test]
fn links_to_one_address_are_one_link() {
    let (ex, hands, _) = setup();
    for id in 1..=3 {
        link(&hands, id, "Неккар", "neckar");
        link(&hands, 10 + id, "Подробнее", &format!("news/{id}"));
    }
    link(&hands, 4, "Неккарштайнах", "town");
    let more = ex.execute(&req(1, press("Подробнее")), &CancelToken::new());
    assert_eq!(more, ActionOutcome::Ambiguous { candidates: 3 });
    let river = ex.execute(&req(2, press("Неккар")), &CancelToken::new());
    assert_eq!(proof(&river), Some(Proof::Invoked), "{river:?}");
    assert_eq!(hands.invoked(), [vec![7, 1].into_boxed_slice()]);
}

/// Такие ссылки не ведут, а делают: одинаковые «Выйти» и «Отписаться» молча не выбираются.
#[test]
fn links_that_sign_out_or_unsubscribe_are_still_asked_about() {
    for (name, to) in [
        ("Выйти", "bye"),
        ("Отписаться", "mail?id=1"),
        ("Здесь", "account/sign-out"),
    ] {
        let (ex, hands, _) = setup();
        for id in 1..=3 {
            link(&hands, id, name, to);
        }
        let out = ex.execute(&req(1, press(name)), &CancelToken::new());
        assert_eq!(out, ActionOutcome::Ambiguous { candidates: 3 }, "{name}");
        assert!(hands.invoked().is_empty(), "{name}");
    }
}

/// Ссылка на раздел привела, куда вела: страница встала на её адрес. Осталась на месте: нажатие есть,
/// а доказательства нет. У программы, которая не браузер, адреса никто не ждёт.
#[test]
fn a_link_is_proved_by_the_page_it_leads_to() {
    for (exe, at, seen) in [
        ("chrome.exe", "city#history", Proof::StateRead),
        ("chrome.exe", "city", Proof::Invoked),
        ("notes.exe", "city#history", Proof::Invoked),
    ] {
        let (ex, hands, w) = setup();
        ex.desktop().set_exe(w, exe);
        link(&hands, 1, "История", "city#history");
        let mut page = el(2, "Город", UiRole::Document);
        page.rect = Some(alfred_desktop::UiRect {
            left: 0,
            top: 0,
            right: 800,
            bottom: 600,
        });
        hands.add(page, UiScript::Done);
        let value = Some(format!("https://site.example/{at}").into());
        let state = ElementState {
            value,
            ..ElementState::default()
        };
        hands.set_state(&[7, 2], state);
        let out = ex.execute(&req(1, press("История")), &CancelToken::new());
        assert_eq!(proof(&out), Some(seen), "{exe} {at}: {out:?}");
    }
}

#[test]
fn not_found_wrong_role_and_disabled() {
    let (ex, hands, _) = setup();
    hands.add(el(1, "Сохранить", UiRole::Edit), UiScript::Done);
    let out = ex.execute(&req(1, press("сохранить")), &CancelToken::new());
    assert_eq!(out, ActionOutcome::Failed(FailReason::NotFound));
    let out = ex.execute(&req(2, press("печать")), &CancelToken::new());
    assert_eq!(out, ActionOutcome::Failed(FailReason::NotFound));

    let (ex, hands, _) = setup();
    let mut grey = el(1, "Сохранить", UiRole::Button);
    grey.enabled = false;
    hands.add(grey, UiScript::Done);
    let out = ex.execute(&req(1, press("сохранить")), &CancelToken::new());
    assert!(matches!(
        out,
        ActionOutcome::Failed(FailReason::LaunchFailed { .. })
    ));
    assert!(hands.invoked().is_empty());
}

#[test]
fn press_dialog_and_hanging_program() {
    let (ex, hands, _) = setup();
    hands.add(
        el(1, "Сохранить", UiRole::Button),
        UiScript::OpensDialog { title_len: 12 },
    );
    hands.add(el(2, "Закрыть", UiRole::Button), UiScript::Blocks);
    let out = ex.execute(&req(1, press("сохранить")), &CancelToken::new());
    assert_eq!(proof(&out), Some(Proof::DialogOpened));
    // Программа повисла: ход не блокируется, итог Done со слабым доказательством.
    let out = ex.execute(&req(2, press("закрыть")), &CancelToken::new());
    assert_eq!(proof(&out), Some(Proof::Dispatched));
}

#[test]
fn press_without_window_hands_or_with_missing_app() {
    // Окна впереди нет.
    let d = FakeDesktop::new();
    let ex = Executor::new(
        d,
        ManualClock::new(),
        MemoryIntentLog::new(),
        ExecConfig::default(),
    )
    .with_hands(Arc::new(FakeUiHands::new()));
    let out = ex.execute(&req(1, press("ок")), &CancelToken::new());
    assert_eq!(out, ActionOutcome::Failed(FailReason::NotFound));
    // Названная программа не запущена.
    let named = ActionKind::Press {
        app: Some(app("telegram")),
        target: Target::new("ок"),
    };
    let out = ex.execute(&req(2, named), &CancelToken::new());
    assert_eq!(out, ActionOutcome::Failed(FailReason::NotRunning));
    // Рук нет совсем.
    let d = FakeDesktop::new();
    let w = d.add_window(app("notepad"));
    d.set_foreground(w);
    let ex = Executor::new(
        d,
        ManualClock::new(),
        MemoryIntentLog::new(),
        ExecConfig::default(),
    );
    let out = ex.execute(&req(3, press("ок")), &CancelToken::new());
    assert!(matches!(
        out,
        ActionOutcome::Failed(FailReason::LaunchFailed { .. })
    ));
}

#[test]
fn cancel_before_means_zero_effects() {
    let (ex, hands, _) = setup();
    hands.add(el(1, "Сохранить", UiRole::Button), UiScript::Done);
    hands.add(el(2, "Файл", UiRole::MenuItem), UiScript::Done);
    let cancel = CancelToken::new();
    cancel.cancel();
    for (i, kind) in [press("сохранить"), typed("привет"), menu("Файл")]
        .into_iter()
        .enumerate()
    {
        let out = ex.execute(&req(i as u64, kind), &cancel);
        assert_eq!(
            out,
            ActionOutcome::Cancelled {
                before_start: true,
                observed: None
            }
        );
    }
    assert!(hands.invoked().is_empty());
    assert!(ex.desktop().typed().is_empty());
    assert!(ex.log().is_empty());
}

#[test]
fn typing_is_proved_by_reading_the_field_back() {
    // Перевод строки программы отдают по-разному: старые поля `\r\n`, Блокнот и Word `\r`.
    for (text, value) in [
        ("Привет, мир", "Привет, мир! Это тест"),
        ("раз\nдва", "раз\r\nдва"),
        ("раз\nдва", "раз\rдва\r"),
    ] {
        let (ex, hands, _) = setup();
        hands.set_focused_value(value);
        let out = ex.execute(&req(1, typed(text)), &CancelToken::new());
        assert_eq!(proof(&out), Some(Proof::ValueRead), "{value:?}: {out:?}");
        assert_eq!(ex.desktop().typed(), vec![text.into()]);
    }
}

#[test]
fn typing_in_an_unreadable_field_is_only_typed() {
    let (ex, _hands, _) = setup();
    let out = ex.execute(&req(1, typed("привет")), &CancelToken::new());
    assert_eq!(proof(&out), Some(Proof::Typed));

    // Совсем без рук проверить нечем, но набрать можно.
    let d = FakeDesktop::new();
    let w = d.add_window(app("notepad"));
    d.set_foreground(w);
    let ex = Executor::new(
        d,
        ManualClock::new(),
        MemoryIntentLog::new(),
        ExecConfig::default(),
    );
    let out = ex.execute(&req(1, typed("привет")), &CancelToken::new());
    assert_eq!(proof(&out), Some(Proof::Typed));
}

/// Текст ушёл, а в поле его не видно: это не «вышло», но и не «не вышло».
#[test]
fn typing_that_never_appears_in_a_readable_field_is_unknown() {
    let (ex, hands, _) = setup();
    hands.set_focused_value("совсем другой текст");
    let out = ex.execute(&req(1, typed("привет")), &CancelToken::new());
    assert_eq!(out, ActionOutcome::Unknown);
}

/// 23.12: программа показала текст позже срока, мозг прислал `type` ещё раз, и в документе две
/// копии. Сразу следом тот же текст не набирается, а нарочный повтор набирается как раньше.
#[test]
fn unseen_text_is_typed_again_only_on_purpose() {
    let model = |id, kind| ActionRequest {
        origin: Origin::Model {
            foreign_seen: false,
        },
        ..req(id, kind)
    };
    let cancel = CancelToken::new();
    let show = ActionKind::FocusApp {
        app: app("notepad"),
    };
    let set = ActionKind::SetValue {
        app: None,
        spec: alfred_domain::ValueSpec {
            target: Target::new("Заголовок"),
            text: Target::new("раз"),
        }
        .into(),
    };
    // Что повторяется, что было между наборами, сколько текстов ушло в окно.
    let cases = [
        (typed("раз"), None, 1),
        (typed("раз"), Some(show), 1),
        (typed("раз"), Some(press("Далее")), 2),
        (typed("раз"), Some(typed("два")), 3),
        (set, None, 1),
    ];
    for (step, between, sent) in cases {
        let (ex, hands, _) = setup();
        hands.set_focused_value("");
        hands.add(el(1, "Далее", UiRole::Button), UiScript::Done);
        hands.add(el(2, "Заголовок", UiRole::Other), UiScript::Done);
        let first = ex.execute(&model(1, step.clone()), &cancel);
        assert_eq!(first, ActionOutcome::Unknown);
        let what = format!("{between:?}");
        if let Some(kind) = between {
            let _ = ex.execute(&model(2, kind), &cancel);
        }
        let again = ex.execute(&model(3, step), &cancel);
        assert_eq!(ex.desktop().typed().len(), sent, "{what}: {again:?}");
        // Слова самого хозяина и новый ход: повтор нужен.
        let before = ex.desktop().typed().len();
        let _ = ex.execute(&req(4, typed("раз")), &cancel);
        ex.turn_events(true);
        let _ = ex.execute(&model(5, typed("раз")), &cancel);
        assert_eq!(ex.desktop().typed().len(), before + 2, "{what}");
    }
}

#[test]
fn typing_needs_a_window_in_front_and_reports_refusal() {
    let ex = Executor::new(
        FakeDesktop::new(),
        ManualClock::new(),
        MemoryIntentLog::new(),
        ExecConfig::default(),
    );
    let out = ex.execute(&req(1, typed("привет")), &CancelToken::new());
    assert_eq!(out, ActionOutcome::Failed(FailReason::NotFound));
    assert!(ex.desktop().typed().is_empty());

    let (ex, _, _) = setup();
    ex.desktop().fail_typing();
    let out = ex.execute(&req(1, typed("привет")), &CancelToken::new());
    assert!(matches!(
        out,
        ActionOutcome::Failed(FailReason::LaunchFailed { .. })
    ));
}

#[test]
fn menu_walks_the_path_in_order() {
    let (ex, hands, _) = setup();
    hands.add(el(1, "&Файл", UiRole::MenuItem), UiScript::Done);
    hands.add(el(2, "Сохранить &как…", UiRole::MenuItem), UiScript::Done);
    hands.add(el(3, "Сохранить", UiRole::MenuItem), UiScript::Done);
    let out = ex.execute(&req(1, menu("Файл, Сохранить как")), &CancelToken::new());
    assert_eq!(proof(&out), Some(Proof::Invoked), "{out:?}");
    assert_eq!(
        hands.invoked(),
        vec![vec![7, 1].into_boxed_slice(), vec![7, 2].into_boxed_slice()]
    );
    let out = ex.execute(&req(2, menu("файл > сохранить")), &CancelToken::new());
    assert_eq!(proof(&out), Some(Proof::Invoked));
    assert_eq!(hands.invoked().last(), Some(&vec![7, 3].into_boxed_slice()));
}

#[test]
fn menu_stops_where_the_path_breaks() {
    let (ex, hands, _) = setup();
    hands.add(el(1, "Файл", UiRole::MenuItem), UiScript::Done);
    let out = ex.execute(&req(1, menu("Файл, Выход")), &CancelToken::new());
    assert_eq!(out, ActionOutcome::Failed(FailReason::NotFound));
    // Первый пункт нажат, второй не найден: одно нажатие, журнал закрыт итогом.
    assert_eq!(hands.invoked().len(), 1);
    assert_eq!(ex.log().outcome_of(ActionId::new(1)), Some(out));

    let (ex, hands, _) = setup();
    let out = ex.execute(&req(1, menu("Файл")), &CancelToken::new());
    assert_eq!(out, ActionOutcome::Failed(FailReason::NotFound));
    assert!(hands.invoked().is_empty());
    assert!(ex.log().is_empty());
}

#[test]
fn menu_with_hanging_middle_step_does_not_go_on() {
    let (ex, hands, _) = setup();
    hands.add(el(1, "Файл", UiRole::MenuItem), UiScript::Blocks);
    hands.add(el(2, "Выход", UiRole::MenuItem), UiScript::Done);
    let out = ex.execute(&req(1, menu("Файл, Выход")), &CancelToken::new());
    // Нажатие ушло, чем кончилось, не видно.
    assert_eq!(out, ActionOutcome::Unknown);
    assert_eq!(hands.invoked().len(), 1);
}

/// Кнопка посреди пути нажата, следующего шага нет: повтор всего пути нажал бы её второй раз.
#[test]
fn a_button_inside_a_path_is_pressed_once() {
    let (ex, hands, _) = setup();
    hands.add(el(1, "Далее", UiRole::Button), UiScript::Done);
    let out = ex.execute(&req(1, press("Далее > Установить")), &CancelToken::new());
    assert!(
        matches!(&out, ActionOutcome::Failed(FailReason::LaunchFailed { detail })
            if detail.starts_with("начал")),
        "{out:?}"
    );
    assert_eq!(hands.invoked().len(), 1);
}

#[test]
fn journal_never_sees_owner_text() {
    let (ex, hands, _) = setup();
    hands.add(el(1, "Секретная кнопка", UiRole::Button), UiScript::Done);
    let r = req(1, press("Секретная кнопка"));
    let out = ex.execute(&r, &CancelToken::new());
    assert!(out.is_success());
    for pending in [format!("{:?}", ex.log().pending()), format!("{out:?}")] {
        assert!(!pending.contains("Секретная"), "{pending}");
    }
}

#[test]
fn recover_never_repeats_hands_actions() {
    let (ex, hands, _) = setup();
    hands.add(el(1, "Сохранить", UiRole::Button), UiScript::Done);
    assert!(ex.log().begin(&req(1, press("сохранить"))).is_ok());
    assert!(ex.log().begin(&req(2, typed("привет"))).is_ok());
    let recovered = ex.recover();
    assert_eq!(recovered.len(), 2);
    assert!(recovered.iter().all(|(_, o)| *o == ActionOutcome::Unknown));
    assert!(hands.invoked().is_empty());
    assert!(ex.desktop().typed().is_empty());
}

#[test]
fn typing_is_refused_in_terminals_run_dialog_and_password_fields() {
    for exe in ["powershell.exe", "C:\\Windows\\System32\\CMD.EXE", "wt.exe"] {
        let (ex, _, w) = setup();
        ex.desktop().set_exe(w, exe);
        let out = ex.execute(&req(1, typed("dir\nrm x")), &CancelToken::new());
        assert!(
            matches!(out, ActionOutcome::Failed(FailReason::LaunchFailed { .. })),
            "{exe}: {out:?}"
        );
        assert!(ex.desktop().typed().is_empty(), "{exe}");
        assert!(ex.log().is_empty(), "{exe}: намерение не пишется");
    }
    // Диалог «Выполнить» узнаётся по классу окна, а не по словам (немецкая Windows: «Ausführen»),
    // но не обычное окно проводника.
    let (ex, _, w) = setup();
    ex.desktop().set_exe(w, "explorer.exe");
    ex.desktop().set_class(w, "#32770");
    ex.desktop().set_title(w, "Ausführen");
    let out = ex.execute(&req(1, typed("cmd")), &CancelToken::new());
    assert!(matches!(
        out,
        ActionOutcome::Failed(FailReason::LaunchFailed { .. })
    ));
    ex.desktop().set_class(w, "CabinetWClass");
    ex.desktop().set_title(w, "Загрузки");
    let out = ex.execute(&req(2, typed("файл")), &CancelToken::new());
    assert_eq!(proof(&out), Some(Proof::Typed), "{out:?}");

    // Терминал внутри редактора кода: программа обычная, а поле называет себя само.
    let (ex, hands, w) = setup();
    ex.desktop().set_exe(w, "Code.exe");
    hands.set_focused_element("Terminal 1, bash", UiRole::Edit);
    let by_brain = ActionRequest {
        origin: Origin::Model {
            foreign_seen: false,
        },
        ..req(1, typed("dir"))
    };
    for out in [
        ex.execute(&by_brain, &CancelToken::new()),
        ex.execute(&req(2, typed("dir\n")), &CancelToken::new()),
    ] {
        assert!(
            matches!(out, ActionOutcome::Failed(FailReason::LaunchFailed { .. })),
            "{out:?}"
        );
    }
    assert!(ex.desktop().typed().is_empty());

    // Поле пароля.
    let (ex, hands, _) = setup();
    hands.set_focused_password(true);
    let out = ex.execute(&req(1, typed("секрет")), &CancelToken::new());
    assert!(matches!(
        out,
        ActionOutcome::Failed(FailReason::LaunchFailed { .. })
    ));
    assert!(ex.desktop().typed().is_empty());
}

#[test]
fn multiline_text_still_types_into_documents() {
    let (ex, _, w) = setup();
    ex.desktop().set_exe(w, "notepad.exe");
    let out = ex.execute(
        &req(1, typed("строка раз\nстрока два")),
        &CancelToken::new(),
    );
    assert_eq!(proof(&out), Some(Proof::Typed), "{out:?}");
    assert_eq!(ex.desktop().typed(), vec!["строка раз\nстрока два".into()]);

    // В переписке, отдельной программой и на сайте, новая строка не отправляет первую (Shift+Enter).
    for exe in ["Telegram.exe", "AyuGram.exe", "chrome.exe"] {
        ex.desktop().set_exe(w, exe);
        let _ = ex.execute(&req(2, typed("привет\nкак дела")), &CancelToken::new());
        let last = ex.desktop().typed().pop().unwrap_or_default();
        assert_eq!(&*last, "привет⇧\nкак дела", "{exe}");
    }
    // В Проводнике отказ до первого знака.
    ex.desktop().set_exe(w, "explorer.exe");
    let _ = ex.execute(&req(3, typed("имя\nещё")), &CancelToken::new());
    assert_eq!(ex.desktop().typed().len(), 4);
}

#[test]
fn one_line_into_a_terminal_only_when_the_owner_said_it() {
    let (ex, _, w) = setup();
    ex.desktop().set_exe(w, "pwsh.exe");
    // Хозяин сам сказал, одна строка без Enter: можно.
    let out = ex.execute(&req(1, typed("git status")), &CancelToken::new());
    assert_eq!(proof(&out), Some(Proof::Typed), "{out:?}");
    // Перевод строки (Enter) в консоль нельзя никому.
    let out = ex.execute(&req(2, typed("git status\n")), &CancelToken::new());
    assert!(matches!(
        out,
        ActionOutcome::Failed(FailReason::LaunchFailed { .. })
    ));
    // Не от хозяина (чужой текст, модель после чужого текста): нельзя и одну строку.
    let mut foreign = req(3, typed("git status"));
    foreign.origin = Origin::Foreign;
    let out = ex.execute(&foreign, &CancelToken::new());
    assert!(!matches!(out, ActionOutcome::Done { .. }), "{out:?}");
    assert_eq!(ex.desktop().typed(), vec!["git status".into()]);
}

/// Часы, при которых диалог выходит вперёд не сразу после нажатия, а к сроку `at`.
struct LateDialog {
    clock: ManualClock,
    hands: Arc<FakeUiHands>,
    at: Option<Duration>,
}

impl alfred_exec::Clock for LateDialog {
    fn now(&self) -> Duration {
        self.clock.now()
    }

    fn sleep(&self, d: Duration) {
        self.clock.sleep(d);
        if self.at.is_some_and(|at| self.clock.now() >= at) {
            self.hands.set_focused_element("Имя файла", UiRole::Edit);
        }
    }
}

/// Кнопка с многоточием обещает окно: пока его нет, текст в документ не уходит.
#[test]
fn a_button_with_an_ellipsis_promises_a_window() {
    for (at, typed_times) in [(Some(1500), 1), (None, 0)] {
        let d = FakeDesktop::new();
        d.set_foreground(d.add_window(app("notepad")));
        let hands = Arc::new(FakeUiHands::new());
        hands.add(el(1, "Сохранить как…", UiRole::Button), UiScript::Done);
        hands.set_focused_element("Лист", UiRole::Document);
        let clock = LateDialog {
            clock: ManualClock::new(),
            hands: Arc::clone(&hands),
            at: at.map(Duration::from_millis),
        };
        let ui: Arc<dyn alfred_desktop::UiHands> = Arc::<FakeUiHands>::clone(&hands);
        let ex =
            Executor::new(d, clock, MemoryIntentLog::new(), ExecConfig::default()).with_hands(ui);
        let cancel = CancelToken::new();
        let _ = ex.execute(&req(1, press("сохранить как")), &cancel);
        let outcome = ex.execute(&req(2, typed("отчёт")), &cancel);
        if typed_times == 0 {
            // Мозг повторяет то же: документ всё там же.
            let _ = ex.execute(&req(3, typed("отчёт")), &cancel);
        }
        assert_eq!(
            ex.desktop().typed().len(),
            typed_times,
            "{at:?}: {outcome:?}"
        );
    }
}

/// «Сохранить как», потом имя: диалог ещё открывается, и текст, посланный сразу, лёг бы в
/// документ за ним. Занятое окно ждём дольше, а нажатие, которое в окне ничего не меняет, набор
/// не останавливает.
#[test]
fn typing_waits_for_what_the_press_opens() {
    let ms = Duration::from_millis;
    let find = || ActionKind::Key {
        key: alfred_domain::PlanKey::new("ctrl+f").unwrap_or_else(|| unreachable!()),
    };
    for (step, at, slow, least, most) in [
        (press("сохранить как"), Some(300), false, 300, 400),
        (press("сохранить как"), None, false, 500, 600),
        (press("сохранить как"), Some(900), true, 900, 1000),
        (press("сохранить как"), None, true, 2000, 2100),
        (find(), Some(300), false, 300, 400),
    ] {
        let d = FakeDesktop::new();
        let window = d.add_window(app("notepad"));
        d.set_foreground(window);
        let hands = Arc::new(FakeUiHands::new());
        hands.add(el(1, "Сохранить как", UiRole::Button), UiScript::Done);
        hands.set_focused_element("Лист", UiRole::Document);
        hands.allow_keys();
        let clock = LateDialog {
            clock: ManualClock::new(),
            hands: Arc::clone(&hands),
            at: at.map(ms),
        };
        let ui: Arc<dyn alfred_desktop::UiHands> = Arc::<FakeUiHands>::clone(&hands);
        let ex =
            Executor::new(d, clock, MemoryIntentLog::new(), ExecConfig::default()).with_hands(ui);
        let cancel = CancelToken::new();
        let _ = ex.execute(&req(1, step), &cancel);
        // Кнопка взяла ввод себе: это ещё не диалог.
        if at.is_none() {
            hands.set_focused_element("Сохранить как", UiRole::Button);
        }
        if slow {
            ex.desktop().set_responsiveness(window, 150, false);
        }
        let pressed = alfred_exec::Clock::now(ex.clock());
        let _ = ex.execute(&req(2, typed("отчёт")), &cancel);
        let waited = alfred_exec::Clock::now(ex.clock()).saturating_sub(pressed);
        assert!(
            (ms(least)..ms(most)).contains(&(waited + pressed)),
            "{at:?} {slow}: {waited:?} после {pressed:?}"
        );
        assert_eq!(ex.desktop().typed().len(), 1);
    }
}

/// Кнопка, нажатая через образец, забирает ввод себе: текст после неё идёт туда, где писали до
/// нажатия, а где его вернуть нельзя, не печатается вовсе.
#[test]
fn text_after_a_button_goes_where_it_was_written_before() {
    for (at, gives, asks, keys, typed_there) in [
        // Панель отдаёт ввод по просьбе, другая только по одному `Escape`.
        (InputAt::Bar, true, false, 0, true),
        (InputAt::Bar, false, false, 1, true),
        // Открытое меню сначала закрывается: буква выполнила бы его пункт.
        (InputAt::Menu, true, false, 1, true),
        // Посреди окна `Escape` закрыл бы само окно; на кнопке калькулятора печатают.
        (InputAt::Button, true, false, 0, true),
        (InputAt::Button, false, false, 0, true),
        // Вопрос программы: буква на его кнопке это ответ.
        (InputAt::Button, true, true, 0, false),
        (InputAt::Bar, true, true, 0, false),
    ] {
        let (ex, hands, _) = setup();
        hands.add(el(1, "Маркеры", UiRole::Button), UiScript::Done);
        hands.steals_input("Маркеры", at).allow_keys();
        if gives {
            hands.gives_input_back();
        }
        let cancel = CancelToken::new();
        assert!(ex.execute(&req(1, press("маркеры")), &cancel).is_success());
        if asks {
            hands.set_dialog_in_focus(&[("Сохранить?", UiRole::Text), ("Нет", UiRole::Button)]);
        }
        let out = ex.execute(&req(2, typed("молоко")), &cancel);
        let case = format!("{at:?} {gives} {asks}: {out:?}");
        assert_eq!(
            ex.desktop().typed().len(),
            usize::from(typed_there),
            "{case}"
        );
        assert_eq!(hands.sent_keys().len(), keys, "{case}");
        assert_eq!(out.is_success(), typed_there, "{case}");
        assert!(ex.input_story().is_some(), "{case}");
    }
}

/// `Enter` после кнопки панели нажал бы её ещё раз: сначала ввод возвращается в текст.
#[test]
fn a_key_after_a_bar_button_goes_to_the_text() {
    let (ex, hands, _) = setup();
    hands.add(el(1, "Жирный", UiRole::Button), UiScript::Done);
    hands
        .steals_input("Жирный", InputAt::Bar)
        .gives_input_back()
        .allow_keys();
    let cancel = CancelToken::new();
    assert!(ex.execute(&req(1, press("жирный")), &cancel).is_success());
    assert_eq!(hands.input_at(), Ok(InputAt::Bar));
    let enter = ActionKind::Key {
        key: alfred_domain::PlanKey::new("enter").unwrap_or_else(|| unreachable!()),
    };
    assert!(ex.execute(&req(2, enter), &cancel).is_success());
    assert_eq!(hands.input_at(), Ok(InputAt::Place));
    assert_eq!(hands.sent_keys(), vec!["enter".into()]);
}
