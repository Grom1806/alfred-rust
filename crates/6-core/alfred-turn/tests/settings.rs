//! Системные настройки от фразы и строки плана до ответа: защита, ранний старт, «верни как было».

#![allow(clippy::assert_is_empty)]

use std::sync::Arc;

use alfred_desktop::{Desktop, FakeDesktop, FakeUiHands, UiElement, UiRole, UiScript};
use alfred_domain::{
    ActionOutcome, AppId, Channel, DenyReason, Origin, PolicyDecision, ProtectionLevel, SystemOp,
    TurnEvent,
};
use alfred_exec::{CancelToken, FakeSystem, ManualClock, MemoryIntentLog};
use alfred_system::{Kind, Setting, SettingValue};
use alfred_turn::{FakeSettings, FinalMode, TurnConfig, TurnEngine, TurnInput, TurnReply};

type Engine = TurnEngine<FakeDesktop, ManualClock, MemoryIntentLog>;

const OWNER: Origin = Origin::Owner {
    channel: Channel::Voice,
};

fn engine(level: ProtectionLevel) -> (Engine, Arc<FakeSettings>) {
    let sys = Arc::new(FakeSettings::new());
    let cfg = TurnConfig {
        protection: level,
        final_mode: FinalMode::AllClauses,
        ..TurnConfig::default()
    };
    let e = TurnEngine::new(
        FakeDesktop::new(),
        ManualClock::new(),
        MemoryIntentLog::new(),
        cfg,
    )
    .with_settings(Arc::<FakeSettings>::clone(&sys));
    (e, sys)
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

#[test]
fn each_phrase_changes_the_matching_setting_and_answers_briefly() {
    let (mut e, sys) = engine(ProtectionLevel::Normal);
    for (phrase, reply) in [
        ("включи тёмную тему", "Тёмная тема."),
        ("громкость 30", "Громкость 30."),
        ("курсор побольше", "Курсор больше."),
        ("размер курсора 7", "Курсор 7."),
        ("текст крупнее", "Текст крупнее."),
        ("мышь быстрее", "Мышь быстрее."),
        ("выключи звук", "Звук выключен."),
        ("светлая тема", "Светлая тема."),
        ("громче", "Громче."),
    ] {
        let r = say(&mut e, phrase);
        assert!(r.text.starts_with(reply), "{phrase}: {}", r.text);
        assert!(!r.needs_brain, "{phrase}");
    }
    assert_eq!(
        sys.applied(),
        vec![
            Setting::DarkMode(true),
            Setting::Volume(30),
            Setting::CursorSize(3),
            Setting::CursorSize(7),
            Setting::TextScale(125),
            Setting::MouseSpeed(12),
            Setting::Mute(true),
            Setting::DarkMode(false),
            Setting::Volume(40),
            // «Громче» при выключенном звуке включает и звук.
            Setting::Mute(false),
        ]
    );
    say(&mut e, "верни как было");
    assert_eq!(sys.value(Kind::Volume), Some(SettingValue::Percent(30)));
    assert_eq!(sys.value(Kind::Mute), Some(SettingValue::Bool(true)));
}

#[test]
fn undo_phrase_restores_the_last_setting() {
    let (mut e, sys) = engine(ProtectionLevel::Normal);
    say(&mut e, "громкость 30");
    assert_eq!(sys.value(Kind::Volume), Some(SettingValue::Percent(30)));
    let r = say(&mut e, "верни как было");
    assert_eq!(r.text, "Вернул как было.");
    assert_eq!(sys.value(Kind::Volume), Some(SettingValue::Percent(50)));
    let r = say(&mut e, "верни как было");
    assert_eq!(r.text, "Возвращать нечего.");
}

/// Нажатая кнопка сама не откатывается: «вернул как было» о такой просьбе было бы неправдой, а
/// сделанное до неё другой просьбой хозяин вернуть не просил.
#[test]
fn a_pressed_button_is_never_reported_as_taken_back() {
    let with_button = || {
        let sys = Arc::new(FakeSettings::new());
        let d = FakeDesktop::new();
        d.set_foreground(d.add_window(
            AppId::new("notepad").unwrap_or_else(|| unreachable!("имя в тесте верное")),
        ));
        let hands = FakeUiHands::new();
        let button = UiElement::new(vec![7, 1].into(), "Далее", UiRole::Button, true);
        hands.add(button, UiScript::Done);
        let cfg = TurnConfig {
            final_mode: FinalMode::AllClauses,
            ..TurnConfig::default()
        };
        let e = TurnEngine::new(d, ManualClock::new(), MemoryIntentLog::new(), cfg)
            .with_settings(Arc::<FakeSettings>::clone(&sys))
            .with_hands(Arc::new(hands));
        (e, sys)
    };
    for back in ["верни как было", "не так, верни как было"] {
        let (mut e, sys) = with_button();
        let r = say(&mut e, "громкость 30 и нажми далее");
        assert!(r.text.contains("Нажал"), "{}", r.text);
        let r = say(&mut e, back);
        assert!(
            r.text.contains("само не откатывается"),
            "{back}: {}",
            r.text
        );
        assert_eq!(sys.value(Kind::Volume), Some(SettingValue::Percent(50)));
    }
    let (mut e, sys) = with_button();
    say(&mut e, "громкость 30");
    say(&mut e, "нажми далее");
    let r = say(&mut e, "верни как было");
    assert!(r.text.starts_with("Не удалось вернуть"), "{}", r.text);
    assert_eq!(sys.value(Kind::Volume), Some(SettingValue::Percent(30)));
}

#[test]
fn settings_are_allowed_at_every_level_without_asking() {
    for level in [
        ProtectionLevel::Careful,
        ProtectionLevel::Normal,
        ProtectionLevel::Free,
    ] {
        let (mut e, sys) = engine(level);
        let r = say(&mut e, "включи тёмную тему");
        assert_eq!(r.text, "Тёмная тема.", "{level:?}");
        assert!(r.pending_consent.is_none());
        assert_eq!(sys.applied().len(), 1);
    }
}

#[test]
fn without_settings_wired_the_answer_is_an_honest_failure() {
    let mut e = TurnEngine::new(
        FakeDesktop::new(),
        ManualClock::new(),
        MemoryIntentLog::new(),
        TurnConfig::default(),
    );
    let r = say(&mut e, "громче");
    assert_eq!(r.text, "Не удалось поменять настройку.");
}

#[test]
fn only_volume_starts_early_on_a_partial_phrase() {
    let c = CancelToken::new();
    let (mut e, sys) = engine(ProtectionLevel::Normal);
    // Тема ждёт конца фразы, как бы устойчиво ни звучал кусок.
    for _ in 0..3 {
        assert_eq!(e.handle_partial("включи тёмную тему", OWNER, &c), []);
    }
    assert!(sys.applied().is_empty());
    // Звук стартует рано: второй одинаковый кусок подряд, затем финал берёт готовый итог.
    e.handle_partial("громкость 30", OWNER, &c);
    let events = e.handle_partial("громкость 30", OWNER, &c);
    assert!(matches!(
        events.last(),
        Some(TurnEvent::Outcome {
            outcome: ActionOutcome::Done { .. },
            ..
        })
    ));
    assert_eq!(sys.applied(), vec![Setting::Volume(30)]);
    let r = say(&mut e, "громкость 30");
    assert_eq!(r.text, "Громкость 30.");
    assert_eq!(sys.applied().len(), 1, "второй раз не ставили");
}

#[test]
fn foreign_origin_is_denied_and_changes_nothing() {
    let (mut e, sys) = engine(ProtectionLevel::Free);
    let foreign = Origin::Model { foreign_seen: true };
    let r = e.run_plan(
        ["set dark on\n", "set volume 5\n", "undo\n"],
        true,
        &CancelToken::new(),
    );
    assert!(sys.applied().is_empty());
    assert!(r.text.contains("чужого текста"), "{}", r.text);
    assert!(r.events.iter().any(|ev| matches!(
        ev,
        TurnEvent::Policy {
            decision: PolicyDecision::Deny(DenyReason::ForeignOrigin),
            ..
        }
    )));
    // Тот же запрос голосом хозяина проходит.
    assert!(!foreign.speaks_for_owner());
    let r = say(&mut e, "включи тёмную тему");
    assert_eq!(r.text, "Тёмная тема.");
}

#[test]
fn plan_lines_set_dark_set_volume_and_undo() {
    let (mut e, sys) = engine(ProtectionLevel::Normal);
    let r = e.run_plan(
        ["set dark on\nset volume 30\nundo\ndone\n"],
        false,
        &CancelToken::new(),
    );
    assert_eq!(r.text, "Тёмная тема. Громкость 30. Вернул как было.");
    assert_eq!(
        sys.value(Kind::Volume),
        Some(SettingValue::Percent(50)),
        "undo откатил громкость"
    );
    assert_eq!(
        sys.value(Kind::DarkMode),
        Some(SettingValue::Dark {
            apps: true,
            system: true
        })
    );
}

#[test]
fn a_bigger_font_over_a_document_is_about_the_document() {
    let (mut e, sys) = engine(ProtectionLevel::Normal);
    let desk = e.executor().desktop();
    // «Запиши» перед Блокнотом — на лист; «запомни» — в память.
    let Some(notepad) = alfred_domain::AppId::new("notepad") else {
        return;
    };
    let paper = desk.add_window(notepad);
    desk.set_foreground(paper);
    assert!(say(&mut e, "запиши купить лампочки").needs_brain);
    assert!(!say(&mut e, "запомни купить лампочки").needs_brain);
    let desk = e.executor().desktop();
    let Some(excel) = alfred_domain::AppId::new("excel") else {
        return;
    };
    let window = desk.add_window(excel);
    desk.set_foreground(window);
    assert!(say(&mut e, "сделай шрифт побольше").needs_brain);
    // Незнакомый редактор, курсор в тексте: шрифт тоже его, а не всей Windows.
    let hands = std::sync::Arc::new(alfred_desktop::FakeUiHands::new());
    hands.set_focused_element("", alfred_desktop::UiRole::Document);
    let mut e = e.with_hands(hands);
    let desk = e.executor().desktop();
    let Some(editor) = alfred_domain::AppId::new("some-editor") else {
        return;
    };
    let text = desk.add_window(editor);
    desk.set_exe(text, "some-editor.exe")
        .set_title(text, "Письмо");
    desk.set_foreground(text);
    assert!(say(&mut e, "сделай шрифт побольше").needs_brain);
    assert!(say(&mut e, "запиши купить лампочки").needs_brain);
    let desk = e.executor().desktop();
    desk.set_foreground(window);
    e.executor().desktop().set_title(window, "Море.jpg");
    assert!(say(&mut e, "прибавь яркость").needs_brain);
    // Страница в браузере: крупнее станет она, это её команда.
    let Some(chrome) = alfred_domain::AppId::new("chrome") else {
        return;
    };
    let desk = e.executor().desktop();
    let page = desk.add_window(chrome);
    desk.set_exe(page, "chrome.exe").set_title(page, "Статья");
    desk.set_foreground(page);
    let reply = say(&mut e, "сделай шрифт побольше");
    assert!(
        reply.events.iter().any(|e| matches!(e,
            alfred_domain::TurnEvent::Intent { kind: alfred_domain::ActionKind::AppCommand { cmd }, .. }
                if &*cmd.command == "zoom_in")),
        "{}",
        reply.text
    );
    assert!(sys.applied().is_empty());
    assert!(!say(&mut e, "сделай текст на экране крупнее").needs_brain);
}

/// Время и число по часам хозяина говорит код; о чужих часах и сроках спрашивают мозг.
#[test]
fn the_time_and_the_date_need_no_brain() {
    let (e, _) = engine(ProtectionLevel::Normal);
    let mut e = e.with_tasks(std::sync::Arc::new(alfred_exec::FakeTasks::new()));
    for (phrase, answer) in [
        ("сколько времени", "Сейчас 10:00."),
        ("какое сегодня число", "Сегодня среда, 23 декабря."),
        ("какой завтра день недели", "Завтра четверг, 24 декабря."),
    ] {
        let reply = say(&mut e, phrase);
        assert_eq!((&*reply.text, reply.needs_brain), (answer, false));
    }
    assert!(say(&mut e, "сколько времени в Токио").needs_brain);
}

/// Голое «дальше» про видео только сразу после «паузы»; следующее видео назад не отматывается.
#[test]
fn go_on_is_about_the_player_only_after_a_pause() {
    let (mut e, sys) = engine(ProtectionLevel::Normal);
    assert!(say(&mut e, "дальше").needs_brain);
    assert_eq!(say(&mut e, "пауза").text, "Поставил на паузу.");
    assert_eq!(say(&mut e, "дальше").text, "Продолжаю.");
    assert_eq!(sys.value(Kind::Playing), Some(SettingValue::Bool(true)));
    assert!(say(&mut e, "дальше").needs_brain);
    // Хозяин продолжил сам: «дальше» опять не о плеере.
    say(&mut e, "пауза");
    sys.set_value(Kind::Playing, SettingValue::Bool(true));
    assert!(say(&mut e, "дальше").needs_brain);

    assert_eq!(
        say(&mut e, "переключи на наушники").text,
        "Звук в наушниках."
    );
    assert_eq!(say(&mut e, "следующее видео").text, "Включил следующее.");
    let undone = sys.undone();
    say(&mut e, "верни как было");
    assert_eq!(sys.undone(), undone);
}

/// «Прибавь» это громкость, а сразу после яркости яркость.
#[test]
fn a_bare_more_goes_on_with_the_last_dial() {
    let (mut e, sys) = engine(ProtectionLevel::Normal);
    say(&mut e, "громкость 30");
    say(&mut e, "прибавь");
    assert_eq!(sys.value(Kind::Volume), Some(SettingValue::Percent(40)));
    say(&mut e, "яркость 70");
    say(&mut e, "убавь");
    assert_eq!(sys.value(Kind::Brightness), Some(SettingValue::Percent(60)));
    say(&mut e, "убавь звук");
    say(&mut e, "убавь");
    assert_eq!(sys.value(Kind::Volume), Some(SettingValue::Percent(20)));
}

/// Выключенное на время включится само, а микрофон гаснет только чужим программам.
#[test]
fn silence_for_a_while_is_now_and_a_planned_return() {
    use alfred_domain::{WaitThen, WaitUntil};
    let (e, sys) = engine(ProtectionLevel::Normal);
    let tasks = Arc::new(alfred_exec::FakeTasks::new());
    let mut e = e.with_tasks(Arc::<alfred_exec::FakeTasks>::clone(&tasks));
    let r = say(&mut e, "выключи звук на пять минут");
    assert!(!r.needs_brain, "{}", r.text);
    assert_eq!(sys.value(Kind::Mute), Some(SettingValue::Bool(true)));
    let back = tasks.waiting();
    assert_eq!(back.len(), 1, "{}", r.text);
    assert_eq!(back[0].until, WaitUntil::After { secs: 300 });
    assert!(matches!(&back[0].then, Some(WaitThen::Ask(ask)) if ask.as_str() == "включи звук"));

    let r = say(&mut e, "выключи микрофон");
    assert_eq!(
        r.text,
        "Микрофон выключил остальным программам, а сам вас слышу."
    );
    assert_eq!(sys.value(Kind::Mic), Some(SettingValue::Bool(false)));
}

/// Секундомеру служба дел не нужна.
#[test]
fn the_stopwatch_needs_no_brain_and_no_tasks() {
    let (mut e, _) = engine(ProtectionLevel::Normal);
    say(&mut e, "запусти секундомер");
    let shown = say(&mut e, "сколько на секундомере").text;
    assert_eq!(shown, "На секундомере 0 секунд.");
}

/// Из «сверни всё, кроме хрома, и …» слово «кроме» не теряется: названное возвращается вперёд, и
/// следующая просьба тоже делается.
#[test]
fn everything_but_one_is_minimized_and_the_next_request_is_done() {
    let (e, sys) = engine(ProtectionLevel::Normal);
    let system = Arc::new(FakeSystem::new());
    let mut e = e.with_system(Arc::<FakeSystem>::clone(&system));
    let desktop = e.executor().desktop();
    let app = |name| AppId::new(name).unwrap_or_else(|| unreachable!("имя в тесте верное"));
    let chrome = desktop.add_window(app("chrome"));
    desktop.add_window(app("notepad"));
    let r = say(&mut e, "сверни всё кроме хрома и сделай экран темнее");
    assert_eq!((r.needs_brain, &r.tail), (false, &None), "{r:?}");
    assert_eq!(system.ops(), [SystemOp::ShowDesktop]);
    assert_eq!(e.executor().desktop().foreground(), Ok(Some(chrome)));
    assert!(
        matches!(sys.applied()[..], [Setting::Brightness(_)]),
        "{:?}",
        sys.applied()
    );
}

/// 25.12: «включи ночной свет» кончалось словами «Переключить нужно там», а остальное терялось.
#[test]
fn a_switch_on_a_settings_page_is_left_to_the_brain() {
    let (e, _) = engine(ProtectionLevel::Normal);
    let system = Arc::new(FakeSystem::new());
    let mut e = e.with_system(Arc::<FakeSystem>::clone(&system));
    for (phrase, switch) in [
        ("включи ночной свет", true),
        ("включи режим не беспокоить и поставь таймер на час", true),
        ("открой настройки звука", false),
    ] {
        let r = say(&mut e, phrase);
        assert!(r.text.starts_with("Открываю настройки"), "{}", r.text);
        assert_eq!(r.for_brain(phrase), switch.then_some(phrase), "{phrase}");
        let screen = e.screen_context_for(phrase).full;
        let told = screen.contains("Nothing is switched yet");
        assert_eq!(told, switch, "{phrase}: {screen}");
    }
    assert_eq!(system.ops().len(), 3);
}

/// 25.12, сравнение со старым: на «сделай вдвое тише» мозг просил назвать нынешнюю громкость.
#[test]
fn the_brain_sees_how_loud_it_is_only_when_he_speaks_of_it() {
    let (mut e, _) = engine(ProtectionLevel::Free);
    let seen = e.screen_context_for("допиши строку и сделай вдвое тише");
    for text in [&seen.full, &seen.redacted] {
        assert!(text.contains("сейчас стоит: громкость 50"), "{text}");
        assert!(!text.contains("яркость"), "{text}");
    }
    let other = e.screen_context_for("допиши строку в список").full;
    assert!(!other.contains("громкость"), "{other}");
}

/// 25.12: «в двадцать минут восьмого вечера» мозг поставил на 19:40.
#[test]
fn an_hour_he_told_by_minutes_reaches_the_brain_in_digits() {
    let (mut e, _) = engine(ProtectionLevel::Free);
    let wish = "напомни послезавтра в двадцать минут восьмого вечера полить кактус и открой пейнт";
    let seen = e.screen_context_for(wish);
    for text in [&seen.full, &seen.redacted] {
        assert!(text.contains("час в его просьбе: 19:20"), "{text}");
    }
}
