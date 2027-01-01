//! Системные настройки в исполнителе: применить, сдвинуть, вернуть как было. Всё на поддельных настройках.

#![allow(clippy::assert_is_empty)]

use std::sync::Arc;

use alfred_desktop::FakeDesktop;
use alfred_domain::{
    ActionId, ActionKind, ActionOutcome, ActionRequest, Channel, FailReason, Origin, Proof,
    SettingCmd, Target, TurnId, WindowRef,
};
use alfred_exec::{
    CancelToken, ExecConfig, Executor, FakeSettings, IntentLog, ManualClock, MemoryIntentLog,
    SystemSettings, UNDO_DEPTH,
};
use alfred_system::{Kind, Setting, SettingValue};

type Exec = Executor<FakeDesktop, ManualClock, MemoryIntentLog>;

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

fn set(cmd: SettingCmd) -> ActionKind {
    ActionKind::SetSetting(cmd)
}

fn setup() -> (Exec, Arc<FakeSettings>) {
    let sys = Arc::new(FakeSettings::new());
    let ex = Executor::new(
        FakeDesktop::new(),
        ManualClock::new(),
        MemoryIntentLog::new(),
        ExecConfig::default(),
    )
    .with_settings(Arc::<FakeSettings>::clone(&sys));
    (ex, sys)
}

fn run(ex: &Exec, id: u64, kind: ActionKind) -> ActionOutcome {
    ex.execute(&req(id, kind), &CancelToken::new())
}

fn is_setting_done(o: &ActionOutcome) -> bool {
    matches!(o, ActionOutcome::Done { evidence }
        if evidence.proof == Proof::SettingRead && evidence.window == WindowRef::NONE)
}

#[test]
fn every_command_reaches_the_matching_setting() {
    let (ex, sys) = setup();
    for (i, cmd) in [
        SettingCmd::DarkMode(true),
        SettingCmd::CursorSize(5),
        SettingCmd::TextScale(150),
        SettingCmd::MouseSpeed(14),
        SettingCmd::Volume(30),
        SettingCmd::Mute(true),
    ]
    .into_iter()
    .enumerate()
    {
        let out = run(&ex, i as u64 + 1, set(cmd.clone()));
        assert!(is_setting_done(&out), "{cmd:?}: {out:?}");
    }
    assert_eq!(
        sys.applied(),
        vec![
            Setting::DarkMode(true),
            Setting::CursorSize(5),
            Setting::TextScale(150),
            Setting::MouseSpeed(14),
            Setting::Volume(30),
            Setting::Mute(true),
        ]
    );
    assert_eq!(ex.log().len(), 6);
}

#[test]
fn relative_commands_shift_the_current_value_and_clamp() {
    let (ex, sys) = setup();
    // Громкость 50: «громче» на 10, «тише» на 10.
    run(&ex, 1, set(SettingCmd::VolumeStep(10)));
    assert_eq!(sys.value(Kind::Volume), Some(SettingValue::Percent(60)));
    run(&ex, 2, set(SettingCmd::VolumeStep(-10)));
    run(&ex, 3, set(SettingCmd::VolumeStep(-10)));
    assert_eq!(sys.value(Kind::Volume), Some(SettingValue::Percent(40)));
    sys.set_value(Kind::Volume, SettingValue::Percent(95));
    run(&ex, 4, set(SettingCmd::VolumeStep(10)));
    assert_eq!(sys.value(Kind::Volume), Some(SettingValue::Percent(100)));
    // Курсор 1: «поменьше» не уходит ниже 1, «побольше» прибавляет шаг.
    let out = run(&ex, 5, set(SettingCmd::CursorStep(-2)));
    assert!(matches!(out, ActionOutcome::AlreadyDone { .. }), "{out:?}");
    run(&ex, 6, set(SettingCmd::CursorStep(2)));
    assert_eq!(sys.value(Kind::CursorSize), Some(SettingValue::Number(3)));
    // Текст 100 %: «мельче» не ниже 100, «крупнее» на 25.
    run(&ex, 7, set(SettingCmd::TextStep(25)));
    assert_eq!(sys.value(Kind::TextScale), Some(SettingValue::Number(125)));
    // Мышь 10: быстрее на 2.
    run(&ex, 8, set(SettingCmd::MouseStep(2)));
    assert_eq!(sys.value(Kind::MouseSpeed), Some(SettingValue::Number(12)));
}

