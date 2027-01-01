//! Откуда взялся файл: метка, которую Windows и браузер ставят скачанному, и папка, куда складывают
//! файлы программы для переписки. Новый PDF получает метку исходных: вырезанная страница чужого
//! письма остаётся страницей чужого письма.

use std::io::Read as _;
use std::path::{Path, PathBuf};

/// Начала адресов в метке скачанного.
const SITES: [&str; 2] = ["HostUrl=", "ReferrerUrl="];
/// Своя строка в метке: файл сделан из присланного в переписке.
const CHAT: &str = "AlfredChat=1";
/// Метка длиннее этого не настоящая.
const MAX_MARK: u64 = 16 * 1024;
/// Папки, куда складывают присланное сами программы (части имени).
const CHAT_DIRS: &[&str] = &[
    "telegram desktop",
    "whatsapp",
    "viberdownloads",
    "content.outlook",
];

/// Откуда файл.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Origin {
    /// Адреса, с которых он скачан.
    pub(super) sites: Vec<Box<str>>,
    /// Прислан в переписке или сделан из такого.
    pub(super) chat: bool,
    /// Файл пришёл не с этого компьютера.
    marked: bool,
}

/// Где лежит метка скачанного.
pub(super) fn mark_of(path: &Path) -> PathBuf {
    let mut mark = path.as_os_str().to_owned();
    mark.push(":Zone.Identifier");
    mark.into()
}

impl Origin {
    /// Откуда все эти файлы вместе.
    pub(super) fn of<'a>(files: impl IntoIterator<Item = &'a Path>) -> Self {
        let mut all = Self::default();
        for file in files {
            let mut mark = Vec::new();
            if let Ok(found) = std::fs::File::open(mark_of(file)) {
                all.marked = true;
                let _ = found.take(MAX_MARK).read_to_end(&mut mark);
            }
            for line in String::from_utf8_lossy(&mark).lines().map(str::trim) {
                let site = SITES.iter().find_map(|s| line.strip_prefix(s));
                if let Some(site) = site.filter(|s| !all.sites.iter().any(|a| **a == **s)) {
                    all.sites.push(site.into());
                }
                all.chat |= line == CHAT;
            }
            all.chat |= file.parent().is_some_and(|dir| {
                let dir = dir.to_string_lossy().to_lowercase();
                CHAT_DIRS.iter().any(|d| dir.contains(d))
            });
        }
        all
    }

    /// Метка для нового файла; `None`: все исходные здешние.
    pub(super) fn mark(&self) -> Option<String> {
        if !self.marked && !self.chat {
            return None;
        }
        let mut mark = "[ZoneTransfer]\r\nZoneId=3\r\n".to_owned();
        for site in &self.sites {
            mark.push_str(SITES[0]);
            mark.push_str(site);
            mark.push_str("\r\n");
        }
        if self.chat {
            mark.push_str(CHAT);
            mark.push_str("\r\n");
        }
        Some(mark)
    }
}
