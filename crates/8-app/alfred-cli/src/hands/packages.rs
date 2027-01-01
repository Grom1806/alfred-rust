//! Программы для движка: поиск сразу, установка и удаление отдельным делом.
//!
//! Установка идёт минутами, поэтому это дело исполнителя: ход не ждёт, о конце говорит
//! [`finish`], а прерванную установку исполнитель назовёт сам.

use std::time::{Duration, Instant};

use alfred_domain::{CancelToken, PackSource, Package, Target};
use alfred_exec::{HandsError, PackageFound, PackageHands};
use alfred_packages::{Choice, Ended, PackError};
use alfred_tasks::{NewTask, StepResult};

use crate::commands::tasks::{INSTALL, REMOVE, TaskLink};

/// Сколько ждать, пока удалённая программа уйдёт из списка: её программа удаления часто работает
/// дальше сама, когда `winget` уже закончил.
const LEAVING: Duration = Duration::from_secs(90);
const OPEN: &str = "она сейчас открыта, сначала закройте её";

/// Настоящий каталог.
pub(crate) struct PackHands {
    link: TaskLink,
}

impl PackHands {
    pub(crate) const fn new(link: TaskLink) -> Self {
        Self { link }
    }

    fn start(&self, what: &str, pack: &Package, step: &str) -> Result<(), HandsError> {
        let runner = self.link.get().and_then(std::sync::Weak::upgrade);
        let runner = runner.ok_or(HandsError::Unavailable)?;
        let task = NewTask::new(&format!("{what} {}", pack.name.as_str()), None)
            .visible()
            .step(step, false);
        let added = runner.add(task);
        added
            .map(|_| ())
            .map_err(|_| HandsError::Failed("дело не записалось"))
    }
}

fn error(e: PackError) -> HandsError {
    HandsError::Failed(match e {
        PackError::Absent => "winget на этом компьютере не нашёлся",
        PackError::Slow => "каталог не ответил вовремя",
        PackError::Cancelled => "остановлено",
        PackError::Closed => "каталог не открылся, проверьте интернет",
    })
}

/// Стоит ли программа с этим названием.
fn stands(name: &str) -> bool {
    #[cfg(windows)]
    {
        let programs = alfred_windows::signals::installed_programs();
        alfred_packages::already(name, programs.iter().map(|p| p.name.as_str()))
    }
    #[cfg(not(windows))]
    {
        let _ = name;
        false
    }
}

/// Программа с таким именем уже есть среди своих, пусть и без ярлыка: ставить нечего. Название
/// для ответа.
fn own(name: &str) -> Option<Box<str>> {
    #[cfg(windows)]
    {
        let mut catalog = alfred_intent::AppCatalog::default();
        catalog.extend(crate::setup::apps::draw_desktop().app_listings());
        let app = catalog.present(name)?;
        catalog.display(&app).map(Box::from)
    }
    #[cfg(not(windows))]
    {
        let _ = name;
        None
    }
}

impl PackageHands for PackHands {
    fn find(&self, name: &str, cancel: &CancelToken) -> Result<PackageFound, HandsError> {
        if let Some(name) = own(name) {
            return Ok(PackageFound::Already(name));
        }
        match alfred_packages::find(name, cancel).map_err(error)? {
            Choice::Nothing => Err(HandsError::NotFound),
            Choice::Nameless(name) => Ok(PackageFound::Nameless(name)),
            Choice::Several(count, names) => Ok(PackageFound::Several(count, names)),
            Choice::One(pack) if stands(pack.name.as_str()) => {
                Ok(PackageFound::Already(pack.name.as_str().into()))
            }
            Choice::One(pack) => Ok(PackageFound::One(Box::new(pack))),
        }
    }

    fn install(&self, pack: &Package) -> Result<(), HandsError> {
        self.start("установка", pack, &line(pack))
    }

    fn find_installed(&self, name: &str) -> Result<PackageFound, HandsError> {
        let (programs, _) = programs();
        let packs: Vec<Package> = programs.iter().map(|p| p.pack.clone()).collect();
        match alfred_packages::pick(name, &packs) {
            Choice::Nothing | Choice::Nameless(_) => Err(HandsError::NotFound),
            Choice::Several(count, names) => Ok(PackageFound::Several(count, names)),
            Choice::One(pack) => {
                let why = programs.iter().find(|p| p.pack == pack).and_then(why_not);
                Ok(match why {
                    Some(why) => PackageFound::Kept(pack.name.as_str().into(), why),
                    None => PackageFound::One(Box::new(pack)),
                })
            }
        }
    }

