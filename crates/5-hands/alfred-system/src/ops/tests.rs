#![allow(clippy::unwrap_used)]

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::*;
use crate::allow;
use crate::{CursorKind, Kind, Setting, SettingValue, Undo};

/// Поддельная система: реестр в словаре, журнал записей.
#[derive(Default)]
struct Fake {
    regs: RefCell<HashMap<(String, String), String>>,
    writes: RefCell<Vec<(String, String)>>,
    speed: RefCell<u32>,
    wall: RefCell<PathBuf>,
    vol: RefCell<u8>,
    mute: RefCell<bool>,
    broadcasts: RefCell<Vec<String>>,
    missing_files: bool,
    /// Громкость «залипает» и не принимает запись.
    stuck_volume: bool,
    /// Wi-Fi, Bluetooth и яркость (проценты).
    radios: RefCell<(bool, bool)>,
    bright: RefCell<u8>,
    playing: RefCell<bool>,
    track: RefCell<i32>,
    /// Последнее в списке: дальше листать некуда.
    last_track: bool,
    /// Секунда плеера; ролик длиной сто секунд.
    at: RefCell<u32>,
    out: RefCell<String>,
}

impl Os for Fake {
    fn reg_u32(&self, key: &str, name: &str) -> Res<Option<u32>> {
        Ok(self
            .regs
            .borrow()
            .get(&(key.into(), name.into()))
            .and_then(|v| v.parse().ok()))
    }
    fn reg_str(&self, key: &str, name: &str) -> Res<Option<String>> {
        Ok(self.regs.borrow().get(&(key.into(), name.into())).cloned())
    }
    fn reg_set_u32(&self, key: &str, name: &str, v: u32) -> Res<()> {
        self.writes.borrow_mut().push((key.into(), name.into()));
        self.regs
            .borrow_mut()
            .insert((key.into(), name.into()), v.to_string());
        Ok(())
    }
    fn reg_set_expand(&self, key: &str, name: &str, v: &str) -> Res<()> {
        self.writes.borrow_mut().push((key.into(), name.into()));
        self.regs
            .borrow_mut()
            .insert((key.into(), name.into()), v.into());
        Ok(())
    }
    fn broadcast(&self, area: &str) -> Res<()> {
        self.broadcasts.borrow_mut().push(area.into());
        Ok(())
    }
    fn reload_cursors(&self) -> Res<()> {
        Ok(())
    }
    fn mouse_speed(&self) -> Res<u32> {
        Ok(*self.speed.borrow())
    }
    fn set_mouse_speed(&self, v: u32) -> Res<()> {
        *self.speed.borrow_mut() = v;
        Ok(())
    }
    fn wallpaper(&self) -> Res<PathBuf> {
        Ok(self.wall.borrow().clone())
    }
    fn set_wallpaper(&self, p: &Path) -> Res<()> {
        *self.wall.borrow_mut() = p.to_path_buf();
        Ok(())
    }
    fn volume(&self) -> Res<u8> {
        Ok(*self.vol.borrow())
    }
    fn set_volume(&self, v: u8) -> Res<()> {
        if !self.stuck_volume {
            *self.vol.borrow_mut() = v;
        }
        Ok(())
    }
    fn muted(&self) -> Res<bool> {
        Ok(*self.mute.borrow())
    }
    fn set_muted(&self, m: bool) -> Res<()> {
        *self.mute.borrow_mut() = m;
        Ok(())
    }
    fn radio(&self, which: crate::setting::RadioKind) -> Res<bool> {
        let r = self.radios.borrow();
        Ok(match which {
            crate::setting::RadioKind::Wifi => r.0,
            crate::setting::RadioKind::Bluetooth => r.1,
        })
    }
    fn set_radio(&self, which: crate::setting::RadioKind, on: bool) -> Res<()> {
        let mut r = self.radios.borrow_mut();
        match which {
            crate::setting::RadioKind::Wifi => r.0 = on,
            crate::setting::RadioKind::Bluetooth => r.1 = on,
        }
        Ok(())
    }
    fn playing(&self) -> Res<bool> {
        Ok(*self.playing.borrow())
    }
    fn set_playing(&self, on: bool) -> Res<()> {
        *self.playing.borrow_mut() = on;
        Ok(())
    }
    fn track(&self) -> Res<String> {
        Ok(self.track.borrow().to_string())
    }
    fn skip(&self, next: bool) -> Res<()> {
        if !self.last_track {
            *self.track.borrow_mut() += if next { 1 } else { -1 };
        }
        Ok(())
    }
    fn place(&self) -> Res<u32> {
        Ok(*self.at.borrow())
    }
    fn seek(&self, to: Seek) -> Res<(u32, u32)> {
        let was = *self.at.borrow();
        let now = seek_target(to, was, 100)?;
        *self.at.borrow_mut() = now;
        Ok((was, now))
    }
    fn output(&self) -> Res<String> {
        Ok(self.out.borrow().clone())
    }
    fn outputs(&self) -> Res<Vec<OutputDevice>> {
        let dev = |id: &str, form| OutputDevice {
            id: id.into(),
            name: String::new(),
            form,
        };
        Ok(vec![
            dev("speakers", crate::sound::Form::Speakers),
            dev("head", crate::sound::Form::Headphones),
        ])
    }
    fn set_output(&self, id: &str) -> Res<()> {
        *self.out.borrow_mut() = id.into();
        Ok(())
    }
    fn mic(&self) -> Res<bool> {
        Ok(true)
    }
    fn set_mic(&self, _: bool) -> Res<()> {
        Ok(())
    }
    fn brightness(&self) -> Res<u8> {
        Ok(*self.bright.borrow())
    }
    fn set_brightness(&self, v: u8) -> Res<()> {
        *self.bright.borrow_mut() = v;
        Ok(())
    }
    fn file_exists(&self, _: &str) -> bool {
        !self.missing_files
    }
}

