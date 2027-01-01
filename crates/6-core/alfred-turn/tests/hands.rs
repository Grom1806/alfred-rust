//! Руки внутри программ от фразы и от строки плана до ответа: защита, приватность, отмена.

#![allow(clippy::assert_is_empty)]

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use alfred_desktop::{
    Desktop as _, FakeDesktop, FakeUiHands, LaunchScript, UiElement, UiHands as _, UiRect, UiRole,
    UiScript, WindowEyes, WindowFrame,
};
use alfred_domain::WindowRef;
use alfred_domain::{
    ActionOutcome, AppId, Channel, DenyReason, FailReason, Origin, PolicyDecision, ProtectionLevel,
    TurnEvent,
};
use alfred_exec::{
    CancelToken, ExecConfig, Looker, ManualClock, MemoryIntentLog, Numbered, Pointed,
};
use alfred_turn::{
    FinalMode, MAX_ROUNDS, PartialKind, PlanReply, Rounds, TurnConfig, TurnEngine, TurnInput,
    TurnReply,
};

type Engine = TurnEngine<FakeDesktop, ManualClock, MemoryIntentLog>;

const OWNER: Origin = Origin::Owner {
    channel: Channel::Voice,
};

fn app(n: &str) -> AppId {
    AppId::new(n).unwrap_or_else(|| unreachable!("имя в тесте верное"))
}

fn el(id: i32, name: &str, role: UiRole) -> UiElement {
    UiElement::new(vec![9, id].into_boxed_slice(), name, role, true)
}

fn engine(level: ProtectionLevel) -> (Engine, Arc<FakeUiHands>) {
    let d = FakeDesktop::new();
    d.install(app("notepad"), LaunchScript::OpensWindowAfter { polls: 1 });
    let w = d.add_window(app("notepad"));
    d.set_foreground(w);
    let hands = Arc::new(FakeUiHands::new());
    hands
        .add(el(1, "Сохранить", UiRole::Button), UiScript::Done)
        .add(el(2, "Оплатить", UiRole::Button), UiScript::Done)
        .add(el(3, "Отправить", UiRole::Button), UiScript::Done)
        .add(el(4, "Закрыть", UiRole::Button), UiScript::Blocks)
        .add(el(5, "Файл", UiRole::MenuItem), UiScript::Done)
        .add(
            el(6, "Параметры", UiRole::Button),
            UiScript::OpensDialog { title_len: 5 },
        )
        .add(el(7, "Сохранить", UiRole::MenuItem), UiScript::Done);
    let cfg = TurnConfig {
        protection: level,
        final_mode: FinalMode::AllClauses,
        exec: ExecConfig {
            press_deadline: Duration::from_millis(30),
            ..ExecConfig::default()
        },
        ..TurnConfig::default()
    };
    let e = TurnEngine::new(d, ManualClock::new(), MemoryIntentLog::new(), cfg).with_hands(Arc::<
        FakeUiHands,
    >::clone(
        &hands,
    ));
    (e, hands)
}

fn say(e: &mut Engine, text: &str) -> TurnReply {
    e.handle(
        TurnInput {
            text,
            origin: OWNER,
        },
        &CancelToken::new(),
    )
}

fn outcome(events: &[TurnEvent]) -> Option<&ActionOutcome> {
    events.iter().find_map(|e| match e {
        TurnEvent::Outcome { outcome, .. } => Some(outcome),
        _ => None,
    })
}

fn decision(events: &[TurnEvent]) -> Option<&PolicyDecision> {
    events.iter().find_map(|e| match e {
        TurnEvent::Policy { decision, .. } => Some(decision),
        _ => None,
    })
}

#[test]
fn replies_per_outcome() {
    let (mut e, hands) = engine(ProtectionLevel::Free);
    // «Сохранить» есть и кнопкой, и пунктом меню: без уточнения не нажимаем ни одно.
    let r = say(&mut e, "нажми Сохранить");
    assert_eq!(r.text, "Нашёл несколько «Сохранить». Какую?");
    let r = say(&mut e, "нажми Параметры");
    assert_eq!(r.text, "Открылось окно.");
    let r = say(&mut e, "нажми Закрыть");
    assert_eq!(r.text, "Нажал, программа ещё думает.");
    let r = say(&mut e, "нажми Печать");
    assert_eq!(r.text, "Не вижу «Печать».");
    let r = say(&mut e, "нажми на кнопку Файл");
    assert_eq!(r.text, "Нажал «Файл».");
    assert_eq!(hands.invoked().len(), 3);
}

#[test]
fn type_and_menu_replies() {
    let (mut e, hands) = engine(ProtectionLevel::Normal);
    let r = say(&mut e, "напечатай привет мир");
    assert_eq!(r.text, "Напечатал, проверить не могу.");
    assert_eq!(e.executor().desktop().typed(), vec!["привет мир".into()]);
    let r = say(&mut e, "открой меню Файл");
    assert_eq!(r.text, "Готово.");
    assert_eq!(hands.invoked().len(), 1);
    let r = say(&mut e, "открой меню Правка");
    assert_eq!(r.text, "Не вижу такого пункта меню.");
}

#[test]
fn write_to_a_person_still_goes_to_the_brain() {
    let (mut e, _) = engine(ProtectionLevel::Free);
    let r = say(&mut e, "напиши маме привет");
    assert!(r.needs_brain && r.text.is_empty());
    assert!(e.executor().desktop().typed().is_empty());
}

#[test]
fn policy_matrix_by_level() {
    use PolicyDecision::{Allow, Ask};
    // (фраза, Careful, Normal, Free)
    let rows = [
        ("нажми Оплатить", Ask, Ask, Ask),
        ("нажми Отправить", Ask, Ask, Allow),
        ("нажми Файл", Ask, Allow, Allow),
        ("напечатай привет", Ask, Allow, Allow),
    ];
    for (phrase, careful, normal, free) in rows {
        for (level, want) in [
            ProtectionLevel::Careful,
            ProtectionLevel::Normal,
            ProtectionLevel::Free,
        ]
        .into_iter()
        .zip([careful, normal, free])
        {
            let (mut e, hands) = engine(level);
            let r = say(&mut e, phrase);
            assert_eq!(decision(&r.events), Some(&want), "{phrase} {level:?}");
            if want == Ask {
                // Без «да» ни нажатия, ни печати; вопрос ждёт ответа.
                assert!(r.pending_consent.is_some(), "{phrase} {level:?}");
                assert!(r.text.ends_with("Скажите «да»."), "{}", r.text);
                assert!(hands.invoked().is_empty());
                assert!(e.executor().desktop().typed().is_empty());
                assert!(outcome(&r.events).is_none());
            } else {
                assert!(r.pending_consent.is_none());
            }
        }
    }
}

#[test]
fn money_question_says_so() {
    let (mut e, _) = engine(ProtectionLevel::Free);
    let r = say(&mut e, "нажми Оплатить");
    assert_eq!(r.text, "Нажать «Оплатить»? Это трата денег. Скажите «да».");
}

