//! Несколько выученных дел одной просьбой: по частям, в одном задании программы, так что «верни
//! как было» возвращает лист целиком. Перед каждой частью лист читается заново. Если хоть одна
//! часть незнакома, всё идёт обычным путём через мозг.

use alfred_exec::{Drew, HandsError};
use alfred_methods::{Step, Walk};
use alfred_office::{App, Options};
use alfred_windows::OfficeJob;

use crate::commands::excel_memory::{self, After, table};

/// Чем кончилось дело из частей. `None`: это не оно, на листе ничего не тронуто.
pub(crate) fn run(
    topic: &str,
    (first, place): &(String, Option<u64>),
    options: &Options,
    cancel: &dyn Fn() -> bool,
) -> Option<Result<Option<Drew>, HandsError>> {
    if alfred_office::speaks_of_saving(topic) {
        return None;
    }
    let book = excel_memory::snapshot();
    let plan = book.plan(topic, &table(first)?)?;
    if plan.parts.iter().any(|part| !part.known) {
        return None;
    }
    let mut walk = Walk::new(plan);
    let mut job: Option<OfficeJob> = None;
    let mut sent = 0;
    let mut repeated = Vec::new();
    let mut map = Some(first.clone());
    let left = loop {
        let found = map.as_deref().and_then(table);
        let (request, reply) = match walk.next(&book, found.as_ref()) {
            Some(Step::Replay { request, ops }) => (request, ops),
            Some(Step::Done) => break Vec::new(),
            Some(Step::Stopped { left }) => break left,
            // Все части были знакомы, а эту приём уже не берёт: она и дальше не сделана.
            Some(Step::Brain { request, .. }) => break vec![request],
            None => break vec![topic.to_owned()],
        };
        let (Some(before), Some(found)) = (map.take(), found) else {
            break vec![request];
        };
        let mut stream = alfred_office::Stream::new(App::Excel);
        let ops = stream.push(&reply).ok().and_then(|mut ops| {
            let clean = stream.rejected().is_empty();
            ops.extend(stream.finish().ok()?);
            clean.then_some(ops)
        });
        let Some(ops) = ops else {
            break vec![request];
        };
        if job.is_none() {
            let mut options = *options;
            options.place = *place;
            job = Some(OfficeJob::start(App::Excel, options).ok()?);
        }
        let Some(running) = job.as_ref() else {
            break vec![request];
        };
        let failed = alfred_office::failed_ops();
        sent += ops.len();
        excel_memory::doing(&request, &before, &reply);
        running.push(ops);
        let done = running.settle(sent, cancel) && alfred_office::failed_ops() == failed;
        if cancel() {
            return Some(Ok(Some(Drew::Stopped)));
        }
        walk.checked(done);
        if !done {
            excel_memory::failed(&request, &before);
            continue;
        }
        // Освоенное повторяется без сверки; остальное сверяет второй мозг, не задерживая дело.
        if book.mastered(&request, &found) {
            excel_memory::learn(&request, &before, &reply, &After::Replayed);
        } else {
            excel_memory::check_later(&request, &before, &reply, After::Replayed);
        }
        repeated.push((request, before));
        // Хозяин перешёл на другой лист: дальше не идти.
        map = alfred_windows::excel_map(crate::commands::draw::free_cloud(), false)
            .ok()
            .filter(|(_, now)| now == place)
            .map(|(map, _)| map);
    };
    let Some(job) = job else {
        // Ничего не начинали: пусть решает мозг.
        return None;
    };
    let result = job.finish(cancel);
    // Лист сверяется только здесь: не сошёлся, значит, верить нельзя ни одной части.
    if result
        .as_ref()
        .is_ok_and(|report| !report.failed.is_empty())
    {
        for (request, before) in &repeated {
            excel_memory::failed(request, before);
        }
    }
    Some(
        crate::commands::office::report(App::Excel, result, 0).map(|done| match done {
            Some(Drew::Made { place, .. }) if !left.is_empty() => Some(Drew::Short {
                place,
                missing: format!("не сделано: {}", left.join(", ")).into(),
            }),
            done => done,
        }),
    )
}
