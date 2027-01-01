#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use super::*;
use crate::allow;

#[test]
fn ranges_are_validated() {
    assert!(Setting::CursorSize(0).validate().is_err());
    assert!(Setting::CursorSize(15).validate().is_ok());
    assert!(Setting::TextScale(99).validate().is_err());
    assert!(Setting::TextScale(225).validate().is_ok());
    assert!(Setting::MouseSpeed(21).validate().is_err());
    assert!(Setting::MouseSpeed(1).validate().is_ok());
    assert!(Setting::Volume(101).validate().is_err());
    assert!(Setting::Volume(100).validate().is_ok());
}

#[test]
fn clamping_constructors() {
    assert_eq!(Setting::cursor_size_clamped(99), Setting::CursorSize(15));
    assert_eq!(Setting::text_scale_clamped(10), Setting::TextScale(100));
    assert_eq!(Setting::mouse_speed_clamped(0), Setting::MouseSpeed(1));
    assert_eq!(Setting::volume_clamped(500), Setting::Volume(100));
}

#[test]
fn wallpaper_path_checks() {
    assert!(
        Setting::Wallpaper(PathBuf::from(r"C:\a\b.JPG"))
            .validate()
            .is_ok()
    );
    assert!(
        Setting::Wallpaper(PathBuf::from("b.png"))
            .validate()
            .is_err()
    );
    assert!(
        Setting::Wallpaper(PathBuf::from(r"C:\a\b.exe"))
            .validate()
            .is_err()
    );
}

#[test]
fn all_settings_reversible_and_dont_change_data() {
    for s in [
        Setting::DarkMode(true),
        Setting::Mute(true),
        Setting::Volume(1),
    ] {
        assert_eq!(s.reversibility(), alfred_domain::Reversibility::Reversible);
        assert!(!s.changes_data());
    }
}

#[test]
fn undo_serializes() {
    let u = Undo {
        kind: Kind::Wallpaper,
        previous: SettingValue::Path(PathBuf::from(r"C:\w.png")),
        set: SettingValue::Path(PathBuf::from(r"C:\new.png")),
    };
    let j = serde_json::to_string(&u).unwrap();
    assert_eq!(serde_json::from_str::<Undo>(&j).unwrap(), u);
}

#[test]
fn allowlist_is_hkcu_and_safe() {
    for t in allow::ALLOWED {
        let k = t.key.to_lowercase();
        for bad in ["defender", "policies", "firewall", "uac", "winlogon"] {
            assert!(!k.contains(bad), "{k}");
        }
    }
    assert!(!allow::is_allowed(
        r"SOFTWARE\Microsoft\Windows Defender",
        "x"
    ));
}

#[cfg(not(windows))]
#[test]
fn unavailable_off_windows() {
    assert_eq!(apply(&Setting::Mute(true)), Err(SystemError::Unavailable));
    assert_eq!(read(Kind::Volume), Err(SystemError::Unavailable));
    // Диапазон проверяется до «недоступно».
    assert!(matches!(
        apply(&Setting::Volume(200)),
        Err(SystemError::Invalid(_))
    ));
}