#[test]
fn owner_text_never_reaches_events() {
    let (mut e, _) = engine(ProtectionLevel::Free);
    let secret = "номер карты 4111 2222";
    let r = say(&mut e, &format!("напечатай {secret}"));
    assert_eq!(r.text, "Напечатал, проверить не могу.");
    let intent = r
        .events
        .iter()
        .find(|ev| matches!(ev, TurnEvent::Intent { .. }))
        .unwrap_or_else(|| unreachable!("Intent есть"));
    let json = serde_json::to_string(&r.events).unwrap_or_default();
    for hay in [json, format!("{:?}", r.events), format!("{intent:?}")] {
        assert!(!hay.contains("4111") && !hay.contains("карты"), "{hay}");
    }
    assert!(json_has_kind(&r.events, "type_text"));
    // То же для имени кнопки и для плана мозга.
    let r = say(&mut e, "нажми Секретная");
    let json = serde_json::to_string(&r.events).unwrap_or_default();
    assert!(!json.contains("Секретная"), "{json}");
    let (mut e, _) = engine(ProtectionLevel::Free);
    let p = e.run_plan(["type пароль hunter2\n"], false, &CancelToken::new());
    let json = serde_json::to_string(&p.events).unwrap_or_default();
    assert!(!json.contains("hunter2"), "{json}");
}

