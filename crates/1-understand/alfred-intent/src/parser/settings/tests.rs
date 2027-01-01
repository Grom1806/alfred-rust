//! Тесты разбора настроек.

use super::*;

fn cmd(text: &str) -> Option<ActionKind> {
    Parser::default().parse(text).map(|p| p.kind)
}

#[allow(clippy::unnecessary_wraps)]
fn set(c: SettingCmd) -> Option<ActionKind> {
    Some(ActionKind::SetSetting(c))
}

#[test]
fn theme_phrases() {
    for t in [
        "включи тёмную тему",
        "Включи темную тему",
        "тёмная тема",
        "включи тёмный режим",
        "Альфред, включи тёмную тему, пожалуйста",
        "выключи светлую тему",
        "смени тему на тёмную",
    ] {
        assert_eq!(cmd(t), set(SettingCmd::DarkMode(true)), "{t}");
    }
    for t in [
        "светлая тема",
        "включи светлую тему",
        "выключи тёмную тему",
        "поставь светлую тему",
    ] {
        assert_eq!(cmd(t), set(SettingCmd::DarkMode(false)), "{t}");
    }
}

#[test]
fn cursor_text_mouse_phrases() {
    assert_eq!(
        cmd("курсор побольше"),
        set(SettingCmd::CursorStep(CURSOR_STEP))
    );
    assert_eq!(
        cmd("сделай курсор поменьше"),
        set(SettingCmd::CursorStep(-CURSOR_STEP))
    );
    assert_eq!(cmd("размер курсора 5"), set(SettingCmd::CursorSize(5)));
    assert_eq!(cmd("размер курсора пять"), set(SettingCmd::CursorSize(5)));
    assert_eq!(cmd("текст крупнее"), set(SettingCmd::TextStep(TEXT_STEP)));
    assert_eq!(cmd("шрифт мельче"), set(SettingCmd::TextStep(-TEXT_STEP)));
    assert_eq!(
        cmd("масштаб текста сто пятьдесят"),
        set(SettingCmd::TextScale(150))
    );
    assert_eq!(cmd("мышь быстрее"), set(SettingCmd::MouseStep(MOUSE_STEP)));
    assert_eq!(
        cmd("мышь медленнее"),
        set(SettingCmd::MouseStep(-MOUSE_STEP))
    );
    assert_eq!(cmd("скорость мыши 12"), set(SettingCmd::MouseSpeed(12)));
}

#[test]
fn sound_phrases() {
    assert_eq!(cmd("громче"), set(SettingCmd::VolumeStep(VOLUME_STEP)));
    assert_eq!(
        cmd("сделай погромче"),
        set(SettingCmd::VolumeStep(VOLUME_STEP))
    );
    assert_eq!(cmd("тише"), set(SettingCmd::VolumeStep(-VOLUME_STEP)));
    assert_eq!(
        cmd("звук потише"),
        set(SettingCmd::VolumeStep(-VOLUME_STEP))
    );
    assert_eq!(cmd("громкость 30"), set(SettingCmd::Volume(30)));
    assert_eq!(cmd("громкость на максимум"), set(SettingCmd::Volume(100)));
    assert_eq!(cmd("сделай звук на полную"), set(SettingCmd::Volume(100)));
    assert_eq!(cmd("звук на половину"), set(SettingCmd::Volume(50)));
    // Еле слышно, а не тишина: для тишины есть «выключи звук».
    assert_eq!(cmd("громкость на минимум"), set(SettingCmd::Volume(5)));
    assert_eq!(cmd("громкость 30%"), set(SettingCmd::Volume(30)));
    // «На двадцать» это сдвиг, «до двадцати» само значение.
    assert_eq!(
        cmd("прибавь звук"),
        set(SettingCmd::VolumeStep(VOLUME_STEP))
    );
    assert_eq!(
        cmd("убавь громкость на двадцать"),
        set(SettingCmd::VolumeStep(-20))
    );
    assert_eq!(
        cmd("убавь громкость до двадцати"),
        set(SettingCmd::Volume(20))
    );
    assert_eq!(
        cmd("намного тише"),
        set(SettingCmd::VolumeStep(-2 * VOLUME_STEP))
    );
    assert_eq!(
        cmd("поставь громкость на тридцать"),
        set(SettingCmd::Volume(30))
    );
    assert_eq!(cmd("громкость сто"), set(SettingCmd::Volume(100)));
    assert_eq!(cmd("выключи звук"), set(SettingCmd::Mute(true)));
    assert_eq!(cmd("включи звук"), set(SettingCmd::Mute(false)));
}

#[test]
fn undo_phrases() {
    for t in [
        "верни как было",
        "Альфред, верни как было",
        "верни назад",
        "откати",
    ] {
        assert_eq!(cmd(t), Some(ActionKind::UndoLast), "{t}");
    }
}

#[test]
fn fuzzy_hearing_errors_still_parse() {
    assert_eq!(cmd("включи тёмную темуу"), set(SettingCmd::DarkMode(true)));
    assert_eq!(cmd("громкасть 30"), set(SettingCmd::Volume(30)));
    assert_eq!(
        cmd("курсор побольшэ"),
        set(SettingCmd::CursorStep(CURSOR_STEP))
    );
    let p = Parser::default().parse("громкасть 30");
    assert!(p.is_some_and(|p| p.confidence >= 0.8));
    let exact = Parser::default().parse("громкость 30");
    assert!(exact.is_some_and(|p| (p.confidence - 1.0).abs() < f32::EPSILON));
}

#[test]
fn continuation_after_a_setting_is_kept() {
    let mut parser = Parser::default();
    let p = parser.parse("сделай громче и открой блокнот");
    assert_eq!(
        p.as_ref().map(|p| p.kind.clone()),
        set(SettingCmd::VolumeStep(VOLUME_STEP))
    );
    assert_eq!(p.and_then(|p| p.tail), Some("открой блокнот"));
}

#[test]
fn not_settings_stay_unparsed() {
    for t in [
        "громче музыку",
        "громкость 300",
        "курсор 20",
        "размер курсора",
        "тёмная и светлая тема",
        "курсор побольше и поменьше",
        "тема",
        "звук",
        "верни 5",
        "как дела",
        "текст привет",
        "громоздкий шкаф",
        "включи свет",
        "тёмная",
        "светлая",
    ] {
        assert_eq!(cmd(t), None, "{t}");
    }
}

#[test]
fn apps_keep_priority_over_settings() {
    assert!(matches!(
        cmd("открой блокнот"),
        Some(ActionKind::OpenApp { .. })
    ));
    assert!(matches!(
        cmd("выключи блокнот"),
        Some(ActionKind::CloseApp { .. })
    ));
}