    fn remove(&self, pack: &Package) -> Result<(), HandsError> {
        // С вопроса прошло время: программу могли открыть или уже удалить.
        let (programs, _) = programs();
        let same = |p: &&Program| p.pack == *pack;
        let program = programs.iter().find(same).ok_or(HandsError::NotFound)?;
        if let Some(why) = why_not(program) {
            return Err(HandsError::Refused(why));
        }
        self.start("удаление", pack, &removal(pack))
    }
}

/// Установленная программа и то, что решает, можно ли её удалить.
struct Program {
    pack: Package,
    folder: Option<String>,
    fixed: bool,
}

/// Всё установленное: программы Windows и приложения Магазина, каждая запись один раз. `false`:
/// список Магазина не прочитался.
#[cfg(windows)]
fn programs() -> (Vec<Program>, bool) {
    use alfred_windows::signals::{installed_programs, store_programs};
    let listed = installed_programs().into_iter();
    let packaged = store_programs();
    let whole = packaged.is_some();
    let packaged = packaged.into_iter().flatten();
    let mut out: Vec<Program> = Vec::new();
    for (p, source) in listed
        .map(|p| (p, PackSource::Listed))
        .chain(packaged.map(|p| (p, PackSource::Packaged)))
    {
        let line = |s: &str| Target::new(&s.split_whitespace().collect::<Vec<_>>().join(" "));
        let pack = Package {
            name: line(&p.name),
            id: Target::new(&p.id),
            publisher: line(&p.publisher),
            source,
        };
        if alfred_packages::is_id(&p.id, source) && !out.iter().any(|o| o.pack == pack) {
            out.push(Program {
                pack,
                folder: p.folder,
                fixed: p.fixed,
            });
        }
    }
    (out, whole)
}

#[cfg(not(windows))]
const fn programs() -> (Vec<Program>, bool) {
    (Vec::new(), true)
}

/// Открыто ли окно программы из этой папки.
fn open_from(folder: &str) -> bool {
    #[cfg(windows)]
    {
        alfred_windows::signals::open_from(folder)
    }
    #[cfg(not(windows))]
    {
        let _ = folder;
        false
    }
}

/// Почему эту программу сейчас не удалить. Защиту узнаёт исполнитель по названию.
fn why_not(p: &Program) -> Option<&'static str> {
    if p.fixed {
        return Some(alfred_domain::KEPT[2]);
    }
    let folder = p.folder.as_deref()?;
    let me = std::env::current_exe().ok()?;
    let me = me.to_string_lossy().to_lowercase();
    if me.starts_with(&format!("{folder}\\")) {
        return Some(alfred_domain::KEPT[0]);
    }
    open_from(folder).then_some(OPEN)
}

/// Шаг дела: `install-package <источник> <номер> <название>`.
fn line(pack: &Package) -> String {
    let source = match pack.source {
        PackSource::Winget => "winget",
        PackSource::Store => "store",
        PackSource::Listed | PackSource::Packaged => "installed",
    };
    format!(
        "{INSTALL}{source} {} {}",
        pack.id.as_str(),
        pack.name.as_str()
    )
}

fn parse(rest: &str) -> Option<Package> {
    let mut parts = rest.splitn(3, ' ');
    let source = match parts.next()? {
        "winget" => PackSource::Winget,
        "store" => PackSource::Store,
        _ => return None,
    };
    let id = parts
        .next()
        .filter(|id| alfred_packages::is_id(id, source))?;
    Some(Package {
        id: Target::new(id),
        name: Target::new(parts.next()?),
        // Издатель нужен вопросу, а он уже задан.
        publisher: Target::new(""),
        source,
    })
}

