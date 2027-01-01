//! Режим разработки `--plan ФАЙЛ --task ФРАЗА`: строки плана из файла идут в настоящий движок
//! так, как шли бы от мозга. Нужен, чтобы живьём мерить руки без ответа модели. Только Windows.

use std::process::ExitCode;

/// Строка в стандартный вывод.
fn say(text: &str) {
    let _ = crate::setup::out::print_line(text);
}

#[cfg(windows)]
pub(crate) fn run(file: &str, task: &str) -> ExitCode {
    use std::sync::Arc;
    use std::time::Instant;

    use alfred_turn::{MapStore, MemoryIntentLog, TurnConfig, TurnEngine};

    use crate::bench::timed::{TimedClock, TimedHands};
    use crate::setup::engine::{pick_desktop, pick_settings};
    use crate::setup::log::CliLog;

    let Ok(text) = std::fs::read_to_string(file) else {
        say("plan: файл не читается");
        return ExitCode::FAILURE;
    };
    let stats = stats();
    let desktop = pick_desktop(true);
    let apps = desktop.windows().map(crate::setup::apps::start);
    let mut engine = TurnEngine::new(
        desktop,
        TimedClock::new(stats),
        CliLog::Memory(MemoryIntentLog::new()),
        TurnConfig::default(),
    )
    .with_settings(pick_settings(true))
    .with_hands(Arc::new(TimedHands {
        inner: alfred_windows::WindowsDesktop::new(),
        stats,
    }))
    .with_explorer(Arc::new(alfred_windows::WindowsDesktop::new()))
    .with_eyes(Arc::new(alfred_windows::WindowsDesktop::new()));
    // Руки сайтов, файлов и памяти: без них строки `site`, `learn_site`, `form` не исполнить.
    engine = crate::hands::Kit::open(true, crate::setup::data::process_data_dir().as_deref())
        .attach(engine);
    if let Some(dir) = crate::lessons::learn::maps_dir(std::env::var_os("LOCALAPPDATA")) {
        engine = engine.with_maps(MapStore::new(&dir));
        alfred_app_commands::install(crate::lessons::school::places(&dir).0);
    }
    if let Some(apps) = apps {
        engine = engine.with_apps_pending(apps.first.is_empty());
        engine.extend_apps(apps.first);
        engine = engine.with_app_updates(apps.updates);
    }
    #[cfg(feature = "brain")]
    if crate::mind::self_check::enabled() {
        engine = engine.with_check(Box::new(crate::mind::self_check::LiveCheck::default()));
    }
    #[cfg(feature = "brain")]
    if crate::mind::asked::enabled() {
        engine = engine.with_judge(Box::new(crate::mind::asked::LiveJudge::default()));
    }
    #[cfg(all(windows, feature = "brain"))]
    {
        engine = crate::mind::look::attach(engine);
    }
    engine.set_task(task);
    let t0 = Instant::now();
    // Строки `? имя` печатают элементы окна впереди (подписи, не содержимое документа);
    // остальные идут планом одним куском до следующей такой строки.
    let mut chunk = String::new();
    // Окно, увиденное последней проверкой `!`: `! new` ждёт другое.
    let mut seen = None;
    for line in text.lines() {
        // `! программа`: план идёт дальше, только если эта программа впереди (клавиши и набор
        // уходят в окно впереди, а за компьютером может сидеть хозяин).
        if let Some(want) = line.strip_prefix("! ") {
            flush(&mut engine, &mut chunk, t0);
            let (want, other) = match want.trim().strip_prefix("new ") {
                Some(w) => (w.trim(), seen),
                None => (want.trim(), None),
            };
            let Some(window) = wait_front(want, other) else {
                say(&format!("! впереди не {want}: остановка"));
                return ExitCode::FAILURE;
            };
            seen = Some(window);
        } else if let Some(q) = line.strip_prefix("? ") {
            flush(&mut engine, &mut chunk, t0);
            list(q.trim());
        } else {
            chunk.push_str(line);
            chunk.push('\n');
        }
    }
    flush(&mut engine, &mut chunk, t0);
    say(&format!("итого {} мс", t0.elapsed().as_millis()));
    ExitCode::SUCCESS
}

#[cfg(windows)]
type Engine = alfred_turn::TurnEngine<
    crate::setup::desktop::CliDesktop,
    crate::bench::timed::TimedClock<'static>,
    crate::setup::log::CliLog,
>;

/// Счётчики замера: один план на процесс.
#[cfg(windows)]
fn stats() -> &'static crate::bench::timed::Stats {
    static STATS: std::sync::OnceLock<crate::bench::timed::Stats> = std::sync::OnceLock::new();
    STATS.get_or_init(Default::default)
}