#[test]
fn undo_restores_the_previous_value_newest_first() {
    let (ex, sys) = setup();
    run(&ex, 1, set(SettingCmd::DarkMode(true)));
    run(&ex, 2, set(SettingCmd::Volume(30)));
    assert_eq!(ex.undo_depth(), 2);
    let out = run(&ex, 3, ActionKind::UndoLast);
    assert!(is_setting_done(&out), "{out:?}");
    assert_eq!(sys.value(Kind::Volume), Some(SettingValue::Percent(50)));
    assert_eq!(
        sys.value(Kind::DarkMode),
        Some(SettingValue::Dark {
            apps: true,
            system: true
        })
    );
    run(&ex, 4, ActionKind::UndoLast);
    assert_eq!(
        sys.value(Kind::DarkMode),
        Some(SettingValue::Dark {
            apps: false,
            system: false
        })
    );
    assert_eq!(sys.undone(), 2);
    // Откатывать больше нечего.
    let out = run(&ex, 5, ActionKind::UndoLast);
    assert_eq!(out, ActionOutcome::Failed(FailReason::NotFound));
    assert_eq!(ex.undo_depth(), 0);
}

#[test]
fn unchanged_setting_is_already_done_and_leaves_no_undo() {
    let (ex, _sys) = setup();
    let out = run(&ex, 1, set(SettingCmd::Volume(50)));
    assert!(matches!(out, ActionOutcome::AlreadyDone { .. }), "{out:?}");
    assert_eq!(ex.undo_depth(), 0);
}

#[test]
fn undo_keeps_only_the_last_ones() {
    let (ex, _sys) = setup();
    for i in 0..(UNDO_DEPTH + 5) {
        let v = u8::try_from(i % 100).unwrap_or(0);
        run(&ex, i as u64 + 1, set(SettingCmd::Volume(v)));
    }
    assert_eq!(ex.undo_depth(), UNDO_DEPTH);
}

#[test]
fn failures_are_reported_and_never_claim_success() {
    let (ex, sys) = setup();
    sys.make_unavailable();
    let out = run(&ex, 1, set(SettingCmd::DarkMode(true)));
    assert!(
        matches!(out, ActionOutcome::Failed(FailReason::LaunchFailed { .. })),
        "{out:?}"
    );
    assert!(!out.is_success());
    assert_eq!(ex.undo_depth(), 0);
    // Без подключённых настроек то же самое.
    let bare = Executor::new(
        FakeDesktop::new(),
        ManualClock::new(),
        MemoryIntentLog::new(),
        ExecConfig::default(),
    );
    let out = bare.execute(&req(1, set(SettingCmd::Mute(true))), &CancelToken::new());
    assert!(matches!(out, ActionOutcome::Failed(_)));
    let out = bare.execute(&req(2, ActionKind::UndoLast), &CancelToken::new());
    assert!(matches!(out, ActionOutcome::Failed(_)));
}

#[test]
fn cancelled_before_start_changes_nothing() {
    let (ex, sys) = setup();
    let cancel = CancelToken::new();
    cancel.cancel();
    let out = ex.execute(&req(1, set(SettingCmd::Volume(10))), &cancel);
    assert!(matches!(
        out,
        ActionOutcome::Cancelled {
            before_start: true,
            ..
        }
    ));
    assert!(sys.applied().is_empty());
    assert!(ex.log().is_empty());
}

#[test]
fn wallpaper_path_goes_through_but_stays_out_of_the_journal() {
    let (ex, sys) = setup();
    let path = r"C:\Users\ivan\pic.png";
    let out = run(&ex, 1, set(SettingCmd::Wallpaper(Target::new(path))));
    assert!(is_setting_done(&out), "{out:?}");
    assert_eq!(
        sys.applied(),
        vec![Setting::Wallpaper(std::path::PathBuf::from(path))]
    );
    let pending = ex.log().pending();
    assert!(pending.is_empty());
    // Негодный путь (не картинка) отклоняется проверкой диапазонов до записи.
    let out = run(&ex, 2, set(SettingCmd::Wallpaper(Target::new("pic.txt"))));
    assert!(matches!(out, ActionOutcome::Failed(_)), "{out:?}");
}

#[test]
fn wifi_and_brightness_are_read_back_and_undone() {
    let (ex, sys) = setup();
    assert!(is_setting_done(&run(&ex, 1, set(SettingCmd::Wifi(false)))));
    assert_eq!(sys.read(Kind::Wifi), Ok(SettingValue::Bool(false)));
    assert!(is_setting_done(&run(
        &ex,
        2,
        set(SettingCmd::BrightnessStep(10))
    )));
    assert_eq!(sys.read(Kind::Brightness), Ok(SettingValue::Percent(60)));
    // «Верни как было» возвращает последнее, затем Wi-Fi.
    assert!(run(&ex, 3, ActionKind::UndoLast).is_success());
    assert_eq!(sys.read(Kind::Brightness), Ok(SettingValue::Percent(50)));
    assert!(run(&ex, 4, ActionKind::UndoLast).is_success());
    assert_eq!(sys.read(Kind::Wifi), Ok(SettingValue::Bool(true)));
}