/// Поставить и сказать, чем кончилось.
pub(crate) fn finish(rest: &str, cancel: &CancelToken, tell: &dyn Fn(&str)) -> StepResult {
    let Some(pack) = parse(rest) else {
        return StepResult::Failed(3);
    };
    let name = pack.name.as_str();
    let ended = alfred_packages::install(pack.id.as_str(), pack.source, cancel);
    if cancel.is_cancelled() {
        // Альфред закрывается: установщик доделает сам, а чем кончится, он уже не увидит.
        return StepResult::Unknown;
    }
    match ended {
        Ok(Ended::Installed) => {
            tell(&format!("Установил {name}."));
            StepResult::Done(0)
        }
        Ok(Ended::Already | Ended::Removed) => {
            tell(&format!("{name} уже стоит."));
            StepResult::Done(0)
        }
        Ok(Ended::Failed(why)) => {
            tell(&format!("{name} не установился: {why}."));
            StepResult::Failed(1)
        }
        Ok(Ended::Unknown) => {
            tell(&format!(
                "Не дождался конца установки {name}. Посмотрите сами."
            ));
            StepResult::Failed(1)
        }
        Err(e) => {
            let why = error(e);
            tell(&format!("{name} не установился: {why}."));
            StepResult::Failed(1)
        }
    }
}

/// Шаг дела: `remove-package <источник>\t<запись>\t<название>`. В записи бывают пробелы.
fn removal(pack: &Package) -> String {
    let source = if pack.source == PackSource::Packaged {
        "packaged"
    } else {
        "listed"
    };
    format!(
        "{REMOVE}{source}\t{}\t{}",
        pack.id.as_str(),
        pack.name.as_str()
    )
}

fn parse_removal(rest: &str) -> Option<(PackSource, &str, &str)> {
    let mut parts = rest.splitn(3, '\t');
    let source = match parts.next()? {
        "listed" => PackSource::Listed,
        "packaged" => PackSource::Packaged,
        _ => return None,
    };
    let id = parts.next()?;
    alfred_packages::is_id(id, source).then_some((source, id, parts.next()?))
}

/// Удалить и сказать, чем кончилось. «Удалил» звучит, только когда программы нет в списке.
pub(crate) fn finish_removal(rest: &str, cancel: &CancelToken, tell: &dyn Fn(&str)) -> StepResult {
    let Some((source, id, name)) = parse_removal(rest) else {
        return StepResult::Failed(3);
    };
    let ended = alfred_packages::remove(id, source, cancel);
    let until = Instant::now() + LEAVING;
    let stays = || {
        let same = |p: &Program| p.pack.source == source && p.pack.id.as_str() == id;
        let (programs, whole) = programs();
        // Непрочитанный список не значит, что программы нет.
        programs.iter().any(same) || source == PackSource::Packaged && !whole
    };
    let mut left = stays();
    while left && matches!(ended, Ok(Ended::Removed)) && Instant::now() < until {
        if cancel.is_cancelled() {
            break;
        }
        std::thread::sleep(Duration::from_secs(1));
        left = stays();
    }
    if cancel.is_cancelled() {
        return StepResult::Unknown;
    }
    let why = match ended {
        Ok(_) if !left => {
            tell(&format!("Удалил {name}."));
            return StepResult::Done(0);
        }
        Ok(Ended::Failed(why)) => why.to_owned(),
        Ok(_) => "она ещё в списке, или он не прочитался. Если открылось её окно удаления, ответьте в нём".to_owned(),
        Err(e) => error(e).to_string(),
    };
    tell(&format!("{name} не удалилась: {why}."));
    StepResult::Failed(1)
}

#[cfg(test)]
mod tests {
    use alfred_domain::{PackSource, Package, Target};

    use super::{line, parse, parse_removal, removal};
    use crate::commands::tasks::{INSTALL, REMOVE};

    #[test]
    fn the_step_keeps_the_very_package_that_was_asked_about() {
        let pack = Package {
            name: Target::new("VLC media player"),
            id: Target::new("VideoLAN.VLC"),
            publisher: Target::new(""),
            source: PackSource::Winget,
        };
        let step = line(&pack);
        assert_eq!(parse(step.strip_prefix(INSTALL).unwrap()), Some(pack));
        assert_eq!(parse("winget --force x"), None);
        assert_eq!(parse("disk VideoLAN.VLC x"), None);
        // Запись об установленной бывает с пробелами.
        let game = Package {
            name: Target::new("Left 4 Dead 2"),
            id: Target::new("Steam App 550"),
            publisher: Target::new("Valve"),
            source: PackSource::Listed,
        };
        let step = removal(&game);
        assert_eq!(
            parse_removal(step.strip_prefix(REMOVE).unwrap()),
            Some((PackSource::Listed, "Steam App 550", "Left 4 Dead 2"))
        );
        assert_eq!(parse_removal("listed\t--all\tx"), None);
    }
}
