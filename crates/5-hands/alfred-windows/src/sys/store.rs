//! Приложения Магазина, установленные у этого пользователя.

use ::windows::ApplicationModel::{Package, PackageSignatureKind};
use ::windows::Management::Deployment::PackageManager;
use ::windows::core::{HSTRING, Result};

use crate::signals::InstalledProgram;

/// Список приложений без общих библиотек и языковых частей. `None`: ошибка системы.
pub(crate) fn store_programs() -> Option<Vec<InstalledProgram>> {
    // Пустая строка: текущий пользователь, прав администратора для этого не нужно.
    let manager = PackageManager::new().ok()?;
    let packages = manager.FindPackagesByUserSecurityId(&HSTRING::new()).ok()?;
    let programs = packages
        .into_iter()
        .filter(|p| !p.IsFramework().unwrap_or(true) && !p.IsResourcePackage().unwrap_or(true))
        .filter_map(|p| program(&p).ok())
        .filter(|p| !p.name.is_empty() && !p.name.starts_with("ms-resource:"));
    Some(programs.collect())
}

fn program(p: &Package) -> Result<InstalledProgram> {
    Ok(InstalledProgram {
        name: text(&p.DisplayName()?),
        written: 0,
        id: text(&p.Id()?.FamilyName()?),
        publisher: p.PublisherDisplayName().map_or_default(|n| text(&n)),
        folder: p
            .InstalledLocation()
            .and_then(|f| f.Path())
            .ok()
            .map(|f| text(&f).to_lowercase())
            .filter(|f| !f.is_empty()),
        fixed: p.SignatureKind()? == PackageSignatureKind::System,
    })
}

fn text(s: &HSTRING) -> String {
    String::from_utf16_lossy(s).trim().to_owned()
}
