//! Поведение исполнителя на поддельном столе и виртуальных часах.

use std::time::Duration;

use alfred_desktop::{BackgroundScript, Desktop, DesktopError, FakeDesktop, LaunchScript};
use alfred_domain::{
    ActionId, ActionKind, ActionOutcome, ActionRequest, AppId, Channel, FailReason, Origin, Proof,
    TurnId,
};
use alfred_exec::{
    CancelToken, Clock, ExecConfig, Executor, IntentLog, ManualClock, MemoryIntentLog,
};

fn app(name: &str) -> AppId {
    AppId::new(name).unwrap_or_else(|| unreachable!("имя в тесте каноническое"))
}

fn req(id: u64, a: &AppId) -> ActionRequest {
    ActionRequest {
        id: ActionId::new(id),
        turn: TurnId::new(1),
        kind: ActionKind::OpenApp { app: a.clone() },
        origin: Origin::Owner {
            channel: Channel::Text,
        },
    }
}

type Exec = Executor<FakeDesktop, ManualClock, MemoryIntentLog>;

fn exec(desktop: FakeDesktop) -> Exec {
    Executor::new(
        desktop,
        ManualClock::new(),
        MemoryIntentLog::new(),
        ExecConfig::default(),
    )
}

fn with_script(a: &AppId, script: LaunchScript) -> Exec {
    let d = FakeDesktop::new();
    d.install(a.clone(), script);
    exec(d)
}

#[test]
fn closed_app_is_launched_once_with_evidence() {
    let a = app("notepad");
    let ex = with_script(&a, LaunchScript::OpensWindowAfter { polls: 2 });
    let out = ex.execute(&req(1, &a), &CancelToken::new());
    match &out {
        ActionOutcome::Done { evidence } => assert_eq!(evidence.observed.app, a),
        other => unreachable!("ожидали Done, получили {other:?}"),
    }
    assert_eq!(ex.desktop().launches(&a), 1);
    assert_eq!(ex.log().outcome_of(ActionId::new(1)), Some(out));
    assert_eq!(ex.log().pending(), [] as [alfred_domain::ActionRequest; 0]);
}

#[test]
fn already_open_app_is_not_launched() {
    let a = app("notepad");
    let d = FakeDesktop::new();
    d.install(a.clone(), LaunchScript::OpensWindowAfter { polls: 0 });
    let w = d.add_window(a.clone());
    d.set_foreground(w);
    let ex = exec(d);
    let out = ex.execute(&req(1, &a), &CancelToken::new());
    assert!(matches!(out, ActionOutcome::AlreadyDone { .. }));
    assert_eq!(ex.desktop().launches(&a), 0);
}

/// «Открой Chrome», когда за другим окном стоят два его окна: показать последнее, а не спросить
/// «какое?», на что хозяину нечем ответить.
#[test]
fn an_open_program_behind_comes_to_the_front() {
    let a = app("notepad");
    let d = FakeDesktop::new();
    d.install(a.clone(), LaunchScript::OpensWindowAfter { polls: 0 });
    let recent = d.add_window(a.clone());
    d.add_window(a.clone());
    let other = d.add_window(app("excel"));
    d.set_foreground(other);
    let ex = exec(d);
    for id in [1, 2] {
        let out = ex.execute(&req(id, &a), &CancelToken::new());
        assert!(matches!(out, ActionOutcome::Done { .. }), "{out:?}");
        assert_eq!(ex.desktop().foreground(), Ok(Some(recent)));
        // Второй раз подряд: свежий успех не повод не показать окно.
        ex.desktop().set_foreground(other);
    }
    assert_eq!(ex.desktop().launches(&a), 0);
}

#[test]
fn a_program_that_may_not_come_forward_is_still_open() {
    let a = app("notepad");
    let d = FakeDesktop::new();
    d.add_window(a.clone());
    d.refuse_focus();
    let ex = exec(d);
    let out = ex.execute(&req(1, &a), &CancelToken::new());
    assert!(matches!(out, ActionOutcome::AlreadyDone { .. }), "{out:?}");
}

#[test]
fn repeat_within_dedupe_window_launches_once() {
    let a = app("notepad");
    let ex = with_script(&a, LaunchScript::OpensWindowAfter { polls: 0 });
    let c = CancelToken::new();
    assert!(matches!(
        ex.execute(&req(1, &a), &c),
        ActionOutcome::Done { .. }
    ));
    assert!(ex.execute(&req(2, &a), &c).is_success());
    assert_eq!(ex.desktop().launches(&a), 1);
}

