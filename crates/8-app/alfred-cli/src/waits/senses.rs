//! Настоящие глаза: окна, «Загрузки», список установленных программ.

use std::sync::Arc;
use std::time::UNIX_EPOCH;

use alfred_domain::AppId;

use super::look::{FileSeen, ProgramSeen};
use super::{Poke, Senses, Signs};

/// Глаза на эту систему. Вне Windows видны только «Загрузки», и знаков нет: остаётся редкий
/// осмотр.
pub(crate) fn system() -> Arc<dyn Senses> {
    Arc::new(System)
}

struct System;

/// Имена, размеры и времена файлов папки. Сами файлы не открываются.
fn list(dir: &std::path::Path) -> Option<Vec<FileSeen>> {
    let secs = |t: std::io::Result<std::time::SystemTime>| {
        t.ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .and_then(|d| i64::try_from(d.as_secs()).ok())
            .unwrap_or(0)
    };
    Some(
        std::fs::read_dir(dir)
            .ok()?
            .flatten()
            .filter_map(|e| {
                // По пути, а не из списка папки: в списке размер растущего файла отстаёт.
                let m = std::fs::metadata(e.path())
                    .ok()
                    .filter(std::fs::Metadata::is_file)?;
                Some(FileSeen {
                    name: e.file_name().to_string_lossy().into_owned(),
                    size: m.len(),
                    touched: secs(m.modified()).max(secs(m.created())),
                })
            })
            .collect(),
    )
}

impl Senses for System {
    fn windows(&self, app: &AppId) -> Option<Vec<(u64, u32)>> {
        #[cfg(windows)]
        {
            use alfred_desktop::Desktop as _;
            // У этого стола таблица установленных программ, а не только встроенные.
            let desktop = crate::setup::apps::draw_desktop();
            // Сразу после запуска таблицы ещё нет: «окон не видно» тогда не «закрыта».
            if !desktop.knows_app(app) {
                return None;
            }
            let found = desktop.find_app(app).ok()?;
            Some(found.iter().map(|w| (w.handle, w.pid)).collect())
        }
        #[cfg(not(windows))]
        {
            let _ = app;
            None
        }
    }

    fn shown(&self, window: u64) -> bool {
        #[cfg(windows)]
        {
            alfred_windows::signals::window_shown(window)
        }
        #[cfg(not(windows))]
        {
            let _ = window;
            false
        }
    }

    fn downloads(&self) -> Option<Vec<FileSeen>> {
        list(&alfred_files::KnownFolder::Downloads.resolve()?)
    }

    fn installed(&self) -> Option<Vec<ProgramSeen>> {
        #[cfg(windows)]
        {
            Some(
                alfred_windows::signals::installed_programs()
                    .into_iter()
                    .map(|p| ProgramSeen {
                        name: p.name,
                        written: p.written,
                    })
                    .collect(),
            )
        }
        #[cfg(not(windows))]
        {
            None
        }
    }

    fn listen(&self, signs: &Signs, poke: Poke) -> Option<Box<dyn Send>> {
        #[cfg(windows)]
        {
            let wanted = alfred_windows::signals::Wanted {
                windows: signs.windows,
                pids: signs.pids.clone(),
                folder: signs
                    .downloads
                    .then(|| alfred_files::KnownFolder::Downloads.resolve())
                    .flatten(),
                installs: signs.installs,
            };
            alfred_windows::signals::listen(wanted, move || poke())
                .map(|s| Box::new(s) as Box<dyn Send>)
        }
        #[cfg(not(windows))]
        {
            let _ = (signs, poke);
            None
        }
    }
}
