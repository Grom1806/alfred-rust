//! Текстовый вход Альфреда для разработки. Рабочий стол поддельный: ничего настоящего не запускается.
//! Режим `--voice` (только Windows) запускает живую голосовую цепь.

#![cfg_attr(
    test,
    allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)
)]

// Без Windows цепь не собирается, зависимость нужна лишь тестам вывода.
#[cfg(all(feature = "voice", not(windows), not(test)))]
use alfred_run as _;

mod app;
mod args;
mod bench;
mod commands;
mod hands;
mod lessons;
mod mind;
mod selftest;
mod setup;
mod speech;
mod waits;

use std::io::{self, BufRead};
use std::process::ExitCode;

use args::{DEFAULT_BRAIN_ORDER, HELP, Parsed, parse_args};

/// Ошибка разбора: печатаем справку и выходим с кодом 2.
fn usage_error() -> ExitCode {
    let _ = crate::setup::out::print_line(HELP);
    ExitCode::from(2)
}

/// Строка ввода, которой Альфреда закрывают.
fn is_exit(line: &str) -> bool {
    line.trim().eq_ignore_ascii_case("выход")
}

/// `--see ПРОГРАММА`.
fn run_see(app: &str) -> ExitCode {
    #[cfg(windows)]
    {
        crate::commands::see::run(app)
    }
    #[cfg(not(windows))]
    {
        let _ = app;
        crate::setup::out::print_line("see: только Windows")
    }
}

/// `--read-canvas ПРОГРАММА`.
fn run_read_canvas(app: &str) -> ExitCode {
    #[cfg(windows)]
    {
        crate::commands::read_canvas::run(app)
    }
    #[cfg(not(windows))]
    {
        let _ = app;
        crate::setup::out::print_line("read-canvas: только Windows")
    }
}

/// `--learn-app ПРОГРАММА[,ПРОГРАММА] [--main-screen ДЕНЬ]`.
fn run_learn_app(brain_order: Option<&str>, apps: &str, main_day: Option<&str>) -> ExitCode {
    #[cfg(all(windows, feature = "brain"))]
    {
        let order = brain_order
            .and_then(crate::mind::config::parse_order)
            .or_else(|| crate::mind::config::parse_order(DEFAULT_BRAIN_ORDER))
            .unwrap_or_default();
        crate::lessons::learn_app::run(&order, apps, main_day)
    }
    #[cfg(not(all(windows, feature = "brain")))]
    {
        let _ = (brain_order, apps, main_day);
        crate::setup::out::print_line("learn-app: только Windows и с мозгом")
    }
}

/// `--sheet-probe ПРОГРАММА [--main-screen ДЕНЬ]`.
fn run_sheet_probe(app: &str, main_day: Option<&str>) -> ExitCode {
    #[cfg(all(windows, feature = "brain"))]
    {
        crate::lessons::learn_app::probe(app, main_day)
    }
    #[cfg(not(all(windows, feature = "brain")))]
    {
        let _ = (app, main_day);
        crate::setup::out::print_line("sheet-probe: только Windows и с мозгом")
    }
}

/// `--practice ПРОГРАММА [УМЕНИЕ]`.
fn run_practice(brain_order: Option<&str>, app: &str, skill: Option<&str>) -> ExitCode {
    #[cfg(all(windows, feature = "brain"))]
    {
        let order = brain_order
            .and_then(crate::mind::config::parse_order)
            .or_else(|| crate::mind::config::parse_order(DEFAULT_BRAIN_ORDER))
            .unwrap_or_default();
        crate::lessons::practice::run(&order, app, skill)
    }
    #[cfg(not(all(windows, feature = "brain")))]
    {
        let _ = (brain_order, app, skill);
        crate::setup::out::print_line("practice: только Windows и с мозгом")
    }
}

/// `--school [ПРОГРАММА]`; пустое имя — все программы с картами.
fn run_school(brain_order: Option<&str>, app: &str) -> ExitCode {
    #[cfg(all(windows, feature = "brain"))]
    {
        let order = brain_order
            .and_then(crate::mind::config::parse_order)
            .or_else(|| crate::mind::config::parse_order(DEFAULT_BRAIN_ORDER))
            .unwrap_or_default();
        crate::lessons::school::run(&order, (!app.is_empty()).then_some(app))
    }
    #[cfg(not(all(windows, feature = "brain")))]
    {
        let _ = (brain_order, app);
        crate::setup::out::print_line("school: только Windows и с мозгом")
    }
}

/// При выходе из `main` удаляет копию таблицы и закрывает заранее поднятый мозг.
#[cfg(windows)]
struct ForgetOnExit;

#[cfg(windows)]
impl Drop for ForgetOnExit {
    fn drop(&mut self) {
        alfred_office::forget();
        #[cfg(feature = "brain")]
        crate::commands::draw::drop_spare();
    }
}

