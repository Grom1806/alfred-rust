//! Программы: найти в каталоге и поставить, найти среди установленных и удалить. И то и другое
//! только после «да».

use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use alfred_domain::{ActionKind, ActionOutcome, ActionRequest, EachRule, Origin, Package, Proof};

use crate::services::{Detail, HandsError};
use crate::world::{already, failed, missing, reported};
use crate::{CancelToken, Clock, Executor, IntentLog};

/// Что нашлось в каталоге. Названия чужие: только в ответ и вопрос.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PackageFound {
    /// Ровно одна подходящая.
    One(Box<Package>),
    /// Нашлась одна, но издатель неизвестен: не ставим.
    Nameless(Box<str>),
    /// Нашлась, но хозяин ещё не ответил о прежней программе.
    Later(Box<str>),
    /// Подходит несколько: сколько всего и первые, с издателем и номером.
    Several(usize, Vec<Box<str>>),
    /// Такая уже стоит.
    Already(Box<str>),
    /// Установлена, но удалять её не стану: название и почему.
    Kept(Box<str>, &'static str),
}

/// Отказ мозгу и чужому тексту: запрет, а не помеха.
pub const OWNER_REMOVES: &str = "программы удаляет только хозяин";

/// Руки в каталог программ.
pub trait PackageHands: Send + Sync {
    /// Найти программу по имени. Ничего не меняет.
    ///
    /// # Errors
    /// [`HandsError::NotFound`], если такой нет; иначе каталог не ответил.
    fn find(&self, name: &str, cancel: &CancelToken) -> Result<PackageFound, HandsError>;

    /// Начать установку и сразу вернуться: о конце хозяину скажут отдельно.
    ///
    /// # Errors
    /// [`HandsError`], если установка не началась.
    fn install(&self, pack: &Package) -> Result<(), HandsError>;

    /// Найти установленную программу по имени. Ничего не меняет.
    ///
    /// # Errors
    /// [`HandsError::NotFound`], если такой нет.
    fn find_installed(&self, name: &str) -> Result<PackageFound, HandsError>;

    /// Начать удаление и сразу вернуться: о конце хозяину скажут отдельно.
    ///
    /// # Errors
    /// [`HandsError`], если удаление не началось.
    fn remove(&self, pack: &Package) -> Result<(), HandsError>;
}

/// Найденное по строкам мозга, пока хозяин не ответил, и когда это нашлось. О первой программе
/// вопрос уже задан, об остальных ещё нет.
pub(crate) type Offer = Mutex<Vec<(Offered, Duration)>>;

/// О чём спросят хозяина после плана мозга.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Offered {
    /// Программа: поставить или удалить.
    Package(Box<Package>),
    /// Посчитанные файлы: убрать в Корзину.
    Files(Box<EachRule>),
}

impl<D, C: Clock, L> Executor<D, C, L> {
    /// Ждёт ли найденная мозгом программа «да» хозяина.
    #[must_use]
    pub fn has_offer(&self) -> bool {
        let offer = self.offer.lock();
        !offer.unwrap_or_else(PoisonError::into_inner).is_empty()
    }

    /// Спросить об этом хозяина, когда план кончится. `true`: вопрос первый, он и прозвучит.
    pub(crate) fn offer_later(&self, what: Offered) -> bool {
        let mut offer = self.offer.lock().unwrap_or_else(PoisonError::into_inner);
        let first = offer.is_empty();
        if !offer.iter().any(|(o, _)| *o == what) {
            offer.push((what, self.clock.now()));
        }
        first
    }

    /// То же о посчитанных файлах; пересчитанное заменяет прежний счёт. `false`: ещё не отвечен другой
    /// вопрос.
    pub(crate) fn offer_files(&self, rule: EachRule) -> bool {
        let mut offer = self.offer.lock().unwrap_or_else(PoisonError::into_inner);
        let again = |o: &Offered| matches!(o, Offered::Files(r) if r.folder == rule.folder && r.which == rule.which);
        if !offer.iter().all(|(o, _)| again(o)) {
            return false;
        }
        *offer = vec![(Offered::Files(Box::new(rule)), self.clock.now())];
        true
    }

    /// Забрать найденные мозгом программы и время, когда они нашлись.
    pub fn take_offer(&self) -> Vec<(Offered, Duration)> {
        let offer = self.offer.lock();
        std::mem::take(&mut *offer.unwrap_or_else(PoisonError::into_inner))
    }
}