#[test]
fn after_dedupe_window_existing_window_is_still_found() {
    let a = app("notepad");
    let ex = with_script(&a, LaunchScript::OpensWindowAfter { polls: 0 });
    let c = CancelToken::new();
    assert!(matches!(
        ex.execute(&req(1, &a), &c),
        ActionOutcome::Done { .. }
    ));
    ex.clock().advance(Duration::from_secs(60));
    assert!(ex.execute(&req(2, &a), &c).is_success());
    assert_eq!(ex.desktop().launches(&a), 1);
}

#[test]
fn cancel_before_start_touches_nothing() {
    let a = app("notepad");
    let ex = with_script(&a, LaunchScript::OpensWindowAfter { polls: 0 });
    let c = CancelToken::new();
    c.cancel();
    let out = ex.execute(&req(1, &a), &c);
    assert_eq!(
        out,
        ActionOutcome::Cancelled {
            before_start: true,
            observed: None
        }
    );
    assert_eq!(ex.desktop().total_launches(), 0);
    assert!(ex.log().is_empty());
}

/// Часы, которые подают отмену на первом же ожидании.
struct CancelOnSleep {
    inner: ManualClock,
    token: CancelToken,
}

impl Clock for CancelOnSleep {
    fn now(&self) -> Duration {
        self.inner.now()
    }
    fn sleep(&self, d: Duration) {
        self.token.cancel();
        self.inner.sleep(d);
    }
}

#[test]
fn cancel_during_wait_reports_after_start_and_stops() {
    let a = app("notepad");
    let d = FakeDesktop::new();
    d.install(a.clone(), LaunchScript::OpensWindowAfter { polls: 3 });
    let token = CancelToken::new();
    let clock = CancelOnSleep {
        inner: ManualClock::new(),
        token: token.clone(),
    };
    let ex = Executor::new(d, clock, MemoryIntentLog::new(), ExecConfig::default());
    let out = ex.execute(&req(1, &a), &token);
    assert_eq!(
        out,
        ActionOutcome::Cancelled {
            before_start: false,
            observed: None
        }
    );
    assert_eq!(ex.desktop().launches(&a), 1);
    // Дальше исполнитель ничего не запускает.
    let again = ex.execute(&req(2, &a), &token);
    assert!(matches!(
        again,
        ActionOutcome::Cancelled {
            before_start: true,
            ..
        }
    ));
    assert_eq!(ex.desktop().launches(&a), 1);
    assert_eq!(ex.log().pending(), [] as [alfred_domain::ActionRequest; 0]);
}

#[test]
fn wrong_program_is_wrong_target() {
    let a = app("notepad");
    let other = app("calc");
    let ex = with_script(&a, LaunchScript::OpensOther { app: other.clone() });
    let out = ex.execute(&req(1, &a), &CancelToken::new());
    let ActionOutcome::Failed(FailReason::WrongTarget { got, seen }) = out else {
        unreachable!("ожидали WrongTarget, получили {out:?}")
    };
    assert_eq!(got, other);
    assert!(seen.contains("файл fake.exe"), "{seen}");
}

/// 23.12: окно открылось, а программу по файлу узнать не вышло. Это «ещё не знаю», а не «другая
/// программа»: немного ждём имени и считаем окно открытым.
#[test]
fn a_nameless_window_of_our_own_process_is_the_program() {
    let a = app("wizard");
    let run = |title: Option<&str>| {
        let ex = with_script(
            &a,
            LaunchScript::OpensOther {
                app: app("unknown"),
            },
        );
        for handle in 1..10 {
            if let Some(title) = title {
                let window = alfred_domain::WindowRef { handle, pid: 0 };
                ex.desktop().set_title(window, title);
            }
        }
        let out = ex.execute(&req(1, &a), &CancelToken::new());
        (ex, out)
    };
    let (ex, out) = run(Some("Мастер"));
    assert!(matches!(out, ActionOutcome::Done { .. }), "{out:?}");
    assert!(ex.clock().now() < ExecConfig::default().window_timeout);
    // Второе «открой» сразу следом показывает то же окно, а не запускает копию.
    assert!(ex.execute(&req(2, &a), &CancelToken::new()).is_success());
    assert_eq!(ex.desktop().launches(&a), 1);
    // Окно без заголовка программой не считается, но и другой её не называем.
    let (_, out) = run(None);
    assert_eq!(out, ActionOutcome::Failed(FailReason::Timeout));
}

