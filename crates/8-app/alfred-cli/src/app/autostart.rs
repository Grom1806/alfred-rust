//! Запуск вместе с Windows: ярлык `Новый Альфред.lnk` в папке автозагрузки хозяина. Прав
//! администратора не нужно, ярлык виден в «Автозагрузке» Диспетчера задач, по умолчанию его нет.

use std::path::Path;

use super::install::{app_dir, installed};
use super::launch::Launch;

/// Почему не вышло.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fail {
    /// Запускать нечего: сборка не установлена.
    NotInstalled,
    /// Не сохранено, с чем запускать.
    NoLaunch,
    /// Windows не дала записать или убрать ярлык.
    Refused,
}

impl Fail {
    pub(crate) const fn text(self) -> &'static str {
        match self {
            Self::NotInstalled => "Сначала меня нужно установить: alfred --install",
            Self::NoLaunch => {
                "Не знаю, с чем запускаться: установите меня с флагами, например alfred --install --voice --brain"
            }
            Self::Refused => "Windows не дала изменить ярлык",
        }
    }
}

/// Включить или выключить.
pub(crate) fn set(data: &Path, on: bool) -> Result<(), Fail> {
    if !on {
        return place(None);
    }
    let exe = installed(data).ok_or(Fail::NotInstalled)?;
    let app = app_dir(data);
    if Launch::load(&app).is_none() {
        // Просят живого Альфреда: с чем он запущен сейчас, с тем и поднимется.
        let (now, _) = Launch::current();
        if !now.is_lasting() || now.save(&app).is_err() {
            return Err(Fail::NoLaunch);
        }
    }
    place(Some((&exe, &app)))
}

/// Ярлык на рабочем столе: двойной щелчок запускает установленного с сохранёнными флагами.
pub(crate) fn on_desktop(data: &Path) -> Result<(), Fail> {
    let exe = installed(data).ok_or(Fail::NotInstalled)?;
    put(Place::Desktop, Some((&exe, &app_dir(data))))
}

fn place(link: Option<(&Path, &Path)>) -> Result<(), Fail> {
    put(Place::Startup, link)
}

#[derive(Clone, Copy)]
enum Place {
    Startup,
    Desktop,
}

/// Имя ярлыка своё: «Альфред» у хозяина занят прежней программой, её ярлык не переписываем.
#[cfg(windows)]
fn put(place: Place, link: Option<(&Path, &Path)>) -> Result<(), Fail> {
    let place = match place {
        Place::Startup => alfred_windows::LinkPlace::Startup,
        Place::Desktop => alfred_windows::LinkPlace::Desktop,
    };
    let link = link.map(|(exe, dir)| (exe, "--start", dir));
    alfred_windows::put_link(place, "Новый Альфред", link)
        .then_some(())
        .ok_or(Fail::Refused)
}

#[cfg(not(windows))]
fn put(place: Place, _link: Option<(&Path, &Path)>) -> Result<(), Fail> {
    match place {
        Place::Startup | Place::Desktop => Err(Fail::Refused),
    }
}