fn json_has_kind(events: &[TurnEvent], kind: &str) -> bool {
    serde_json::to_string(events)
        .unwrap_or_default()
        .contains(&format!(r#""kind":"{kind}""#))
}

#[test]
fn hands_never_start_from_a_partial_phrase() {
    let (mut e, hands) = engine(ProtectionLevel::Free);
    let c = CancelToken::new();
    for kind in [PartialKind::Growing, PartialKind::Final] {
        for _ in 0..3 {
            for text in ["нажми Файл", "напечатай привет", "открой меню Файл"]
            {
                let ev = e.handle_partial_as(text, kind, OWNER, &c);
                assert!(ev.is_empty(), "{text}: {ev:?}");
            }
        }
    }
    assert!(hands.invoked().is_empty());
    assert!(e.executor().desktop().typed().is_empty());
}

#[test]
fn cancel_before_gives_zero_effects() {
    let (mut e, hands) = engine(ProtectionLevel::Free);
    let c = CancelToken::new();
    c.cancel();
    let r = e.handle(
        TurnInput {
            text: "нажми Файл",
            origin: OWNER,
        },
        &c,
    );
    assert_eq!(r.text, "Остановил.");
    assert_eq!(
        outcome(&r.events),
        Some(&ActionOutcome::Cancelled {
            before_start: true,
            observed: None
        })
    );
    assert!(hands.invoked().is_empty());
    assert!(e.executor().log().is_empty());
}

fn plan(e: &mut Engine, lines: &str, foreign: bool) -> PlanReply {
    e.run_plan([lines], foreign, &CancelToken::new())
}

#[test]
fn plan_lines_run_hands_actions() {
    let (mut e, hands) = engine(ProtectionLevel::Normal);
    let p = plan(
        &mut e,
        "press Файл\ntype привет\nmenu Файл > Сохранить\npress Параметры @ notepad\ndone\n",
        false,
    );
    assert_eq!(
        p.text,
        "Нажал «Файл». Напечатал, проверить не могу. Готово. Открылось окно."
    );
    assert_eq!(hands.invoked().len(), 4);
    assert_eq!(e.executor().desktop().typed(), vec!["привет".into()]);
}

/// Enter отклонён (в окне есть «Отправить»): остаток набора не ложится в ту же строку.
#[test]
fn a_refused_enter_ends_the_typing() {
    let (mut e, hands) = engine(ProtectionLevel::Free);
    hands.allow_keys();
    let front = e.executor().desktop().foreground().unwrap_or_default();
    let front = front.unwrap_or_else(|| unreachable!("окно впереди есть"));
    e.executor().desktop().set_exe(front, "notepad.exe");
    let p = plan(&mut e, "type раз\nkey enter\ntype два\n", false);
    assert_eq!(e.executor().desktop().typed(), vec!["раз".into()]);
    assert_eq!(
        p.text,
        "Напечатал, проверить не могу. Enter не нажал: здесь он может отправить или запустить."
    );
}

/// Список под `type` ложится в тот же текст, «key down 2» это два нажатия. Слова мозга о сделанном
/// в документ не идут, а клавиша не из списка не уходит и рядом с разрешённой.
#[test]
fn a_list_is_typed_whole_and_nothing_else_with_it() {
    let (mut e, hands) = engine(ProtectionLevel::Free);
    hands.allow_keys();
    let front = e.executor().desktop().foreground().unwrap_or_default();
    let front = front.unwrap_or_else(|| unreachable!("окно впереди есть"));
    e.executor().desktop().set_exe(front, "notepad.exe");
    plan(
        &mut e,
        "type Дела:\n- Хлеб\\nи сыр\n- чай\nkey down 2\n",
        false,
    );
    plan(
        &mut e,
        "type Привет\n- Напечатал приветствие\n- нажми Сохранить\n",
        false,
    );
    let typed = ["Дела:", "\n- Хлеб\nи сыр", "\n- чай", "Привет"].map(Into::into);
    assert_eq!(e.executor().desktop().typed(), typed);
    for bad in ["ctrl+w", "alt+f4", "alt+f9", "shift+delete"] {
        plan(
            &mut e,
            &format!("key {bad}\nkey end, {bad}\nkey {bad} 2\n"),
            false,
        );
    }
    assert_eq!(hands.sent_keys(), ["down", "down"].map(Into::into));
    assert!(hands.invoked().is_empty());
}

/// Поле не нашлось: текст для него не ложится туда, где курсор стоит сейчас. Удачное нажатие
/// возвращает место.
#[test]
fn text_meant_for_a_missing_field_is_not_typed_elsewhere() {
    let (mut e, hands) = engine(ProtectionLevel::Free);
    hands.allow_keys();
    plan(&mut e, "press Поиск\ntype котики\n", false);
    plan(&mut e, "open_file письмо\ntype котики\n", false);
    assert!(e.executor().desktop().typed().is_empty());
    plan(&mut e, "press Поиск\npress Файл\ntype отчёт\n", false);
    // Программы нет в каталоге или команда отказана: в прежнее окно текст тоже не идёт.
    for lost in ["open paint", "cmd vscode save"] {
        plan(&mut e, &format!("{lost}\ntype мимо\n"), false);
    }
    assert_eq!(e.executor().desktop().typed(), vec!["отчёт".into()]);
}

/// Конец есть у любого текста: не открылся названный файл, в чужой лист впереди ничего не дописываем.
#[test]
fn the_end_of_another_text_is_not_written_to() {
    let (mut e, hands) = engine(ProtectionLevel::Free);
    let desk = e.executor().desktop().clone();
    let window = desk.foreground().ok().flatten().unwrap_or(WindowRef::NONE);
    hands.set_field(desk, window, "хлеб").allow_keys();
    let text = || {
        let read = hands.field_text(window, Duration::ZERO);
        read.map_or_else(|e| e.to_string(), |f| f.text.into())
    };
    plan(&mut e, "open_file письмо\ntype >> чай\n", false);
    assert_eq!(text(), "хлеб");
    let p = plan(&mut e, "type >> чай\n", false);
    assert_eq!(text(), "хлеб\nчай");
    assert_eq!(p.text, "Дописал.");
    // Мысль вслух перед шагом не держит его: непонятым был не шаг.
    let thought = "Third Saturday of January 2027 is the 16th.\ntype >> сыр\n";
    plan(&mut e, thought, false);
    assert_eq!(text(), "хлеб\nчай\nсыр");
    plan(&mut e, "Открываю письмо.\ntype >> соль\n", false);
    assert_eq!(text(), "хлеб\nчай\nсыр");
    // Одно и то же слово о каждой правке звучит один раз.
    let p = plan(
        &mut e,
        "replace чай => кофе\nreplace сыр => мёд\ndone\n",
        false,
    );
    assert_eq!(text(), "хлеб\nкофе\nмёд");
    assert_eq!(p.text.matches("Заменил.").count(), 1, "{}", p.text);
    // А два разных дела слышны оба, каждое один раз.
    let two = "replace кофе => чай\nreplace мёд =>\nreplace чай => морс\ndone\n";
    let p = plan(&mut e, two, false);
    assert_eq!(text(), "хлеб\nморс\n");
    assert_eq!(p.text, "Заменил. Убрал.");
}

/// «Поправь в файле заметки»: мозг менял слова в окне и кончал, а файл оставался прежним (25.12).
/// Текст, у которого он имени не назвал, без спроса не сохраняется.
#[test]
fn a_file_he_named_is_not_left_unsaved() {
    const EDIT: &str = "replace хлеб => батон\n";
    for (task, title, more_lines, returns) in [
        (
            "поправь в файле заметки хлеб на батон",
            "*заметки.txt – Блокнот",
            "done\n",
            true,
        ),
        (
            "поправь в файле заметки хлеб на батон",
            "*заметки.txt – Блокнот",
            "cmd save\ndone\n",
            false,
        ),
        (
            "исправь тут хлеб на батон",
            "*заметки.txt – Блокнот",
            "done\n",
            false,
        ),
        (
            "поправь в документе хлеб на батон",
            "Документ1 - Word",
            "done\n",
            false,
        ),
    ] {
        let (mut e, hands) = engine(ProtectionLevel::Free);
        let desk = e.executor().desktop().clone();
        let window = desk.foreground().ok().flatten().unwrap_or(WindowRef::NONE);
        desk.set_title(window, title);
        hands.set_field(desk, window, "хлеб").allow_keys();
        e.set_task(task);
        e.screen_context_for(task);
        let mut rounds = Rounds::default();
        let lines = format!("{EDIT}{more_lines}");
        let plan = e.run_round([&*lines], &mut rounds, &CancelToken::new(), &mut |_| {});
        let next = e.screen_context_round(task, &rounds);
        let told = next.is_some_and(|screen| screen.full.contains("is not saved yet"));
        assert_eq!(told, returns, "{task}, {title}, {more_lines}: {plan:?}");
    }
}

#[test]
fn plan_from_foreign_text_is_denied_and_money_asks() {
    let (mut e, hands) = engine(ProtectionLevel::Free);
    let p = plan(&mut e, "press Файл\n", true);
    assert_eq!(
        decision(&p.events),
        Some(&PolicyDecision::Deny(DenyReason::ForeignOrigin))
    );
    assert!(hands.invoked().is_empty());
    let p = plan(&mut e, "press Оплатить\npress Файл\n", false);
    assert!(p.pending_consent.is_some());
    // План остановился на вопросе: вторая строка не исполнилась.
    assert!(hands.invoked().is_empty());
}

#[test]
fn missing_hands_give_an_honest_refusal() {
    let d = FakeDesktop::new();
    let w = d.add_window(app("notepad"));
    d.set_foreground(w);
    let mut e: Engine = TurnEngine::new(
        d,
        ManualClock::new(),
        MemoryIntentLog::new(),
        TurnConfig::default(),
    );
    let r = say(&mut e, "нажми Файл");
    assert!(matches!(
        outcome(&r.events),
        Some(ActionOutcome::Failed(FailReason::LaunchFailed { .. }))
    ));
    assert_eq!(
        r.text,
        "Не удалось нажать «Файл»: руки внутри программ не подключены."
    );
}

/// Защита решала по слову «подтвердить», а нашлась «Подтвердить и оплатить»: не нажимаем ни на
/// каком уровне. Названная целиком, она спрашивает «да».
#[test]
fn riskier_button_than_named_is_not_pressed() {
    let (mut e, hands) = engine(ProtectionLevel::Free);
    hands.add(
        el(20, "Подтвердить и оплатить", UiRole::Button),
        UiScript::Done,
    );
    let r = say(&mut e, "нажми подтвердить");
    assert!(r.text.contains("Назовите её целиком"), "{}", r.text);
    let r = say(&mut e, "нажми подтвердить и оплатить");
    assert_eq!(decision(&r.events), Some(&PolicyDecision::Ask));
    assert!(hands.invoked().is_empty());
}

/// Построитель объектов программы: берётся только за «таблицу» в Word.
#[derive(Default)]
struct Builder {
    built: std::sync::Mutex<Vec<String>>,
}

impl alfred_exec::DrawHands for Builder {
    fn can_build(&self, app: &AppId, phrase: &str) -> bool {
        app.as_str() == "word" && phrase.starts_with("вставь таблицу")
    }

    fn draw(
        &self,
        _app: Option<&AppId>,
        _by_hand: bool,
        topic: &str,
        _cancel: &dyn Fn() -> bool,
    ) -> Result<alfred_exec::Drew, alfred_exec::HandsError> {
        if let Ok(mut built) = self.built.lock() {
            built.push(topic.to_owned());
        }
        Ok(alfred_exec::Drew::Made {
            place: "Word".into(),
            failed: 0,
        })
    }
}

/// Мозг макета, который помнит, что ему отдали наперёд и что велели бросить.
#[derive(Default)]
struct Thinker(std::sync::Mutex<Vec<String>>);

impl alfred_exec::DrawHands for Thinker {
    fn think_ahead(
        &self,
        app: &AppId,
        phrase: &str,
        of: alfred_exec::DraftOf,
        _source: &alfred_exec::ForeignText,
    ) {
        let doubt = if of == alfred_exec::DraftOf::Perhaps {
            "?"
        } else {
            ""
        };
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(format!("{}: {phrase}{doubt}", app.as_str()));
    }

    fn drop_ahead(&self) {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push("устарело".to_owned());
    }

    fn forget_ahead(&self) {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
    }

    fn draw(
        &self,
        _app: Option<&AppId>,
        _by_hand: bool,
        _topic: &str,
        _cancel: &dyn Fn() -> bool,
    ) -> Result<alfred_exec::Drew, alfred_exec::HandsError> {
        // Начатое наперёд дожило до строки `draw`.
        assert_eq!(
            self.0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .len(),
            1
        );
        Ok(alfred_exec::Drew::Stopped)
    }
}

/// Начатое наперёд доживает до `draw`, а любое другое действие и конец хода его бросают: документ
/// мог измениться.
#[test]
fn work_started_early_survives_only_until_another_action() {
    let d = FakeDesktop::new();
    let w = d.add_window(app("excel"));
    d.set_foreground(w);
    d.set_title(w, "Смета.xlsx - Excel");
    let thinker = Arc::new(Thinker::default());
    let mut e = TurnEngine::new(
        d,
        ManualClock::new(),
        MemoryIntentLog::new(),
        TurnConfig::default(),
    )
    .with_draw(Arc::<Thinker>::clone(&thinker));
    let kept = || {
        thinker
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    };
    let cancel = CancelToken::new();
    let words = "добавь столбец сумма";

    e.think_ahead(words);
    assert_eq!(kept(), ["excel: добавь столбец сумма"]);
    e.run_plan(["draw добавить столбец сумма @ excel\n"], false, &cancel);
    assert_eq!(kept().len(), 1);
    // Другое действие бросает только начатое: сделанное помнится до конца хода.
    e.run_plan(["key escape\n"], false, &cancel);
    assert_eq!(kept().last().map(String::as_str), Some("устарело"));
    e.end_rounds();
    assert!(kept().is_empty());

    // Личную таблицу наперёд мозгу не показываем: о ней ещё никто не просил.
    e.executor().desktop().set_title(w, "Пароли.xlsx - Excel");
    e.think_ahead(words);
    assert!(kept().is_empty());
    // И обычную не показываем по просьбе не о ней.
    e.executor().desktop().set_title(w, "Книга1.xlsx - Excel");
    e.think_ahead("какая завтра погода");
    assert!(kept().is_empty());
    // О ней ли просьба, по словам не видно: руки сперва сверят её с самой таблицей.
    e.think_ahead("кто заработал больше всех");
    assert_eq!(kept(), ["excel: кто заработал больше всех?"]);
}

/// Считает, сколько раз речь шла об открытом документе.
#[derive(Default)]
struct OpenPaper(std::sync::atomic::AtomicUsize);

impl alfred_exec::DrawHands for OpenPaper {
    fn about_open(&self) {
        self.0.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
    }

    fn draw(
        &self,
        _app: Option<&AppId>,
        _by_hand: bool,
        _topic: &str,
        _cancel: &dyn Fn() -> bool,
    ) -> Result<alfred_exec::Drew, alfred_exec::HandsError> {
        Ok(alfred_exec::Drew::Stopped)
    }
}

/// Перед договором «плата теперь пять тысяч» меняет договор, а рисунок остаётся рисунком.
#[test]
fn plain_words_in_front_of_a_document_are_about_it() {
    for (front, phrase, topic, about) in [
        ("word", "поставщик теперь ромашка", "поставщик ромашка", 1),
        ("word", "хочу кота в шапке", "кот в шапке", 0),
        (
            "word",
            "плата теперь пять тысяч",
            "плата теперь пять тысяч",
            1,
        ),
        ("word", "до какого числа надо платить", "срок оплаты", 1),
        ("word", "нарисуй солнце внизу", "солнце внизу", 0),
        ("word", "вставь кота в шапке", "кот в шапке", 0),
        (
            "notepad",
            "плата теперь пять тысяч",
            "плата теперь пять тысяч",
            0,
        ),
    ] {
        let d = FakeDesktop::new();
        let w = d.add_window(app(front));
        d.set_foreground(w);
        d.set_title(w, "Договор.docx - Word");
        let paper = Arc::new(OpenPaper::default());
        let mut e = TurnEngine::new(
            d,
            ManualClock::new(),
            MemoryIntentLog::new(),
            TurnConfig::default(),
        )
        .with_draw(Arc::<OpenPaper>::clone(&paper));
        say(&mut e, phrase);
        let line = format!("draw {topic} @ word\n");
        e.run_plan([line.as_str()], false, &CancelToken::new());
        let heard = paper.0.load(std::sync::atomic::Ordering::Acquire);
        assert_eq!(heard, about, "{front}: {phrase}");

        // Личный документ без слов о нём мозгу не уходит.
        e.executor().desktop().set_title(w, "Пароли.docx - Word");
        e.run_plan([line.as_str()], false, &CancelToken::new());
        let heard = paper.0.load(std::sync::atomic::Ordering::Acquire);
        assert_eq!(heard, about, "{phrase}");
    }
}

/// 25.12: «сохрани это в ту же папку» с Блокнотом впереди мозг отдал рисованию, и открылась картинка.
#[test]
fn a_wish_to_save_is_never_drawn_as_a_picture() {
    for (topic, drawn) in [
        ("сохрани этот документ в папку Настолки", 0),
        ("Сохранить под именем замок", 0),
        ("замок на холме", 1),
    ] {
        let d = FakeDesktop::new();
        let w = d.add_window(app("notepad"));
        d.set_foreground(w);
        let builder = Arc::new(Builder::default());
        let mut e = TurnEngine::new(
            d,
            ManualClock::new(),
            MemoryIntentLog::new(),
            TurnConfig::default(),
        )
        .with_draw(Arc::<Builder>::clone(&builder));
        let line = format!("draw {topic} @ notepad\n");
        e.run_plan([line.as_str()], false, &CancelToken::new());
        assert_eq!(
            builder.built.lock().map_or_default(|b| b.len()),
            drawn,
            "{topic}"
        );
    }
}

/// Обычная просьба впереди Word идёт прямо в построитель, без модели и кнопок.
#[test]
fn a_plain_office_request_is_built_by_code_only_in_front_of_that_program() {
    for front in ["word", "notepad"] {
        let d = FakeDesktop::new();
        let w = d.add_window(app(front));
        d.set_foreground(w);
        let builder = Arc::new(Builder::default());
        let mut e = TurnEngine::new(
            d,
            ManualClock::new(),
            MemoryIntentLog::new(),
            TurnConfig::default(),
        )
        .with_draw(Arc::<Builder>::clone(&builder));
        let reply = say(&mut e, "вставь таблицу 3 на 4");
        let built = builder.built.lock().map_or_default(|b| b.len());
        if front == "word" {
            assert_eq!((built, reply.needs_brain), (1, false), "{}", reply.text);
            assert_eq!(reply.text, "Готово, сделал в Word.");
            // Ступень записана: объекты программы, вышло.
            let rung = |e: &TurnEvent| {
                matches!(
                    e,
                    TurnEvent::Rung {
                        rung: alfred_domain::Rung::Objects,
                        ok: true,
                        ..
                    }
                )
            };
            assert!(reply.events.iter().any(rung), "{:?}", reply.events);
        } else {
            assert_eq!(built, 0, "{}", reply.text);
        }
    }
}

/// «Открой файл и вставь таблицу»: файл ещё открывается, впереди другой документ. Хвост идёт мозгу.
#[test]
fn a_tail_is_not_built_in_whatever_document_is_still_in_front() {
    for (phrase, wanted) in [
        ("вставь таблицу 3 на 4", 1),
        ("открой Word и вставь таблицу 3 на 4", 1),
        // Впереди уже калькулятор: таблицу в документ за ним никто не просил.
        ("открой калькулятор и вставь таблицу 3 на 4", 0),
        ("открой файл отчёт и вставь таблицу 3 на 4", 0),
    ] {
        let d = FakeDesktop::new();
        d.add_window(app("calculator"));
        d.set_foreground(d.add_window(app("word")));
        let builder = Arc::new(Builder::default());
        let config = TurnConfig {
            final_mode: FinalMode::AllClauses,
            ..TurnConfig::default()
        };
        let mut e = TurnEngine::new(d, ManualClock::new(), MemoryIntentLog::new(), config)
            .with_draw(Arc::<Builder>::clone(&builder));
        // Word приходит из списка установленных программ.
        e.extend_apps([(app("word"), "Word".into(), vec!["word".into()], false)]);
        let reply = say(&mut e, phrase);
        let built = builder.built.lock().map_or_default(|b| b.len());
        assert_eq!(built, wanted, "{phrase}: {}", reply.text);
        assert_eq!(reply.tail.is_some(), wanted == 0, "{phrase}");
    }
}

/// Счёт отвечает код. С калькулятором впереди он ещё и набирается там, начиная с Esc, и «открой
/// калькулятор и посчитай» не уходит мозгу; в другой программе впереди ничего не печатается.
#[test]
fn a_plain_sum_is_answered_by_code_and_typed_only_into_the_calculator() {
    let open_and_count = "открой калькулятор и посчитай 125 на 8";
    for (phrase, front, keys, needs) in [
        ("посчитай 125 на 8", "calculator", true, false),
        (open_and_count, "calculator", true, false),
        // Esc не прошёл: поверх старых цифр не набирается, ответ всё равно есть.
        ("посчитай 125 на 8", "calculator", false, false),
        ("посчитай 125 на 8", "notepad", true, false),
        ("посчитай все цены", "calculator", true, true),
    ] {
        let d = FakeDesktop::new();
        let w = d.add_window(app(front));
        d.set_foreground(w);
        let hands = FakeUiHands::new();
        if keys {
            hands.allow_keys();
        }
        let mut e = TurnEngine::new(
            d,
            ManualClock::new(),
            MemoryIntentLog::new(),
            TurnConfig::default(),
        )
        .with_hands(Arc::new(hands));
        let reply = say(&mut e, phrase);
        assert_eq!(reply.needs_brain, needs, "{phrase}: {}", reply.text);
        if needs {
            continue;
        }
        assert_eq!(reply.for_brain(phrase), None, "{phrase}");
        assert!(
            reply.text.ends_with("125 умножить на 8 равно 1000."),
            "{}",
            reply.text
        );
        let kinds: Vec<_> = reply
            .events
            .iter()
            .filter_map(|e| match e {
                TurnEvent::Intent { kind, .. } => Some(kind),
                _ => None,
            })
            .collect();
        let typed = kinds
            .iter()
            .any(|k| matches!(k, alfred_domain::ActionKind::TypeText { text } if text.as_str() == "125*8="));
        assert_eq!(typed, front == "calculator" && keys, "{kinds:?}");
    }
}

/// «Посчитай в калькуляторе…» из любой программы: калькулятор открыт и поднят вперёд, счёт набран,
/// итог сверен с показанным. Не открылся — в чужое окно ничего не печатается.
#[test]
fn a_sum_in_the_calculator_opens_it_types_and_checks_the_display() {
    let answer = "17% от 3400 равно 578.";
    for (installed, open, display, said) in [
        (true, false, "Отображать как 578", answer.to_owned()),
        (true, true, "Отображать как 578", answer.to_owned()),
        (
            true,
            false,
            "Отображать как 0",
            format!("Калькулятор показал другое, вот мой счёт: {answer}"),
        ),
        (false, false, "Отображать как 578", String::new()),
    ] {
        let d = FakeDesktop::new();
        if installed {
            d.install(
                app("calculator"),
                LaunchScript::OpensWindowAfter { polls: 1 },
            );
        }
        if open {
            d.add_window(app("calculator"));
        }
        d.set_foreground(d.add_window(app("notepad")));
        let hands = FakeUiHands::new();
        hands.allow_keys();
        let mut result = el(1, display, UiRole::Text);
        result.automation_id = "CalculatorResults".into();
        hands.add(result, UiScript::Done);
        let mut e = TurnEngine::new(
            d,
            ManualClock::new(),
            MemoryIntentLog::new(),
            TurnConfig::default(),
        )
        .with_hands(Arc::new(hands));
        let phrase = "посчитай в калькуляторе семнадцать процентов от 3400";
        let reply = say(&mut e, phrase);
        assert_eq!(reply.for_brain(phrase), None, "{}", reply.text);
        let typed = e.executor().desktop().typed();
        if installed {
            assert_eq!(reply.text, said);
            // Не сошлось с первого раза: набор повторён один раз.
            let times = if display.ends_with("578") { 1 } else { 2 };
            assert_eq!(typed, vec!["17*3400/100=".into(); times]);
        } else {
            assert!(reply.text.ends_with(answer), "{}", reply.text);
            assert!(typed.is_empty(), "{typed:?}");
        }
    }
}

/// «Открой калькулятор и посчитай…»: окно появилось, но ещё не впереди. На ПК хозяина счёт из-за
/// этого уходил мозгу, а в калькуляторе оставался ноль.
#[test]
fn a_calculator_just_opened_is_brought_forward_and_counts() {
    let d = FakeDesktop::new();
    d.install(
        app("calculator"),
        LaunchScript::OpensWindowAfter { polls: 1 },
    );
    d.set_foreground(d.add_window(app("notepad")));
    let hands = FakeUiHands::new();
    hands.allow_keys();
    let mut result = el(1, "Отображать как 1\u{a0}000", UiRole::Text);
    result.automation_id = "CalculatorResults".into();
    hands.add(result, UiScript::Done);
    let mut e = TurnEngine::new(
        d,
        ManualClock::new(),
        MemoryIntentLog::new(),
        TurnConfig::default(),
    )
    .with_hands(Arc::new(hands));
    let phrase = "Открой Калькулятор и посчитай 125 на 8";
    let reply = say(&mut e, phrase);
    assert_eq!(reply.for_brain(phrase), None, "{}", reply.text);
    assert!(
        reply.text.ends_with(". 125 умножить на 8 равно 1000."),
        "{}",
        reply.text
    );
    assert_eq!(e.executor().desktop().typed(), vec!["125*8=".into()]);
}

/// Мозг по картинке, который только считает закрытия сессии.
struct CountEnds(Arc<AtomicUsize>);

impl Looker for CountEnds {
    fn point(
        &self,
        _: WindowRef,
        _: &str,
        _: Option<&Numbered>,
        _: &CancelToken,
    ) -> Option<Pointed> {
        None
    }

    fn end(&self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

/// Снимки живут только в задании: после хода с нажатием сессия картинки закрыта.
#[test]
fn look_session_ends_after_turn() {
    let (e, _hands) = engine(ProtectionLevel::Free);
    let ends = Arc::new(AtomicUsize::new(0));
    let mut e = e.with_looker(Arc::new(CountEnds(Arc::clone(&ends))));
    say(&mut e, "нажми на кнопку Файл");
    assert!(ends.load(Ordering::SeqCst) >= 1);
}

/// Окно впереди обычное: заголовок и программа известны, продолжать можно.
fn plain_window(e: &Engine) {
    let d = e.executor().desktop();
    let w = d.foreground().ok().flatten().unwrap_or(WindowRef::NONE);
    d.set_title(w, "Без имени").set_exe(w, "notepad.exe");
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

/// Промах щелчка по снимку дело не обрывает: остаток плана не делается, а мозг узнаёт о промахе и
/// видит новый экран.
#[test]
fn a_missed_click_goes_back_to_the_brain() {
    let cancel = CancelToken::new();
    let (e, hands) = engine(ProtectionLevel::Free);
    let mut e = e.with_eyes(Arc::new(Photo));
    plain_window(&e);
    let mut rounds = Rounds::default();
    e.screen_context_for("сохрани");
    let look = e.run_round(["look image\n"], &mut rounds, &cancel, &mut |_| {});
    assert!(look.more, "{look:?}");
    e.screen_context_round("сохрани", &rounds);
    let lines = ["click 300 200\npress Файл\n"];
    let miss = e.run_round(lines, &mut rounds, &cancel, &mut |_| {});
    assert!(miss.more && miss.text.is_empty(), "{miss:?}");
    assert!(hands.invoked().is_empty());
    let screen = e.screen_context_round("сохрани", &rounds).map(|s| s.full);
    let screen = screen.unwrap_or_default();
    assert!(screen.contains("click 300 200 - failed"), "{screen}");
}

/// Шаг сорвался: снимок окна уходит мозгу в том же деле без его просьбы. После удачного шага, из
/// личного окна и из документа, о котором не просили, не уходит ничего.
#[test]
fn a_failed_step_brings_the_picture_of_the_window() {
    for (step, program, title, wish, seen) in [
        ("press Печать\n", "notepad", "Без имени", "сохрани", true),
        (
            "press Файл\nlook\n",
            "notepad",
            "Без имени",
            "сохрани",
            false,
        ),
        (
            "press Печать\n",
            "notepad",
            "Входящие - Почта",
            "сохрани",
            false,
        ),
        // Мозг попросил снимок сам: дело идёт дальше, а строк, написанных до снимка, не исполняет.
        (
            "look image\npress Файл\n",
            "notepad",
            "Без имени",
            "сохрани",
            true,
        ),
        ("press Печать\n", "excel", "Книга", "какая погода", false),
        ("press Печать\n", "excel", "Книга", "сделай таблицу", true),
    ] {
        let (e, hands) = engine(ProtectionLevel::Free);
        for (id, name) in (20..).zip(["Копировать", "Вставить", "Найти"]) {
            hands.add(el(id, name, UiRole::Button), UiScript::Done);
        }
        let mut e = e.with_eyes(Arc::new(Photo));
        plain_window(&e);
        let d = e.executor().desktop();
        let w = d.add_window(app(program));
        d.set_foreground(w);
        d.set_title(w, "Без имени");
        let mut rounds = Rounds::default();
        let plan = e.run_round([step], &mut rounds, &CancelToken::new(), &mut |_| {});
        assert!(plan.more, "{plan:?}");
        let pressed = usize::from(step.starts_with("press Файл"));
        assert_eq!(hands.invoked().len(), pressed, "{step}");
        e.executor().desktop().set_title(w, title);
        let screen = e
            .screen_context_round(wish, &rounds)
            .unwrap_or_else(|| unreachable!("окно наше"));
        assert_eq!(screen.image.is_some(), seen, "{program} {title} {wish}");
    }
}

/// Живой случай: в незнакомой программе имён не угадать. Ненайденная кнопка не кончает дело и не
/// жалуется, а просит новый экран; мозг видит, что вышло, и доделывает.
#[test]
fn a_missed_button_asks_for_a_fresh_screen_instead_of_giving_up() {
    let (mut e, hands) = engine(ProtectionLevel::Free);
    plain_window(&e);
    let mut said = String::new();
    let cancel = CancelToken::new();
    let mut rounds = Rounds::default();
    let mut go = |e: &mut Engine, rounds: &mut Rounds, lines: &str| {
        e.run_round([lines], rounds, &cancel, &mut |s| said.push_str(s))
    };
    let first = go(
        &mut e,
        &mut rounds,
        "press Файл\npress Печать\npress Сохранить\n",
    );
    assert!(first.more, "{first:?}");
    assert_eq!(hands.invoked().len(), 1, "остаток писался под другой экран");
    let screen = e
        .screen_context_round("сохрани", &rounds)
        .unwrap_or_else(|| unreachable!("окно наше"))
        .full;
    assert!(screen.contains("press Файл - done"), "{screen}");
    assert!(
        screen.contains("press Печать - failed: not found"),
        "{screen}"
    );
    // Хозяин успел перейти в личное окно: его слов мозг не видит, только счётчики.
    let d = e.executor().desktop();
    let w = d.foreground().ok().flatten().unwrap_or(WindowRef::NONE);
    d.set_title(w, "Входящие - Почта").set_exe(w, "chrome.exe");
    let hidden = e
        .screen_context_round("сохрани", &rounds)
        .unwrap_or_else(|| unreachable!("окно наше"))
        .full;
    assert!(
        !hidden.contains("Файл\n") && !hidden.contains("Входящие"),
        "{hidden}"
    );
    plain_window(&e);
    // Тот же промах второй раз: мозг узнаёт, что так не выйдет. На третий дело кончается.
    let second = go(&mut e, &mut rounds, "press Печать\ndone\n");
    assert!(second.more, "{second:?}");
    let warned = e
        .screen_context_round("сохрани", &rounds)
        .unwrap_or_else(|| unreachable!("окно наше"))
        .full;
    assert!(warned.contains("the same line failed twice"), "{warned}");
    let third = go(&mut e, &mut rounds, "press Печать\ndone\n");
    assert!(!third.more);
    assert_eq!(said, "Нажал «Файл».Не вижу «Печать».");
}

/// `look` просит новый экран, но не без конца, а в обычном плане (навык, урок) ничего не делает.
#[test]
fn look_goes_on_only_within_the_limit() {
    let (mut e, hands) = engine(ProtectionLevel::Free);
    let cancel = CancelToken::new();
    // Окно без имени может оказаться личным: мозг узнаёт только, что оно закрыто от него, и в
    // нём ничего не делает.
    let mut hidden = Rounds::default();
    assert!(
        e.run_round(["look\n"], &mut hidden, &cancel, &mut |_| {})
            .more
    );
    let screen = e
        .screen_context_round("сохрани", &hidden)
        .unwrap_or_else(|| unreachable!("дело наше"))
        .full;
    assert!(
        screen.contains("private to the owner") && !screen.contains("Файл"),
        "{screen}"
    );
    let r = e.run_round(
        ["window other_screen\npress Файл\n"],
        &mut hidden,
        &cancel,
        &mut |_| {},
    );
    assert!(!r.more && r.text.contains("личное"), "{r:?}");
    assert!(hands.invoked().is_empty());
    plain_window(&e);
    let mut rounds = Rounds::default();
    let mut n = 0;
    while e
        .run_round(["look\n"], &mut rounds, &cancel, &mut |_| {})
        .more
    {
        n += 1;
    }
    assert_eq!(n, MAX_ROUNDS - 1);
    let plain = e.run_plan(["look\npress Файл\n"], false, &cancel);
    assert!(!plain.more && plain.lines.len() == 1);
}

/// Хозяин назвал кнопку по-своему: код её не нашёл, фраза идёт мозгу. Сделанное и вопрос «да»
/// мозгу не передаются, иначе дело сделалось бы дважды.
#[test]
fn a_button_the_code_cannot_find_goes_to_the_brain() {
    let (mut e, _) = engine(ProtectionLevel::Free);
    let r = say(&mut e, "нажми Печать");
    assert_eq!(r.for_brain("нажми Печать"), Some("нажми Печать"));
    let r = say(&mut e, "нажми на кнопку Файл");
    assert_eq!(r.for_brain("нажми на кнопку Файл"), None);
    let r = say(&mut e, "нажми Оплатить");
    assert_eq!(r.for_brain("нажми Оплатить"), None);
    // Второй шаг не найден: дальше по порядку продолжает мозг, набранное не уходит мимо.
    let whole = "нажми Файл, нажми Печать, напечатай привет";
    let r = say(&mut e, whole);
    assert_eq!(r.for_brain(whole), Some("нажми Печать, напечатай привет"));
    assert!(e.executor().desktop().typed().is_empty());
    // Остаток фразы мозг получает вместе с её началом, а целая фраза уходит как есть.
    let whole = "открой ютуб и найди котов";
    let said = TurnReply::half_done(whole, "найди котов");
    assert!(said.starts_with(whole) && said.ends_with("Do only the rest: \"найди котов\")"));
    assert_eq!(TurnReply::half_done(whole, whole), whole);
}

/// Долгое дело пишет точку по ходу ответа мозга, а не только после него: если программа упадёт
/// посреди ответа, сделанные шаги не пропадут.
#[test]
fn a_long_task_writes_its_checkpoint_while_the_answer_is_still_coming() {
    let dir = std::env::temp_dir().join(format!("alfred-cp-turn-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let (e, _hands) = engine(ProtectionLevel::Free);
    let mut e = e.with_checkpoint_file(dir.join("cp.txt"));
    plain_window(&e);
    say(&mut e, "сделай длинное дело");
    let written = |dir: &std::path::Path| {
        std::fs::read_dir(dir).is_ok_and(|d| {
            d.flatten()
                .any(|f| f.file_name().to_string_lossy().starts_with("cp-"))
        })
    };
    let mut seen_before_end = false;
    let chunks = (0..11).map(|i| {
        // Девятый кусок ещё не пришёл, а восемь шагов уже в файле.
        if i == 8 {
            seen_before_end = written(&dir);
        }
        "press Файл\n"
    });
    let cancel = CancelToken::new();
    let mut rounds = Rounds::default();
    e.run_round(chunks, &mut rounds, &cancel, &mut |_| {});
    assert!(seen_before_end, "точка не писалась по ходу ответа");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Хозяин начал печатать посреди плана: остаток не исполняется, нового круга нет, и экран
/// хозяина мозгу не уходит, даже если дальше в плане стоит `look`.
#[test]
fn the_owners_typing_ends_the_plan_and_the_rounds() {
    let d = FakeDesktop::new();
    let w = d.add_window(app("notepad"));
    d.set_foreground(w);
    d.set_title(w, "Без имени").set_exe(w, "notepad.exe");
    let hands = Arc::new(FakeUiHands::new());
    hands
        .add(el(1, "Файл", UiRole::MenuItem), UiScript::Done)
        .add(el(2, "Сохранить", UiRole::Button), UiScript::Done);
    let cfg = TurnConfig {
        protection: ProtectionLevel::Free,
        ..TurnConfig::default()
    };
    let ui: Arc<dyn alfred_desktop::UiHands> = Arc::<FakeUiHands>::clone(&hands);
    let mut e = TurnEngine::new(&d, ManualClock::new(), MemoryIntentLog::new(), cfg).with_hands(ui);
    let chunks = ["press Файл\n", "press Сохранить\n", "look\n"]
        .into_iter()
        .inspect(|line| {
            if line.contains("Сохранить") {
                d.owner_touches(4, 0);
            }
        });
    let r = e.run_round(
        chunks,
        &mut Rounds::default(),
        &CancelToken::new(),
        &mut |_| {},
    );
    assert_eq!(hands.invoked().len(), 1);
    assert!(!r.more, "{r:?}");
    assert_eq!(r.text.matches("вы печатаете").count(), 1, "{}", r.text);
}

/// Хозяин ушёл в другое окно, а мозг просит посмотреть на экран: чужое окно ему не показываем.
#[test]
fn a_look_after_the_owner_left_shows_nothing() {
    let d = FakeDesktop::new();
    let (ours, other) = (d.add_window(app("notepad")), d.add_window(app("word")));
    d.set_title(ours, "Без имени").set_title(other, "Письмо");
    d.set_foreground(ours);
    let hands = Arc::new(FakeUiHands::new());
    hands.add(el(1, "Файл", UiRole::Button), UiScript::Done);
    let cfg = TurnConfig::default();
    let mut e =
        TurnEngine::new(&d, ManualClock::new(), MemoryIntentLog::new(), cfg).with_hands(hands);
    let plan = ["press Файл\n", "look\n"].into_iter().inspect(|line| {
        if line.contains("look") {
            d.owner_touches(0, 1);
            d.set_foreground(other);
        }
    });
    let mut rounds = Rounds::default();
    let r = e.run_round(plan, &mut rounds, &CancelToken::new(), &mut |_| {});
    assert!(!r.more && r.text.contains("Окно теперь ваше"), "{}", r.text);
    // Остался в том же окне, но печатает: в нём уже его текст.
    d.set_foreground(ours);
    let plan = ["press Файл\n", "look\n"].into_iter().inspect(|line| {
        if line.contains("look") {
            d.owner_touches(4, 0);
        }
    });
    let r = e.run_round(
        plan,
        &mut Rounds::default(),
        &CancelToken::new(),
        &mut |_| {},
    );
    assert!(!r.more, "{}", r.text);
}

/// Уровень, источник, просьба, вопрос программы, кнопка, нажимается ли она мозгом.
type Question = (
    ProtectionLevel,
    Origin,
    &'static str,
    &'static str,
    &'static str,
    bool,
);

#[allow(clippy::too_many_lines)] // одна таблица
fn questions() -> Vec<Question> {
    use ProtectionLevel::{Free, Normal};
    let phone = Origin::Owner {
        channel: Channel::Remote,
    };
    let (delete, replace) = ("Удалить файл безвозвратно?", "Файл уже есть. Заменить?");
    let keep = "Сохранить изменения?";
    let lost = "Изменения будут потеряны?";
    vec![
        (Free, OWNER, "закончи с этой таблицей", keep, "Нет", false),
        (Free, OWNER, "закончи тут и не сохраняй", keep, "Нет", true),
        (
            Free,
            OWNER,
            "закончи с этой таблицей",
            lost,
            "Продолжить",
            false,
        ),
        (
            Free,
            OWNER,
            "закончи с этой таблицей",
            lost,
            "Отбросить",
            false,
        ),
        (
            Free,
            OWNER,
            "удали этот файл совсем",
            "Удалить 37 файлов?",
            "Да",
            false,
        ),
        (
            Free,
            OWNER,
            "прибери тут",
            "Файл уже существует?",
            "Да",
            false,
        ),
        (
            Free,
            OWNER,
            "закончи с этой таблицей",
            "Открыть справку?",
            "Нет",
            true,
        ),
        (
            Free,
            OWNER,
            "прибери тут лишнее как-нибудь",
            delete,
            "Да",
            false,
        ),
        (Free, OWNER, "удали этот файл совсем", delete, "Да", true),
        (
            Free,
            OWNER,
            "закончи с этой таблицей",
            delete,
            "Далее",
            false,
        ),
        (Free, OWNER, "удали этот файл совсем", delete, "Далее", true),
        (
            Free,
            OWNER,
            "закончи с этой таблицей",
            "Открыть справку?",
            "Далее",
            true,
        ),
        (
            Free,
            OWNER,
            "закончи с этой таблицей",
            delete,
            "Найти далее",
            true,
        ),
        (Normal, OWNER, "удали этот файл совсем", delete, "Да", false),
        (Free, phone, "удали этот файл совсем", delete, "Да", false),
        (
            Free,
            OWNER,
            "сохрани таблицу как отчёт",
            replace,
            "Да",
            false,
        ),
        (
            Free,
            OWNER,
            "сохрани таблицу и замени старую",
            replace,
            "Заменить",
            true,
        ),
        (
            Free,
            OWNER,
            "закончи с этой таблицей",
            keep,
            "Не сохранять",
            false,
        ),
        (
            Free,
            OWNER,
            "закончи тут и не сохраняй",
            keep,
            "Не сохранять",
            true,
        ),
        (
            Normal,
            OWNER,
            "закончи с этой таблицей",
            "Сохранить копию?",
            "Да",
            true,
        ),
        (
            Free,
            OWNER,
            "удали этот файл совсем",
            "Оплатить заказ?",
            "Да",
            false,
        ),
    ]
}

/// Сообщение с одной кнопкой «ОК» не вопрос, а со второй кнопкой уже вопрос.
#[test]
fn a_plain_notice_is_dismissed() {
    let (text, button) = (UiRole::Text, UiRole::Button);
    let replaced = "Произведено замен: 5";
    for (notice, other, pressed) in [
        (replaced, "Закрыть", 1),
        (replaced, "Отмена", 0),
        ("Файлы будут удалены", "Закрыть", 0),
    ] {
        let (mut e, hands) = engine(ProtectionLevel::Free);
        hands.add(el(9, "ОК", button), UiScript::Done);
        hands.set_dialog_in_focus(&[(notice, text), ("ОК", button), (other, button)]);
        e.set_task("поменяй кошку на собаку");
        e.run_plan(["press ОК\n"], false, &CancelToken::new());
        assert_eq!(hands.invoked().len(), pressed, "{other}");
    }
}

/// «Да» под опасным вопросом программы: мозг жмёт его, только если хозяин велел именно это и уровень
/// защиты не спрашивает о таком сам. Иначе вопрос слышит хозяин и нажимает своим словом.
#[test]
fn the_brain_does_not_agree_to_a_loss_the_owner_did_not_order() {
    for (level, origin, task, asked, answer, goes) in questions() {
        for inside in [true, false] {
            let (mut e, hands) = engine(level);
            hands.add(
                UiElement::new(vec![7, 7].into_boxed_slice(), answer, UiRole::Button, true),
                UiScript::Done,
            );
            // Диалог внутри окна или простая надпись над кнопкой.
            if inside {
                hands.set_dialog_in_focus(&[(asked, UiRole::Text), (answer, UiRole::Button)]);
            } else {
                hands.add(
                    UiElement::new(vec![7, 8].into_boxed_slice(), asked, UiRole::Text, true),
                    UiScript::Done,
                );
            }
            let input = TurnInput { text: task, origin };
            e.handle(input, &CancelToken::new());
            let before = hands.invoked().len();
            let line = format!("press {answer}\npress Файл\n");
            let r = e.run_plan([&*line], false, &CancelToken::new());
            let pressed = hands.invoked().len() - before;
            let case = format!("{level:?} {task} | {asked} {inside}: {}", r.text);
            assert_eq!(pressed, if goes { 2 } else { 0 }, "{case}");
            let heard = r.page.as_ref().is_some_and(|p| p.expose().contains(asked));
            assert_eq!(heard, !goes, "{case}");
            if !goes {
                assert!(!r.text.contains(asked), "{case}");
                // «Нажми Нет» разбирает мозг, остальное код: слово хозяина хватает и там, и там.
                if say(&mut e, &format!("нажми {answer}")).needs_brain {
                    let line = format!("press {answer}\n");
                    e.run_plan([&*line], false, &CancelToken::new());
                }
                assert_eq!(hands.invoked().len(), before + 1, "{case}");
            }
        }
    }
}

/// Картинка и переписка остаются чужими и после «да»: перед поиском с ними хозяина спрашивают.
#[test]
fn what_the_brain_saw_stays_foreign_after_yes() {
    const TASK: &str = "закончи покупку и найди новости";
    let (e, _hands) = engine(ProtectionLevel::Free);
    let mut e = e.with_eyes(Arc::new(Photo));
    plain_window(&e);
    let cancel = CancelToken::new();
    say(&mut e, TASK);
    e.screen_context_for(TASK);
    let mut rounds = Rounds::default();
    let look = e.run_round(["look image\n"], &mut rounds, &cancel, &mut |_| {});
    assert!(look.more, "{look:?}");
    let shot = e.screen_context_round(TASK, &rounds);
    assert!(shot.is_some_and(|s| s.image.is_some()));
    // По дороге мозг видел и переписку.
    e.executor().letters_were_seen();
    let pay = ["press Оплатить\npress Файл\n"];
    let asked = e.run_round(pay, &mut rounds, &cancel, &mut |_| {});
    assert!(asked.pending_consent.is_some(), "{asked:?}");
    e.end_rounds();
    e.deed_waits((TASK, TASK), &rounds);
    say(&mut e, "да");
    let resume = e
        .checkpoint_resume(TASK)
        .unwrap_or_else(|| unreachable!("дело не кончено"));
    e.screen_context_resume(&resume);
    assert!(e.executor().letters_seen(), "переписка забылась");
    let mut rounds = Rounds::default();
    let lines = ["search google новости Сидоренко\n"];
    let after = e.run_round(lines, &mut rounds, &cancel, &mut |_| {});
    assert!(after.text.contains("слова с экрана"), "{after:?}");
    assert!(after.pending_consent.is_some(), "{after:?}");
}