/// Дождаться впереди окна этой программы (имя в каталоге или имя exe), не того же, что
/// `other`: новый документ открывается в новом окне, и в прежний документ хозяина не печатаем.
#[cfg(windows)]
fn wait_front(
    app: &str,
    other: Option<alfred_domain::WindowRef>,
) -> Option<alfred_domain::WindowRef> {
    use alfred_desktop::Desktop;
    let d = crate::setup::apps::draw_desktop();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        let front = d.foreground().ok().flatten().filter(|w| {
            Some(*w) != other
                && (d.observe(*w).is_ok_and(|s| s.app.as_str() == app)
                    || d.window_exe(*w)
                        .ok()
                        .flatten()
                        .is_some_and(|e| e.to_lowercase().strip_suffix(".exe") == Some(app)))
        });
        if front.is_some() || std::time::Instant::now() >= deadline {
            // Только что открытое окно ещё не готово принимать ввод.
            if front.is_some() && other.is_some() {
                std::thread::sleep(std::time::Duration::from_millis(700));
            }
            return front;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

/// Исполнить накопленные строки плана и напечатать итоги.
#[cfg(windows)]
fn flush(engine: &mut Engine, chunk: &mut String, t0: std::time::Instant) {
    if chunk.trim().is_empty() {
        chunk.clear();
        return;
    }
    let text = std::mem::take(chunk);
    // Строки плана отдаются движку по одной: когда он берёт следующую, предыдущая исполнена,
    // и её числа печатаются. Сам план остаётся одним ходом (опора и снимки живут).
    let mut lines = text.split_inclusive('\n');
    let mut at: Option<(std::time::Instant, (u64, u64))> = None;
    let mut number = 0;
    let feed = std::iter::from_fn(move || {
        let shots = alfred_windows::snapshot_stats();
        if let Some((started, before)) = at.take() {
            say(&format!(
                "# {number}: {}, снимки {}/{}",
                stats().take(started.elapsed()),
                (shots.1 - before.1) / 1000,
                shots.0 - before.0,
            ));
        }
        let line = lines.next()?;
        number += 1;
        at = Some((std::time::Instant::now(), shots));
        Some(line.to_owned())
    });
    let reply = engine.run_plan_with(feed, false, &alfred_turn::CancelToken::new(), &mut |s| {
        say(&format!("[{} мс] {s}", t0.elapsed().as_millis()));
    });
    if let Some(shown) = reply.aloud() {
        say(&format!("страница: {shown}"));
    }
    for e in &reply.events {
        if matches!(
            e,
            alfred_domain::TurnEvent::Outcome { .. } | alfred_domain::TurnEvent::Checked { .. }
        ) {
            say(&event_line(e));
        }
    }
}

/// Событие хода одной строкой для журнала проверки.
#[cfg(windows)]
fn event_line(e: &alfred_domain::TurnEvent) -> String {
    format!("{e:?}")
}

/// Элементы окна впереди с подписью, содержащей `q` (пусто: все): вид, доступность, место.
#[cfg(windows)]
fn list(q: &str) {
    use alfred_desktop::{Desktop, UiHands, UiQuery};
    let d = crate::setup::apps::draw_desktop();
    let Ok(Some(w)) = d.foreground() else {
        say("? окна впереди нет");
        return;
    };
    say(&format!(
        "? окно {:?}",
        d.observe(w).map(|s| s.app.as_str().to_owned())
    ));
    let private = d
        .observe(w)
        .map_or(true, |s| !alfred_app_maps::may_capture(s.app.as_str()));
    if private {
        say("? окно закрыто: личная программа");
        return;
    }
    let Ok(found) = d.find(w, &UiQuery::new(q, None)) else {
        say("? не прочиталось");
        return;
    };
    for e in found.iter().take(60) {
        let r = e.rect.map_or_else(String::new, |r| {
            format!(
                "{},{} {}x{}",
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top
            )
        });
        say(&format!(
            "? {:?} «{}» en={} id={} [{r}]",
            e.role, e.name, e.enabled, e.automation_id
        ));
    }
    say(&format!("? всего {}", found.len()));
}

#[cfg(not(windows))]
pub(crate) fn run(_file: &str, _task: &str) -> ExitCode {
    say("plan: только Windows");
    ExitCode::FAILURE
}

#[cfg(all(test, windows))]
mod tests {
    #[test]
    fn event_line_prints_the_event_not_the_template() {
        let e = alfred_domain::TurnEvent::Checked {
            action: alfred_domain::ActionId::new(1),
            code: alfred_domain::CheckCode::Ok,
        };
        let line = super::event_line(&e);
        assert!(line.contains("Checked"), "{line}");
        assert!(!line.contains("{e:?}"), "{line}");
    }
}