// Плоский разбор режимов запуска: по ветке на режим.
#[allow(clippy::too_many_lines)]
fn main() -> ExitCode {
    // Помощник для PDF: тот же exe, одно дело и конец. Ни окон, ни журнала, ни настроек.
    if std::env::args_os()
        .nth(1)
        .is_some_and(|a| a == alfred_pdf::worker::FLAG)
    {
        // Файл в тридцать килобайт умеет занять всю память компьютера.
        #[cfg(windows)]
        let _ = alfred_windows::bound_memory(2 << 30);
        let done = alfred_pdf::worker::serve(io::stdin().lock(), io::stdout().lock());
        return if done.is_ok() {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    let a = match parse_args(std::env::args().skip(1)) {
        Ok(Parsed::Run(a)) => a,
        Ok(Parsed::Help) => return crate::setup::out::print_line(HELP),
        Err(()) => return usage_error(),
    };
    // Раньше всего остального: сторож и установка чужих окон и копий таблиц не касаются.
    if let Some(code) = app::run(&a) {
        return code;
    }
    if let Some(word) = &a.voice_key {
        return speech::voice::voice_key(word);
    }
    // До любого обращения к окнам: иначе при масштабе выше 100 % координаты расходятся.
    #[cfg(windows)]
    let _ = alfred_windows::make_process_dpi_aware();
    // Мозг не переживает Альфреда, даже упавшего. Claude Code хозяина запущен не нами, его это не
    // касается.
    #[cfg(all(windows, feature = "brain"))]
    alfred_claude::on_spawn(|pid| {
        if !alfred_windows::die_with_me_alone(pid) {
            eprintln!("не привязал мозг к Альфреду: после сбоя он может остаться");
        }
    });
    // Копия таблицы для «верни как было» не переживает Альфреда.
    #[cfg(windows)]
    let _forget = {
        alfred_office::sweep();
        ForgetOnExit
    };
    if a.selftest {
        return selftest::run(a.real);
    }
    #[cfg(windows)]
    if let Some(file) = &a.office_check {
        return crate::commands::office_bench::run(file);
    }
    if let Some(file) = &a.import_learned {
        return crate::commands::excel_memory::import(std::path::Path::new(file));
    }
    if let Some(file) = &a.office_exam {
        return crate::commands::office_exam::run(file);
    }
    if let Some(minutes) = a.excel_learn {
        return crate::commands::office_learn::run(minutes, a.keep_learned);
    }
    #[cfg(all(windows, feature = "brain"))]
    if let Some(file) = &a.think {
        let order = a
            .brain_order
            .as_deref()
            .and_then(crate::mind::config::parse_order)
            .or_else(|| crate::mind::config::parse_order(DEFAULT_BRAIN_ORDER))
            .unwrap_or_default();
        return crate::bench::think::run(file, order);
    }
    #[cfg(all(windows, feature = "brain", feature = "voice"))]
    if let Some(file) = &a.follow {
        let order = crate::mind::config::parse_order(DEFAULT_BRAIN_ORDER).unwrap_or_default();
        return crate::bench::follow::run(file, order);
    }
    #[cfg(all(windows, feature = "brain"))]
    if let Some(file) = &a.looks {
        return crate::bench::looks::run(file);
    }
    #[cfg(feature = "brain")]
    if let Some(count) = a.lively {
        return crate::mind::lively::show(count);
    }
    #[cfg(feature = "brain")]
    if a.bench_brain {
        crate::mind::config::set_race(a.brain_race);
        let order = a
            .brain_order
            .as_deref()
            .and_then(crate::mind::config::parse_order)
            .or_else(|| crate::mind::config::parse_order(DEFAULT_BRAIN_ORDER))
            .unwrap_or_default();
        return crate::bench::brain::run(&crate::bench::brain::Opts {
            reps: a
                .reps
                .unwrap_or_else(crate::bench::brain::Opts::default_reps),
            real: a.use_brain,
            order,
        });
    }
    #[cfg(feature = "brain")]
    crate::mind::config::set_race(a.brain_race);
    #[cfg(all(windows, feature = "brain"))]
    if let Some(order) = a
        .brain_order
        .as_deref()
        .and_then(crate::mind::config::parse_order)
    {
        crate::commands::draw::set_order(order);
    }
    // Слово «таблица», «презентация», «документ» в ещё не законченной фразе: процесс мозга для
    // Office поднимается заранее.
    #[cfg(all(windows, feature = "brain"))]
    alfred_run::set_partial_hint(crate::commands::draw::warm_for_phrase);
    #[cfg(feature = "voice")]
    if let Some(dir) = a.bench_voice.clone() {
        return crate::bench::voice::run(&crate::bench::voice::Opts {
            dir,
            gigastt: a.gigastt.clone(),
            gigastt_models: a.gigastt_models.clone(),
            use_brain: a.use_brain,
            brain_order: a
                .brain_order
                .clone()
                .unwrap_or_else(|| DEFAULT_BRAIN_ORDER.to_owned()),
        });
    }
    #[cfg(not(feature = "voice"))]
    if a.bench_voice.is_some() {
        return crate::setup::out::print_line("замер голоса собран без функции voice");
    }
    if let Some(app) = a.explore.as_deref() {
        #[cfg(windows)]
        return crate::lessons::explore::run_windows(app);
        #[cfg(not(windows))]
        return crate::lessons::explore::run_other(app);
    }
    if let Some((mode, path, extra)) = a.draw_test.as_ref() {
        return crate::commands::draw::run_test(
            mode,
            path,
            extra.as_deref(),
            a.main_screen.as_deref(),
        );
    }
    if a.figma_test {
        return crate::commands::figma::run_test();
    }
    if let Some(file) = a.plan.as_deref() {
        return crate::commands::plan_run::run(file, a.task.as_deref().unwrap_or("задание"));
    }
    if let Some(kind) = a.office_test.as_deref() {
        return crate::commands::office::run_test(kind, a.close);
    }
    if let Some(app) = a.school.as_deref() {
        return run_school(a.brain_order.as_deref(), app);
    }
    if let Some(app) = a.see.as_deref() {
        return run_see(app);
    }
    if let Some(app) = a.read_canvas.as_deref() {
        return run_read_canvas(app);
    }
    if let Some(apps) = a.learn_app.as_deref() {
        return run_learn_app(a.brain_order.as_deref(), apps, a.main_screen.as_deref());
    }
    if let Some(app) = a.sheet_probe.as_deref() {
        return run_sheet_probe(app, a.main_screen.as_deref());
    }
    if let Some((app, skill)) = a.practice.as_ref() {
        return run_practice(a.brain_order.as_deref(), app, skill.as_deref());
    }
    if a.status {
        return crate::commands::status::run(a.journal);
    }
    if a.health {
        return crate::commands::health::run(a.json, a.watch);
    }
    if let Some(app) = a.passport.as_deref() {
        #[cfg(windows)]
        return crate::commands::passport::run_windows(app);
        #[cfg(not(windows))]
        return crate::commands::passport::run_other(app);
    }
    if a.maps {
        #[cfg(windows)]
        return crate::commands::maps::run_windows();
        #[cfg(not(windows))]
        return crate::commands::maps::run_other();
    }
    if let Some(words) = a.bank.as_deref() {
        return crate::commands::bank::run(words);
    }
    if let Some(app) = a.mouse_probe.as_deref() {
        #[cfg(windows)]
        return crate::bench::mouse_probe::run_windows(app, a.at, a.way, a.here, a.reps);
        #[cfg(not(windows))]
        return {
            let _ = app;
            crate::bench::mouse_probe::run_other()
        };
    }
    if let Some(app) = a.bench_ui.as_deref() {
        let opts = crate::bench::ui::Opts {
            reps: a.reps.unwrap_or(crate::bench::ui::DEFAULT_REPS),
            act: a.act,
        };
        #[cfg(windows)]
        return crate::bench::ui::run_windows(app, opts);
        #[cfg(not(windows))]
        return crate::bench::ui::run_other(app, opts);
    }
    let order = a
        .brain_order
        .unwrap_or_else(|| DEFAULT_BRAIN_ORDER.to_owned());
    if a.voice || a.voice_speed {
        let opts = crate::speech::voice::VoiceOpts {
            show_events: a.show_events,
            use_brain: a.use_brain,
            brain_order: order,
            journal: a.journal,
            gigastt: a.gigastt,
            gigastt_models: a.gigastt_models,
            voice_id: a.voice_id,
            old_alfred: a.old_alfred,
            call_key: a.call_key,
            face: !a.no_face,
        };
        if a.voice_speed {
            return crate::speech::voice::voice_speed(&opts);
        }
        let _sole = match app::sole("voice") {
            Ok(place) => place,
            Err(code) => return code,
        };
        return crate::speech::voice::run(&opts);
    }
    if a.telegram {
        let _sole = match app::sole("telegram") {
            Ok(place) => place,
            Err(code) => return code,
        };
        // Словом этот режим не закрывают, остаётся окно консоли.
        #[cfg(windows)]
        alfred_windows::on_close(|| app::leave::begin(std::time::Duration::ZERO));
        return crate::commands::telegram::run(&crate::commands::repl::Opts {
            show_events: a.show_events,
            use_brain: a.use_brain,
            brain_order: order,
            real: a.real,
            journal: a.journal,
            channel: alfred_domain::Channel::Remote,
        });
    }
    #[cfg(windows)]
    alfred_windows::on_close(|| app::leave::begin(std::time::Duration::ZERO));
    // Ввод кончился или сказали «выход»: на прощание с делами и мозгом срок.
    let mut lines = io::stdin().lock().lines().map_while(Result::ok);
    let lines = std::iter::from_fn(move || {
        let line = lines.next();
        if line.as_deref().is_none_or(is_exit) {
            app::leave::begin(app::leave::GRACE);
        }
        line
    });
    crate::commands::repl::run(
        lines,
        &crate::commands::repl::Opts {
            show_events: a.show_events,
            use_brain: a.use_brain,
            brain_order: order,
            real: a.real,
            journal: a.journal,
            channel: alfred_domain::Channel::Text,
        },
    )
}
