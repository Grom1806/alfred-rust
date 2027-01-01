//! `alfred --office-exam ФАЙЛ`: трудные задания из файла в своём скрытом Excel. Делает мозг теми же
//! словами и с теми же кругами проверки, что в работе. Верный итог Альфред не знает: копии таблиц
//! (папка `ALFRED_CHECK_COPIES`) сверяют отдельно. Книга опытов и память хозяина не читаются.

use std::process::ExitCode;

use crate::setup::out::print_line;

/// Дольше одного ответа мозга не ждём.
#[cfg(all(windows, feature = "brain"))]
const ANSWER: std::time::Duration = std::time::Duration::from_secs(90);
/// Все ответы одного задания вместе: меньше срока скрытого Excel, иначе сторож погасит его раньше.
#[cfg(all(windows, feature = "brain"))]
const ALL: std::time::Duration = std::time::Duration::from_secs(240);

/// Один вопрос мозгу по подписке.
#[cfg(all(windows, feature = "brain"))]
fn ask(system: &str, user: &str, until: std::time::Instant) -> Option<String> {
    let last = until.min(std::time::Instant::now() + ANSWER);
    let cancel = move || std::time::Instant::now() >= last;
    if cancel() {
        return None;
    }
    crate::commands::draw::ask_brain_stream(system, user, &cancel, &mut |_| {})
}

/// Мозг подтвердил: операций нет.
#[cfg(all(windows, feature = "brain"))]
fn says_ok(reply: &str) -> bool {
    let mut stream = alfred_office::Stream::new(alfred_office::App::Excel);
    let _ = stream.push(reply);
    stream.says_nothing()
}

#[cfg(all(windows, feature = "brain"))]
fn sit(task: alfred_office::bench::lessons::Task) -> bool {
    use std::sync::Arc;
    use std::time::Instant;

    use alfred_office::App;
    use alfred_office::bench::Suite;
    use alfred_office::bench::lessons::{Lesson, Round, Seen};
    use alfred_office::{mend, parse_reply};

    let (name, words) = (task.name().to_owned(), task.request.clone());
    let topic = words.clone();
    let until = Instant::now() + ALL;
    let solve = Arc::new(move |map: &str| {
        let system = alfred_plan::office_system(App::Excel.title());
        let user = |why: Option<&str>| format!("{}\n{map}", alfred_plan::office_user(&words, why));
        let reply = ask(&system, &user(None), until)?;
        let _ = print_line(&format!("ответ: {reply}"));
        // Негодный ответ мозг пишет ещё раз, как и в работе.
        match parse_reply(App::Excel, &reply) {
            Err(why) if alfred_office::answer_text(&reply).is_none() => {
                let _ = print_line(&format!("негодный ответ: {why}"));
                let reply = ask(&system, &user(Some(&why.to_string())), until)?;
                let _ = print_line(&format!("второй ответ: {reply}"));
                Some(reply)
            }
            _ => Some(reply),
        }
    });
    let again = Arc::new(move |round: Round<'_>| {
        let system = alfred_plan::office_system(App::Excel.title());
        let mut user = crate::commands::office_check::check_words(
            &topic,
            round.before,
            round.first,
            round.now,
        );
        if round.failed > 0 && round.number == 0 {
            user.push_str("\nSome ops failed: the request may be unfinished.");
        }
        let Some(reply) = ask(&system, &user, until) else {
            return Seen::Unknown("мозг не ответил".to_owned());
        };
        let _ = print_line(&format!("проверка {}: {reply}", round.number + 1));
        // «ok» без операций разбор считает негодным ответом.
        if says_ok(&reply) {
            return Seen::Fine;
        }
        let ops = match parse_reply(App::Excel, &reply) {
            Ok(spec) => mend(spec.ops, round.first),
            Err(why) => return Seen::Unknown(format!("негодный ответ: {why}")),
        };
        let work = |op: &alfred_office::Op| !matches!(op, alfred_office::Op::OnSheet {});
        if ops.iter().any(work) {
            Seen::Fix(ops)
        } else {
            Seen::Unknown("исправления мозга выполнять нельзя".to_owned())
        }
    });
    let _ = print_line(&format!("ЗАДАНИЕ {name}"));
    let started = Instant::now();
    let suite = Suite::Lesson(Box::new(Lesson::new(task, solve).with_rounds(again)));
    let mut clean = false;
    let ran = alfred_windows::office_bench(&suite, &mut |line| {
        clean |= line.starts_with("верно");
        // «Верно» здесь значит лишь, что операции прошли: итог сверяют по копии.
        let _ = print_line(&line.replacen("верно   ", "сделано ", 1));
    });
    if let Err(why) = ran {
        let _ = print_line(why);
    }
    let secs = started.elapsed().as_secs_f32();
    let _ = print_line(&format!("всего {secs:.1} с | {name}"));
    clean && ran.is_ok()
}

#[cfg(all(windows, feature = "brain"))]
pub(crate) fn run(file: &str) -> ExitCode {
    let tasks = std::fs::read_to_string(file)
        .map_err(|e| e.to_string())
        .and_then(|json| alfred_office::bench::lessons::exam(&json));
    let tasks = match tasks {
        Ok(tasks) => tasks,
        Err(why) => {
            let _ = print_line(&format!("файл экзамена не читается: {why}"));
            return ExitCode::FAILURE;
        }
    };
    // Только подписка, как в учёбе.
    crate::commands::draw::set_order(vec![crate::mind::config::Backend::Claude]);
    let all = tasks.len();
    let clean = tasks.into_iter().map(sit).filter(|clean| *clean).count();
    let _ = print_line(&format!("прошли без сбоя операций {clean} из {all}"));
    if clean == all {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

#[cfg(not(all(windows, feature = "brain")))]
pub(crate) fn run(_file: &str) -> ExitCode {
    let _ = print_line("только в Windows и с мозгом");
    ExitCode::FAILURE
}
