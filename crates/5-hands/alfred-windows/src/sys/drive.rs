//! Лежит ли файл на сетевом диске: читать оттуда программу долго, а папка может быть чужой.

use std::path::Path;

use ::windows::Win32::Storage::FileSystem::GetDriveTypeW;
use ::windows::core::HSTRING;

/// `DRIVE_REMOTE` из `GetDriveTypeW`.
const REMOTE: u32 = 4;

/// Сетевой путь (`\\сервер\…`) или подключённый сетевой диск.
pub(crate) fn on_network(path: &Path) -> bool {
    // Windows принимает и прямые слэши: `//сервер/папка`.
    let text = path.to_string_lossy().replace('/', r"\");
    let text = text.strip_prefix(r"\\?\").map_or(&*text, |rest| {
        if rest.starts_with("UNC\\") {
            r"\\"
        } else {
            rest
        }
    });
    if text.starts_with(r"\\") {
        return true;
    }
    let Some(root) = text.get(..2).filter(|r| r.ends_with(':')) else {
        return false;
    };
    // SAFETY: строка корня диска живёт на время вызова.
    unsafe { GetDriveTypeW(&HSTRING::from(format!("{root}\\"))) == REMOTE }
}