fn all_settings() -> Vec<Setting> {
    vec![
        Setting::DarkMode(true),
        Setting::CursorScheme(CursorKind::Large),
        Setting::CursorScheme(CursorKind::ExtraLarge),
        Setting::CursorScheme(CursorKind::Inverted),
        Setting::CursorSize(7),
        Setting::TextScale(150),
        Setting::MouseSpeed(12),
        Setting::Wallpaper(PathBuf::from(r"C:\Pics\a.png")),
        Setting::Volume(35),
        Setting::Mute(true),
    ]
}

#[test]
fn every_write_goes_through_the_allowlist() {
    let os = Fake::default();
    for s in all_settings() {
        apply(&os, &s).unwrap();
    }
    let writes = os.writes.borrow();
    assert!(!writes.is_empty());
    for (key, name) in writes.iter() {
        assert!(allow::is_allowed(key, name), "вне списка: {key}\\{name}");
    }
}

#[test]
fn guard_rejects_foreign_keys() {
    let os = Fake::default();
    let g = Guarded(&os);
    let bad = RegTarget {
        key: r"Software\Policies\Microsoft\Windows Defender",
        name: Some("DisableAntiSpyware"),
    };
    assert!(matches!(
        g.set_u32(&bad, "DisableAntiSpyware", 1),
        Err(SystemError::Forbidden(_))
    ));
    // Известный раздел, но чужое значение.
    assert!(matches!(
        g.set_u32(&allow::APPS_LIGHT, "SomethingElse", 1),
        Err(SystemError::Forbidden(_))
    ));
    assert!(os.writes.borrow().is_empty());
}

#[test]
fn apply_captures_previous_and_undo_restores() {
    let os = Fake::default();
    *os.speed.borrow_mut() = 10;
    let a = apply(&os, &Setting::MouseSpeed(15)).unwrap();
    assert_eq!(a.previous, SettingValue::Number(10));
    assert_eq!(a.now, SettingValue::Number(15));
    let json = serde_json::to_string(&a.undo).unwrap();
    let back: Undo = serde_json::from_str(&json).unwrap();
    undo(&os, &back).unwrap();
    assert_eq!(*os.speed.borrow(), 10);
}

#[test]
fn dark_mode_roundtrip_and_broadcast() {
    let os = Fake::default();
    let a = apply(&os, &Setting::DarkMode(true)).unwrap();
    assert_eq!(
        a.now,
        SettingValue::Dark {
            apps: true,
            system: true
        }
    );
    assert_eq!(
        *os.broadcasts.borrow(),
        vec!["ImmersiveColorSet".to_owned()]
    );
    undo(&os, &a.undo).unwrap();
    assert_eq!(
        read(&os, Kind::DarkMode).unwrap(),
        SettingValue::Dark {
            apps: false,
            system: false
        }
    );
}

#[test]
fn cursor_scheme_is_recognized_and_restored() {
    let os = Fake::default();
    let a = apply(&os, &Setting::CursorScheme(CursorKind::Large)).unwrap();
    assert_eq!(a.now.cursor_kind(), Some(CursorKind::Large));
    undo(&os, &a.undo).unwrap();
    assert_eq!(read(&os, Kind::Cursors).unwrap(), a.previous);
}

