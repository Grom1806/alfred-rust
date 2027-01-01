//! Сбор данных: шесть независимых проб идут параллельно, одна неудача не роняет остальные.

mod data;
pub(crate) mod scripts;

use std::thread;

use serde::de::DeserializeOwned;

use crate::error::RunError;
use crate::model::{Area, Skipped};
use crate::runner::Runner;

pub(crate) use data::{
    AudioData, DefStatus, DefenderData, DiskData, EventRow, Events, Many, RebootData, StartRow,
    Startup,
};

/// Окно журнала событий в сутках.
const EVENT_DAYS: u32 = 7;

/// Всё, что удалось прочитать. `None` — область не осмотрена.
#[derive(Default)]
pub(crate) struct Snapshot {
    pub(crate) events: Option<Events>,
    pub(crate) defender: Option<DefenderData>,
    pub(crate) disk: Option<DiskData>,
    pub(crate) reboot: Option<RebootData>,
    pub(crate) startup: Option<Startup>,
    pub(crate) audio: Option<AudioData>,
}

/// Запускает скрипт и разбирает его JSON. Пустой вывод считается пустым списком.
pub(crate) fn fetch<T: DeserializeOwned>(runner: &dyn Runner, script: &str) -> Result<T, RunError> {
    let text = runner.run(script)?;
    let text = text.trim();
    Ok(serde_json::from_str(if text.is_empty() {
        "null"
    } else {
        text
    })?)
}

/// Читает всё параллельно. Отказы возвращает отдельно, без вывода проб.
pub(crate) fn collect(runner: &dyn Runner) -> (Snapshot, Vec<Skipped>) {
    let mut snap = Snapshot::default();
    let mut skipped = Vec::new();
    thread::scope(|s| {
        let events = s.spawn(|| fetch::<Events>(runner, &scripts::events(EVENT_DAYS)));
        let defender = s.spawn(|| fetch::<DefenderData>(runner, &scripts::defender()));
        let disk = s.spawn(|| fetch::<DiskData>(runner, &scripts::disk()));
        let reboot = s.spawn(|| fetch::<RebootData>(runner, &scripts::reboot()));
        let startup = s.spawn(|| fetch::<Startup>(runner, &scripts::startup()));
        let audio = s.spawn(|| fetch::<AudioData>(runner, &scripts::audio()));
        let mut note = |areas: &[Area], e: &RunError| {
            for &area in areas {
                skipped.push(Skipped {
                    area,
                    reason: e.to_string().into(),
                });
            }
        };
        match join(events) {
            Ok(v) => snap.events = Some(v),
            Err(e) => note(&[Area::Events, Area::Crashes], &e),
        }
        match join(defender) {
            Ok(v) => snap.defender = Some(v),
            Err(e) => note(&[Area::Defender], &e),
        }
        match join(disk) {
            Ok(v) => snap.disk = Some(v),
            Err(e) => note(&[Area::Disk], &e),
        }
        match join(reboot) {
            Ok(v) => snap.reboot = Some(v),
            Err(e) => note(&[Area::Reboot], &e),
        }
        match join(startup) {
            Ok(v) => snap.startup = Some(v),
            Err(e) => note(&[Area::Startup], &e),
        }
        match join(audio) {
            Ok(v) => snap.audio = Some(v),
            Err(e) => note(&[Area::Audio], &e),
        }
    });
    (snap, skipped)
}

/// Паника пробы не должна ронять осмотр: превращаем её в отказ области.
fn join<T>(h: thread::ScopedJoinHandle<'_, Result<T, RunError>>) -> Result<T, RunError> {
    h.join().unwrap_or(Err(RunError::Unavailable))
}
