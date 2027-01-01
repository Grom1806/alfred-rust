//! Метка «идёт дело»: пока её держит долгое дело, уроки ждут.

use std::sync::atomic::{AtomicUsize, Ordering};

/// Сколько планов исполняют сейчас другие потоки (долгие дела).
static WORKING: AtomicUsize = AtomicUsize::new(0);

/// Идёт дело: уроки ждут, пока это значение живо.
pub(crate) struct Working;

impl Working {
    pub(crate) fn start() -> Self {
        WORKING.fetch_add(1, Ordering::AcqRel);
        Self
    }
}

impl Drop for Working {
    fn drop(&mut self) {
        WORKING.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Идёт ли сейчас хоть одно дело.
pub(crate) fn working() -> bool {
    WORKING.load(Ordering::Acquire) > 0
}

/// Сколько раз Альфреда звали: голосом или просьбой.
static CALLS: AtomicUsize = AtomicUsize::new(0);
/// Каким этот счёт был к началу урока.
#[cfg(windows)]
static BEFORE: AtomicUsize = AtomicUsize::new(0);

/// Альфреда позвали: урок уступает, хотя мышь никто не трогал.
pub(crate) fn call() {
    CALLS.fetch_add(1, Ordering::AcqRel);
}

/// Урок начинается: прежние зовы не в счёт.
#[cfg(windows)]
pub(crate) fn begin() {
    BEFORE.store(CALLS.load(Ordering::Acquire), Ordering::Release);
}

/// Запретил ли хозяин учиться, в том числе через другой процесс. Папки нет: учиться нельзя.
#[cfg(windows)]
pub(crate) fn forbidden() -> bool {
    crate::lessons::learn::maps_dir(std::env::var_os("LOCALAPPDATA"))
        .is_none_or(|dir| alfred_turn::MapStore::new(dir).study_off())
}

/// Уроку пора кончиться совсем: Альфреда позвали, хозяин сказал «хватит» или идёт дело.
#[cfg(windows)]
pub(crate) fn called_off() -> bool {
    working() || forbidden() || CALLS.load(Ordering::Acquire) != BEFORE.load(Ordering::Acquire)
}

/// Уроку пора убрать руки: то же или хозяин тронул ввод.
#[cfg(windows)]
pub(crate) fn stopped() -> bool {
    alfred_windows::owner_came() || called_off()
}

/// Почему урок уступил, словами для отчёта. `None`: уступать было незачем. Только времена: что
/// нажато, не читается.
#[cfg(windows)]
pub(crate) fn why_stopped() -> Option<String> {
    if let Some(sign) = alfred_windows::owner_sign() {
        let moved = if sign.moved {
            ", сдвинулась мышь"
        } else {
            ""
        };
        return Some(format!(
            "чужой ввод: {:?} мс от начала, {:?} мс после своей отправки, своих отправок {}{moved}",
            sign.after_start, sign.after_own, sign.sends
        ));
    }
    let why = if working() {
        "идёт дело"
    } else if forbidden() {
        "хозяин сказал больше не учиться"
    } else if CALLS.load(Ordering::Acquire) != BEFORE.load(Ordering::Acquire) {
        "Альфреда позвали"
    } else {
        return None;
    };
    Some(why.to_owned())
}