/// Исполнить поиск, установку и удаление.
pub(crate) fn run<D, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    cancel: &CancelToken,
) -> ActionOutcome {
    let Some(hands) = ex.packages.as_deref() else {
        return missing("руки в каталог программ");
    };
    ex.logged(req, || match &req.kind {
        ActionKind::FindPackage { name } | ActionKind::FindInstalled { name } => match look(
            hands,
            matches!(req.kind, ActionKind::FindInstalled { .. }),
            name.as_str(),
            cancel,
        ) {
            _ if cancel.is_cancelled() => ActionOutcome::Cancelled {
                before_start: false,
                observed: None,
            },
            Ok(PackageFound::One(pack)) => {
                // Фразу хозяина спросит движок сам. План после строки мозга идёт дальше, поэтому
                // вопрос ждёт здесь.
                if matches!(req.origin, Origin::Model { .. }) {
                    let first = ex.offer_later(Offered::Package(pack.clone()));
                    // Одно «да» отвечает на один вопрос.
                    if !first {
                        let name = pack.name.as_str().into();
                        ex.put_detail(Detail::Package(PackageFound::Later(name)));
                        return reported("packages");
                    }
                }
                ex.put_detail(Detail::Package(PackageFound::One(pack)));
                reported("packages")
            }
            Ok(found @ PackageFound::Several(count, _)) => {
                ex.put_detail(Detail::Package(found));
                ActionOutcome::Ambiguous { candidates: count }
            }
            Ok(found @ (PackageFound::Nameless(_) | PackageFound::Later(_))) => {
                ex.put_detail(Detail::Package(found));
                failed(HandsError::Refused("издатель неизвестен"))
            }
            Ok(found @ PackageFound::Kept(_, why)) => {
                ex.put_detail(Detail::Package(found));
                failed(HandsError::Refused(why))
            }
            Ok(found @ PackageFound::Already(_)) => {
                ex.put_detail(Detail::Package(found));
                already("packages", Proof::Reported)
            }
            Err(e) => failed(e),
        },
        ActionKind::InstallPackage { pack, .. } => match req.origin {
            Origin::Owner { .. } => hands
                .install(pack)
                .map_or_else(failed, |()| reported("packages")),
            _ => failed(HandsError::Refused("программы ставит только хозяин")),
        },
        ActionKind::RemovePackage { pack } => match (req.origin, pack.kept()) {
            (Origin::Owner { .. }, None) => hands
                .remove(pack)
                .map_or_else(failed, |()| reported("packages")),
            (_, Some(why)) => failed(HandsError::Refused(why)),
            _ => failed(HandsError::Refused(OWNER_REMOVES)),
        },
        _ => ActionOutcome::Unknown,
    })
}

/// Поискать в каталоге или среди установленных. Защиту и самого Альфреда не предлагаем.
fn look(
    hands: &dyn PackageHands,
    installed: bool,
    name: &str,
    cancel: &CancelToken,
) -> Result<PackageFound, HandsError> {
    if !installed {
        return hands.find(name, cancel);
    }
    Ok(match hands.find_installed(name)? {
        PackageFound::One(pack) => match pack.kept() {
            Some(why) => PackageFound::Kept(pack.name.as_str().into(), why),
            None => PackageFound::One(pack),
        },
        other => other,
    })
}

/// Подделка: знает одну программу и помнит, что просили поставить.
#[derive(Debug, Default)]
pub struct FakePackages {
    known: Vec<Package>,
    installed: Mutex<Vec<String>>,
    removed: Mutex<Vec<String>>,
}

impl FakePackages {
    /// Каталог из этих программ.
    #[must_use]
    pub const fn new(known: Vec<Package>) -> Self {
        Self {
            known,
            installed: Mutex::new(Vec::new()),
            removed: Mutex::new(Vec::new()),
        }
    }

    /// Записи программ, которые просили удалить.
    pub fn removed(&self) -> Vec<String> {
        let list = self.removed.lock();
        list.unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn named(&self, name: &str, stands: bool) -> Result<PackageFound, HandsError> {
        let name = name.to_lowercase();
        let fits = |p: &&Package| {
            let id = p.id.as_str().to_lowercase();
            p.source.stands() == stands
                && (id == name || p.name.as_str().to_lowercase().contains(&name))
        };
        let found: Vec<&Package> = self.known.iter().filter(fits).collect();
        match found[..] {
            [] => Err(HandsError::NotFound),
            [one] => Ok(PackageFound::One(Box::new(one.clone()))),
            _ => Ok(PackageFound::Several(
                found.len(),
                found.iter().map(|p| p.name.as_str().into()).collect(),
            )),
        }
    }

    /// Номера пакетов, которые просили поставить.
    pub fn installed(&self) -> Vec<String> {
        let list = self.installed.lock();
        list.unwrap_or_else(PoisonError::into_inner).clone()
    }
}

impl PackageHands for FakePackages {
    fn find(&self, name: &str, _cancel: &CancelToken) -> Result<PackageFound, HandsError> {
        self.named(name, false)
    }

    fn find_installed(&self, name: &str) -> Result<PackageFound, HandsError> {
        self.named(name, true)
    }

    fn remove(&self, pack: &Package) -> Result<(), HandsError> {
        let mut list = self.removed.lock().unwrap_or_else(PoisonError::into_inner);
        list.push(pack.id.as_str().to_owned());
        drop(list);
        Ok(())
    }

    fn install(&self, pack: &Package) -> Result<(), HandsError> {
        let mut list = self
            .installed
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        list.push(pack.id.as_str().to_owned());
        drop(list);
        Ok(())
    }
}