/// Вместо окна программа показала сообщение («Не найден файл»): ждём само окно, а не дождались,
/// говорим о сообщении. Окно, само построенное как диалог, это и есть программа.
#[test]
fn a_message_instead_of_the_window_is_not_the_program() {
    let a = app("notepad");
    let run = |alone: bool| {
        let ex = with_script(&a, LaunchScript::OpensWindowAfter { polls: 1 });
        for handle in 1..10 {
            let window = alfred_domain::WindowRef { handle, pid: 0 };
            if alone {
                ex.desktop().stand_alone(window);
            } else {
                ex.desktop().set_class(window, "#32770");
            }
        }
        let out = ex.execute(&req(1, &a), &CancelToken::new());
        let ActionOutcome::Done { evidence } = out else {
            unreachable!("{out:?}")
        };
        (evidence.proof, ex.clock().now())
    };
    let (proof, waited) = run(false);
    assert_eq!(proof, Proof::DialogOpened);
    assert!(waited >= Duration::from_secs(2));
    let (proof, waited) = run(true);
    assert_eq!(proof, Proof::Observed);
    assert!(waited < Duration::from_secs(1));
}

#[test]
fn nothing_appearing_times_out_after_the_limit() {
    let a = app("notepad");
    let ex = with_script(&a, LaunchScript::NothingAppears);
    let out = ex.execute(&req(1, &a), &CancelToken::new());
    assert_eq!(out, ActionOutcome::Failed(FailReason::Timeout));
    assert!(ex.clock().now() >= ExecConfig::default().window_timeout);
    assert_eq!(ex.desktop().launches(&a), 1);
}

#[test]
fn launch_failure_is_reported() {
    let a = app("notepad");
    let ex = with_script(&a, LaunchScript::Fails(DesktopError::LaunchFailed("отказ")));
    let out = ex.execute(&req(1, &a), &CancelToken::new());
    assert!(matches!(
        out,
        ActionOutcome::Failed(FailReason::LaunchFailed { .. })
    ));
    assert_eq!(ex.log().pending(), [] as [alfred_domain::ActionRequest; 0]);
}

#[test]
fn not_installed_is_reported() {
    let a = app("ghost");
    let ex = exec(FakeDesktop::new());
    let out = ex.execute(&req(1, &a), &CancelToken::new());
    assert_eq!(out, ActionOutcome::Failed(FailReason::NotInstalled));
}

#[test]
fn recover_finds_window_without_relaunch() {
    let a = app("notepad");
    let d = FakeDesktop::new();
    d.install(a.clone(), LaunchScript::OpensWindowAfter { polls: 0 });
    d.add_window(a.clone());
    let ex = exec(d);
    assert!(ex.log().begin(&req(7, &a)).is_ok());
    let done = ex.recover();
    assert_eq!(done.len(), 1);
    assert!(matches!(done[0].1, ActionOutcome::AlreadyDone { .. }));
    assert_eq!(ex.desktop().total_launches(), 0);
    assert_eq!(ex.log().pending(), [] as [alfred_domain::ActionRequest; 0]);
}

#[test]
fn recover_without_window_is_unknown_and_never_launches() {
    let a = app("notepad");
    let ex = with_script(&a, LaunchScript::OpensWindowAfter { polls: 0 });
    assert!(ex.log().begin(&req(7, &a)).is_ok());
    let done = ex.recover();
    assert_eq!(done.len(), 1);
    assert_eq!(done[0].1, ActionOutcome::Unknown);
    assert_eq!(ex.desktop().total_launches(), 0);
    assert_eq!(
        ex.recover(),
        [] as [(alfred_domain::ActionRequest, alfred_domain::ActionOutcome); 0]
    );
}

#[test]
fn a_live_slow_launch_is_not_reported_as_failed() {
    let a = app("notepad");
    let ex = with_script(&a, LaunchScript::NothingAppears);
    ex.desktop().keep_launch_alive();
    let out = ex.execute(&req(1, &a), &CancelToken::new());
    assert_eq!(out, ActionOutcome::Failed(FailReason::StillStarting));
    assert!(ex.clock().now() >= ExecConfig::default().launch_limit);
}

/// 24.12: слайды спрашивали, какой взять шаблон, текстовый редактор той же программы ждал ответа, а
/// Альфред 30 секунд ждал окна.
#[test]
fn a_question_of_the_running_program_ends_the_wait() {
    let (a, slides) = (app("notepad"), app("calculator"));
    let ex = with_script(&a, LaunchScript::NothingAppears);
    ex.desktop().keep_launch_alive();
    let old = ex.desktop().add_window(slides.clone());
    ex.desktop().pass_launches_to(old);
    // Вопроса нет: программа просто долго открывается.
    let out = ex.execute(&req(1, &a), &CancelToken::new());
    assert_eq!(out, ActionOutcome::Failed(FailReason::StillStarting));

    let question = ex.desktop().add_window(slides);
    ex.desktop().set_class(question, alfred_desktop::DIALOG);
    ex.desktop().set_foreground(question);
    ex.desktop().pass_launches_to(question);
    let start = ex.clock().now();
    let out = ex.execute(&req(2, &a), &CancelToken::new());
    let ActionOutcome::Failed(FailReason::LaunchFailed { detail }) = out else {
        unreachable!("{out:?}")
    };
    assert_eq!(detail, alfred_exec::ASKS_FIRST);
    assert!(ex.clock().now().saturating_sub(start) < Duration::from_secs(4));
}

