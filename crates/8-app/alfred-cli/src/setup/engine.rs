//! Сборка движка хода для текстового режима и шагов долгих дел.

use std::sync::Arc;

use alfred_turn::{SystemClock, TurnConfig, TurnEngine};

use crate::hands::Kit;
use crate::setup::desktop::CliDesktop;
use crate::setup::log::CliLog;

/// Движок хода текстового режима и шагов дел.
pub(crate) type CliEngine = TurnEngine<CliDesktop, SystemClock, CliLog>;

/// Стол по флагу `--real`: на не-Windows честно говорим и остаёмся на поддельном.
pub(crate) fn pick_desktop(real: bool) -> CliDesktop {
    if !real {
        return CliDesktop::fake();
    }
    #[cfg(windows)]
    return CliDesktop::real();
    #[cfg(not(windows))]
    {
        eprintln!("настоящий стол есть только на Windows");
        CliDesktop::fake()
    }
}

/// Системные настройки по флагу `--real`: на Windows настоящие, иначе поддельные.
pub(crate) fn pick_settings(real: bool) -> Arc<dyn alfred_turn::SystemSettings> {
    #[cfg(windows)]
    if real {
        return Arc::new(crate::setup::os_settings::OsSettings);
    }
    let _ = real;
    Arc::new(alfred_turn::FakeSettings::new())
}

/// Движок для шагов долгих дел: тот же стол и те же руки, журнал в памяти.
pub(crate) fn step_engine(real: bool, kit: &Kit) -> CliEngine {
    let desktop = pick_desktop(real);
    #[cfg(windows)]
    let apps = desktop.windows().map(crate::setup::apps::start);
    let engine = TurnEngine::new(
        desktop,
        SystemClock::new(),
        CliLog::Memory(alfred_turn::MemoryIntentLog::new()),
        // «Когда закроется Excel, закрой Блокнот и открой Телеграм»: все части, а не первая.
        TurnConfig {
            final_mode: alfred_turn::FinalMode::AllClauses,
            ..TurnConfig::default()
        },
    )
    .with_settings(pick_settings(real));
    #[cfg(windows)]
    let engine = if real {
        // Дело может назвать любую установленную программу, как и обычная просьба.
        let mut engine = engine;
        if let Some(apps) = apps {
            engine = engine.with_apps_pending(apps.first.is_empty());
            engine.extend_apps(apps.first);
            engine = engine.with_app_updates(apps.updates);
        }
        engine
            .with_hands(Arc::new(alfred_windows::WindowsDesktop::new()))
            .with_explorer(Arc::new(alfred_windows::WindowsDesktop::new()))
            .with_eyes(Arc::new(alfred_windows::WindowsDesktop::new()))
    } else {
        engine
    };
    // Долгое дело решает по той же таблице защиты, что и разговор.
    let engine = match crate::setup::data::process_data_dir().filter(|_| real) {
        Some(dir) => engine.with_safety_file(dir.join("safety.txt")),
        None => engine,
    };
    kit.attach(engine)
}

/// Фабрика движка для исполнителя дел.
pub(crate) fn step_factory(real: bool, kit: Kit) -> crate::commands::tasks::StepFactory {
    Box::new(move || step_engine(real, &kit))
}