#[test]
fn readback_mismatch_is_an_error() {
    let os = Fake {
        stuck_volume: true,
        ..Fake::default()
    };
    assert!(matches!(
        apply(&os, &Setting::Volume(60)),
        Err(SystemError::Verify(_))
    ));
}

#[test]
fn missing_files_are_rejected_before_writing() {
    let os = Fake {
        missing_files: true,
        ..Fake::default()
    };
    assert!(apply(&os, &Setting::CursorScheme(CursorKind::Inverted)).is_err());
    assert!(apply(&os, &Setting::Wallpaper(PathBuf::from(r"C:\x.png"))).is_err());
    assert!(os.writes.borrow().is_empty());
}

#[test]
fn undo_with_wrong_value_type_is_rejected() {
    let os = Fake::default();
    let bad = Undo {
        kind: Kind::Mute,
        previous: SettingValue::Number(3),
        set: SettingValue::Bool(false),
    };
    assert_eq!(undo(&os, &bad), Err(SystemError::BadUndo));
}

#[test]
fn audit_undo_should_notice_owner_volume_change() {
    let os = Fake::default();
    os.set_volume(25).unwrap();
    let a = apply(&os, &Setting::Volume(35)).unwrap();
    os.set_volume(60).unwrap();
    let r = undo(&os, &a.undo);
    eprintln!(
        "audit settings: undo_ok={} final={}",
        r.is_ok(),
        os.volume().unwrap()
    );
    assert_eq!(os.volume().unwrap(), 60);
}

#[test]
fn radios_and_brightness_are_read_before_and_after_and_undone() {
    let os = Fake::default();
    *os.radios.borrow_mut() = (true, true);
    *os.bright.borrow_mut() = 40;
    let w = apply(&os, &Setting::Wifi(false)).unwrap();
    assert_eq!(w.previous, SettingValue::Bool(true));
    assert_eq!(w.now, SettingValue::Bool(false));
    let b = apply(&os, &Setting::Brightness(70)).unwrap();
    assert_eq!(
        (b.previous.clone(), b.now.clone()),
        (SettingValue::Percent(40), SettingValue::Percent(70))
    );
    assert!(apply(&os, &Setting::Brightness(101)).is_err());
    // Откат возвращает прежнее и сверяет, что хозяин не менял значение с тех пор.
    undo(&os, &w.undo).unwrap();
    assert!(os.radios.borrow().0);
    *os.bright.borrow_mut() = 10;
    assert_eq!(undo(&os, &b.undo), Err(SystemError::Changed));
}

#[test]
fn player_and_headphones_are_read_back_and_undone() {
    let os = Fake {
        playing: RefCell::new(true),
        out: RefCell::new("speakers".into()),
        ..Fake::default()
    };
    let paused = apply(&os, &Setting::Playing(false)).unwrap();
    assert!(!*os.playing.borrow());
    undo(&os, &paused.undo).unwrap();
    assert!(*os.playing.borrow());
    let head = apply(&os, &Setting::Output(alfred_domain::SoundOut::Headphones)).unwrap();
    assert_eq!(*os.out.borrow(), "head");
    undo(&os, &head.undo).unwrap();
    assert_eq!(*os.out.borrow(), "speakers");
    assert!(apply(&os, &Setting::Track(true)).is_ok());
    let end = Fake {
        last_track: true,
        ..Fake::default()
    };
    assert!(apply(&end, &Setting::Track(true)).is_err());
}

/// Перемотка не выходит за края ролика, а «верни» мотает на столько же обратно, хотя видео с тех
/// пор ушло дальше само.
#[test]
fn the_player_is_moved_within_the_video_and_back() {
    let os = Fake {
        at: RefCell::new(40),
        ..Fake::default()
    };
    let go = |to: Seek| apply(&os, &Setting::Seek(to)).map(|a| (a.now, a.undo));
    let place = |secs: u32| SettingValue::Number(secs);
    let (now, moved) = go(Seek::By(30)).unwrap();
    assert_eq!(now, place(70));
    *os.at.borrow_mut() = 75;
    assert_eq!(undo(&os, &moved).unwrap().now, place(45));
    assert_eq!(go(Seek::By(-60)).unwrap().0, place(0));
    assert_eq!(go(Seek::Share(50)).unwrap().0, place(50));
    assert_eq!(go(Seek::By(600)).unwrap().0, place(97));
    assert_eq!(
        go(Seek::To(300)).map(|(now, _)| now),
        Err(SystemError::Invalid(crate::SHORTER))
    );
    assert_eq!(*os.at.borrow(), 97);
}
