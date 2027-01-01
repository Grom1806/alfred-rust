//! Удаление с поддельным `winget`: что ему передано и как понят его код выхода.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::process::Command;

use alfred_domain::{CancelToken, PackSource};
use alfred_packages::{Ended, PackError, remove};

/// Запускается тестом ниже с подменённой папкой программ.
#[test]
#[ignore = "запускает другой тест"]
fn inside() -> Result<(), PackError> {
    let stop = CancelToken::new();
    for (id, source, removed) in [
        ("Steam App 550", PackSource::Listed, true),
        ("Player.One_zpdnekdrzrea0", PackSource::Packaged, true),
        ("broken", PackSource::Listed, false),
        ("--all", PackSource::Listed, false),
        ("VideoLAN.VLC", PackSource::Winget, false),
    ] {
        assert_eq!(
            remove(id, source, &stop)? == Ended::Removed,
            removed,
            "{id}"
        );
    }
    Ok(())
}

#[test]
fn exactly_the_asked_record_is_handed_over() -> std::io::Result<()> {
    let home = std::env::temp_dir().join(format!("alfred-winget-{}", std::process::id()));
    let folder = home.join("Microsoft").join("WindowsApps");
    std::fs::create_dir_all(&folder)?;
    let exe = folder.join("winget.exe");
    std::fs::write(
        &exe,
        "#!/bin/sh\necho \"$1|$2|$3\" >> \"$LOCALAPPDATA/calls\"\n[ \"$3\" != broken ]\n",
    )?;
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755))?;
    let ran = Command::new(std::env::current_exe()?)
        .args(["--ignored", "--exact", "inside"])
        .env("LOCALAPPDATA", &home)
        .output()?;
    let calls = std::fs::read_to_string(home.join("calls"))?;
    std::fs::remove_dir_all(&home)?;
    assert!(ran.status.success(), "{ran:?}");
    assert_eq!(
        calls.lines().collect::<Vec<_>>(),
        [
            "uninstall|--product-code|Steam App 550",
            "uninstall|--query|Player.One_zpdnekdrzrea0",
            "uninstall|--product-code|broken",
        ]
    );
    Ok(())
}
