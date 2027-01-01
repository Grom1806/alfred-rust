//! Альфред как обычная программа: один экземпляр, подъём после падения, установка в папку
//! хозяина с откатом, запуск вместе с Windows. Прав администратора ничему здесь не нужно.

pub(crate) mod autostart;
pub(crate) mod guard;
mod install;
mod instance;
mod launch;
pub(crate) mod leave;

use std::process::ExitCode;

use crate::setup::out::print_line;

/// `--install`, `--rollback`, `--autostart`, `--start` и `--guard`; `None`: обычный запуск.
pub(crate) fn run(a: &crate::args::Args) -> Option<ExitCode> {
    if !(a.install || a.rollback || a.start || a.guard || a.autostart.is_some()) {
        return None;
    }
    let data = crate::setup::data::process_data_dir();
    if a.guard && !(a.install || a.rollback || a.start) {
        let args = launch::work_args(std::env::args().skip(1));
        return Some(guard::run(&args, &[], data.as_deref()));
    }
    let Some(data) = data else {
        eprintln!("нет папки данных (LOCALAPPDATA)");
        return Some(ExitCode::FAILURE);
    };
    let app = install::app_dir(&data);
    if a.start {
        let Some(saved) = launch::Launch::load(&app) else {
            eprintln!("{}", autostart::Fail::NoLaunch.text());
            return Some(ExitCode::FAILURE);
        };

        return Some(guard::run(&saved.args, &saved.env, Some(&data)));
    }
    if a.rollback {
        return Some(match install::roll_back(&data) {
            Ok(()) => print_line("Вернул прошлую сборку. Она заработает со следующего запуска."),
            Err(e) => {
                eprintln!("{}", e.text());
                ExitCode::FAILURE
            }
        });
    }
    if a.install {
        let done = std::env::current_exe()
            .map_err(install::Fail::from)
            .and_then(|exe| install::install(&data, &exe));
        let text = match done {
            Ok(install::Installed::Fresh { can_roll_back }) => {
                let back = if can_roll_back {
                    " Вернуть прошлую: alfred --rollback."
                } else {
                    ""
                };
                format!("Поставил в {}.{back}", app.display())
            }
            Ok(install::Installed::Same) => "Эта сборка уже стоит.".to_owned(),
            Err(e) => {
                eprintln!("{}", e.text());
                return Some(ExitCode::FAILURE);
            }
        };
        let _ = print_line(&text);
        if let Err(e) = remember_launch(&app) {
            eprintln!("флаги запуска не сохранились: {}", e.kind());
            return Some(ExitCode::FAILURE);
        }
        #[cfg(all(windows, feature = "voice"))]
        {
            bring_second_ear(&data);
            check_hearing(&data);
        }
        #[cfg(feature = "brain")]
        bring_own_claude(&data);
        let exe = install::installed(&data).unwrap_or_else(|| app.clone());
        let _ = print_line(&format!("Запуск: \"{}\" --start", exe.display()));
        if !install::has_face(&data) {
            eprintln!("Рядом со сборкой нет alfred-matter: поставил без лица.");
        }
        match autostart::on_desktop(&data) {
            Ok(()) => drop(print_line("Ярлык на рабочем столе: «Новый Альфред».")),
            Err(e) => eprintln!("{}", e.text()),
        }
    }
    if let Some(on) = a.autostart {
        return Some(match autostart::set(&data, on) {
            Ok(()) if on => print_line("Буду запускаться вместе с Windows."),
            Ok(()) => print_line("Больше не запускаюсь вместе с Windows."),
            Err(e) => {
                eprintln!("{}", e.text());
                ExitCode::FAILURE
            }
        });
    }
    Some(ExitCode::SUCCESS)
}

/// Запомнить, с чем запускать: флаги рядом с `--install`, иначе прежние, иначе голос и мозг.
fn remember_launch(app: &std::path::Path) -> std::io::Result<()> {
    let (mut now, secret) = launch::Launch::current();
    if !now.is_lasting() {
        if launch::Launch::load(app).is_some() {
            return Ok(());
        }
        now.args.extend(["--voice", "--brain"].map(str::to_owned));
    }
    now.save(app)?;
    if !secret.is_empty() {
        eprintln!(
            "Эти переменные с ключами не сохранены, задайте их в самой Windows: {}",
            secret.join(", ")
        );
    }
    Ok(())
}

/// Второй слух, приехавший рядом со сборкой. Не вышло: Альфред работает и без него.
#[cfg(all(windows, feature = "voice"))]
fn bring_second_ear(data: &std::path::Path) {
    let exe = std::env::current_exe();
    let Some(from) = exe.as_deref().ok().and_then(std::path::Path::parent) else {
        return;
    };
    match crate::speech::hearing::bring_second(from, data) {
        Ok(true) => drop(print_line("Второй слух: положил на место.")),
        Ok(false) => {}
        Err(e) => eprintln!("Второй слух на место не лёг: {}", e.kind()),
    }
}

/// Новый Claude, приехавший рядом со сборкой. Не вышло: отвечает тот, что стоит у хозяина.
#[cfg(feature = "brain")]
fn bring_own_claude(data: &std::path::Path) {
    let exe = std::env::current_exe();
    let Some(from) = exe.as_deref().ok().and_then(std::path::Path::parent) else {
        return;
    };
    match crate::mind::own_claude::bring(from, data) {
        Ok(true) => drop(print_line("Новый Claude: положил на место.")),
        Ok(false) => {}
        Err(e) => eprintln!(
            "Новый Claude на место не лёг, отвечает прежний: {}",
            e.kind()
        ),
    }
}

/// Чего не хватает слуху, говорится при установке, а не когда хозяин заговорит.
#[cfg(all(windows, feature = "voice"))]
fn check_hearing(data: &std::path::Path) {
    let named = |var: &str| std::env::var_os(var).map(Into::into);
    let found = crate::speech::hearing::find(
        named("ALFRED_GIGASTT"),
        named("ALFRED_GIGASTT_MODELS"),
        Some(data),
    );
    if let Err(why) = found {
        eprintln!("{why}");
    }
}

/// Место единственного экземпляра `name`; `Err`: такой уже работает.
pub(crate) fn sole(name: &str) -> Result<Option<instance::Claim>, ExitCode> {
    let data = crate::setup::data::process_data_dir();
    guard::note_panics(data.clone());
    let Some(data) = data else { return Ok(None) };
    match instance::claim(&data, name) {
        instance::Claim::Taken => {
            eprintln!("Альфред уже работает, второй не нужен.");
            Err(ExitCode::from(instance::ALREADY_RUNNING))
        }
        mine => Ok(Some(mine)),
    }
}