/// Вопрос стоит позади документа хозяина. Он выходит вперёд, пока хозяин не печатает; не вышел,
/// значит, впереди чужое, и программа «ещё запускается».
#[test]
fn a_question_behind_the_owners_document_counts_only_once_it_is_in_front() {
    for (keys, refused, asked) in [
        (0, false, true),
        (1, false, true),
        (2, false, false),
        (0, true, false),
    ] {
        let (a, slides) = (app("notepad"), app("calculator"));
        let ex = with_script(&a, LaunchScript::NothingAppears);
        let d = ex.desktop();
        let (question, document) = (d.add_window(slides.clone()), d.add_window(slides));
        d.set_foreground(document);
        d.keep_launch_alive()
            .pass_launches_to(question)
            .make_question(question)
            .type_at_launch(keys);
        if refused {
            d.refuse_focus();
        }
        let out = ex.execute(&req(1, &a), &CancelToken::new());
        let detail = alfred_exec::ASKS_FIRST.to_owned();
        let (why, front) = if asked {
            (FailReason::LaunchFailed { detail }, question)
        } else {
            (FailReason::StillStarting, document)
        };
        assert_eq!(out, ActionOutcome::Failed(why), "{keys} {refused}");
        assert_eq!(
            ex.desktop().foreground(),
            Ok(Some(front)),
            "{keys} {refused}"
        );
    }
}

/// Программу из Магазина открывает посредник: он уже вышел, а окно приходит позже обычного срока.
#[test]
fn a_window_that_comes_after_its_launcher_is_still_waited_for() {
    let a = app("calculator");
    let cfg = ExecConfig::default();
    // Шаг ожидания смотрит на стол дважды: по программе и по запуску.
    let polls = 2 * u32::try_from(cfg.window_timeout.as_millis() / cfg.poll_every.as_millis())
        .unwrap_or(1000)
        + 40;
    let ex = with_script(&a, LaunchScript::OpensWindowAfter { polls });
    let out = ex.execute(&req(1, &a), &CancelToken::new());
    assert!(matches!(out, ActionOutcome::Done { .. }), "{out:?}");
    assert!(ex.clock().now() > cfg.window_timeout);
    assert_eq!(ex.desktop().launches(&a), 1);
}

/// 24.12 в журнале хозяина: сразу после «закрой» просьба «открой» ждала окна 15 секунд и пропала.
/// Запуск передал её программе, которая как раз закрывалась или не взяла её с первого раза.
#[test]
fn a_request_lost_by_the_running_program_is_sent_once_more() {
    let a = app("notepad");
    // Через сколько взглядов она закроется; никогда; всё равно не покажется.
    for (leaves, script, launches, shown) in [
        (Some(3), LaunchScript::OpensSecondTime, 2, true),
        (None, LaunchScript::OpensSecondTime, 2, true),
        (None, LaunchScript::NothingAppears, 2, false),
    ] {
        let ex = with_script(&a, script);
        let d = ex.desktop();
        d.add_background(a.clone(), BackgroundScript::Untouchable);
        if let Some(looks) = leaves {
            d.leave_after(a.clone(), looks);
        }
        let out = ex.execute(&req(1, &a), &CancelToken::new());
        assert_eq!(matches!(out, ActionOutcome::Done { .. }), shown, "{out:?}");
        assert_eq!(d.launches(&a), launches);
        assert!(ex.clock().now() < Duration::from_secs(11));
    }
    // Не работала или запуск ещё идёт: второго нет.
    let ex = with_script(&a, LaunchScript::OpensSecondTime);
    ex.execute(&req(1, &a), &CancelToken::new());
    assert_eq!(ex.desktop().launches(&a), 1);
    let ex = with_script(&a, LaunchScript::OpensSecondTime);
    let d = ex.desktop();
    d.add_background(a.clone(), BackgroundScript::Untouchable)
        .keep_launch_alive();
    ex.execute(&req(1, &a), &CancelToken::new());
    assert_eq!(d.launches(&a), 1);
}
