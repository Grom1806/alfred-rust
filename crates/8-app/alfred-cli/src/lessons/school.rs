//! «Школа программ» снаружи: подписочный мозг (только Claude и Codex через их CLI), ручной
//! запуск `alfred --school [ПРОГРАММА]` и урок в тишине после изучения карты.

// Живой урок есть только на Windows; отчёт собирается для тестов.
#![cfg_attr(not(windows), allow(dead_code))]

use alfred_app_maps::{Lesson, SchoolReport};

/// Строка итога урока.
pub(crate) fn render(app: &str, lesson: Lesson) -> String {
    let map = |r: SchoolReport| format!("из карты {} команд за {} мс", r.instant, r.instant_ms);
    let counts = |r: SchoolReport| {
        format!(
            "{}; мозг {},{} с ({} разделов): прислал {}, подтверждено картой {}, ждут пробы {}, \
             отброшено {}",
            map(r),
            r.brain_ms / 1000,
            r.brain_ms % 1000 / 100,
            r.sections,
            r.generated,
            r.verified,
            r.unverified,
            r.dropped
        )
    };
    let text = match lesson {
        // Мгновенный проход без мозга.
        Lesson::Learned(r) if r.sections == 0 => map(r),
        Lesson::Learned(r) => counts(r),
        Lesson::Empty(r) => format!("{}; мозг ничего не добавил", counts(r)),
        Lesson::NoMap => "нет карты (alfred --explore ПРОГРАММА)".to_owned(),
        Lesson::Private => "в этой программе личные данные: не учу".to_owned(),
        Lesson::AlreadyDone => "эту версию уже разбирали".to_owned(),
        Lesson::DailyLimit(r) => format!("{}; дневной предел мозга", map(r)),
        Lesson::NoBrain(r) => format!("{}; подписочный мозг не ответил", map(r)),
        Lesson::Failed => "не записать файл".to_owned(),
    };
    format!("school {app}: {text}")
}

/// Папки школы рядом с картами: выученные пакеты и файл состояния.
pub(crate) fn places(maps_dir: &std::path::Path) -> (std::path::PathBuf, std::path::PathBuf) {
    let base = maps_dir.parent().unwrap_or(maps_dir);
    (base.join("packs-learned"), base.join("school.json"))
}

#[cfg(all(windows, feature = "brain"))]
mod live {
    use std::path::Path;
    use std::process::ExitCode;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use alfred_app_maps::{AfterExplore, Lesson, MapStore, School};
    use alfred_brains::{Brain, BrainRequest, BrainRouter, ClaudeCli, ClaudeCliConfig};
    use alfred_claude::{BrainEvent, ErrorKind};
    use alfred_domain::AppId;

    use super::{places, render};
    use crate::mind::config::{Backend, Env, Plan};

    /// Сколько ждём ответ по одному разделу.
    const WAIT: Duration = Duration::from_secs(90);
    const MAX_TOKENS: u32 = 4_000;
    /// Быстрая модель Claude CLI: ответ всё равно проверяется по карте.
    const FAST_MODEL: &str = "haiku";

    /// Коды отказа, после которых спрашивать снова незачем.
    const NO_BRAIN: &str = "нет подписочного мозга";
    const NO_LOGIN: &str = "нет входа";
    const LIMIT: &str = "лимит";

    /// Повтор не поможет: мозга нет, вход не выполнен или лимит подписки кончился.
    pub(crate) fn hopeless(why: &str) -> bool {
        [NO_BRAIN, NO_LOGIN, LIMIT].contains(&why)
    }

    /// Один вопрос подписочному мозгу; платные ключи и облака сюда не идут никогда.
    pub(crate) fn ask(
        order: &[Backend],
        system: &str,
        user: &str,
        cancel: &dyn Fn() -> bool,
    ) -> Result<String, &'static str> {
        ask_model(order, system, user, true, cancel)
    }

    /// То же; `fast`: сперва быстрая модель, иначе сразу главная.
    pub(crate) fn ask_model(
        order: &[Backend],
        system: &str,
        user: &str,
        fast: bool,
        cancel: &dyn Fn() -> bool,
    ) -> Result<String, &'static str> {
        let mut order = order.to_vec();
        order.retain(|b| matches!(b, Backend::Claude | Backend::Codex));
        let mut env = Env::from_process();
        env.race = false;
        let plan = Plan::decide(&order, &env);
        if plan.active.is_empty() {
            return Err(NO_BRAIN);
        }
        if cancel() {
            return Err("отмена");
        }
        let mut providers: Vec<Box<dyn Brain>> = Vec::new();
        if fast && plan.active.contains(&Backend::Claude) {
            let model = env.fast_model.as_deref().unwrap_or(FAST_MODEL);
            providers.push(Box::new(ClaudeCli::new(ClaudeCliConfig {
                model: Some(model.to_owned()),
                ..ClaudeCliConfig::default()
            })));
        }
        // Запасные — в прежнем порядке (и Claude на модели по умолчанию).
        providers.extend(plan.build(&env));
        let mut brain = BrainRouter::new(providers);
        let mut request = BrainRequest::new(system, user);
        request.max_tokens = Some(MAX_TOKENS);
        brain.start(&request).map_err(|_| "не запустился")?;
        let deadline = Instant::now() + WAIT;
        let (mut blocks, mut deltas) = (String::new(), String::new());
        let failed = loop {
            if cancel() {
                break Some("отмена");
            }
            if Instant::now() > deadline {
                break Some("таймаут");
            }
            match brain.next_event(Duration::from_millis(250)) {
                Some(BrainEvent::Text(t)) => blocks.push_str(&t),
                Some(BrainEvent::TextDelta(d)) => deltas.push_str(&d),
                Some(BrainEvent::Anew) => deltas.clear(),
                Some(BrainEvent::Done(stats)) => {
                    eprintln!("(учёба{})", crate::setup::tokens::asked(&stats));
                    break stats.is_error.then_some(match stats.error_kind {
                        Some(ErrorKind::RateLimited) => LIMIT,
                        Some(ErrorKind::Auth) => NO_LOGIN,
                        _ => "ошибка хода",
                    });
                }
                Some(BrainEvent::Closed) => break None,
                _ => {}
            }
        };
        if let Some(why) = failed {
            brain.interrupt();
            return Err(why);
        }
        let text = if blocks.is_empty() { deltas } else { blocks };
        if text.trim().is_empty() {
            Err("пустой ответ")
        } else {
            Ok(text)
        }
    }

    /// `brain_allowed = false` — только команды из карты.
    fn teach(
        order: &[Backend],
        maps_dir: &Path,
        app: &AppId,
        force: bool,
        brain_allowed: bool,
        cancel: &(dyn Fn() -> bool + Sync),
    ) -> Lesson {
        let (packs, state) = places(maps_dir);
        let maps = MapStore::new(maps_dir);
        let learned = alfred_app_commands::Learned::open(packs);
        let school = School {
            maps: &maps,
            learned: &learned,
            state,
        };
        let lesson = if brain_allowed {
            school.teach(
                app,
                crate::lessons::learn::unix_now(),
                force,
                &|system, user| {
                    // Команды из карты уже на диске: разговор видит их, пока мозг думает.
                    alfred_app_commands::learned().reload();
                    ask(order, system, user, cancel).ok()
                },
                &|| cancel(),
            )
        } else {
            school.instant(app)
        };
        // Идущий разговор видит новый пакет сразу.
        alfred_app_commands::learned().reload();
        lesson
    }

    /// Урок после изучения карты: только пока хозяин не трогает компьютер.
    pub(crate) fn after_explore(order: Vec<Backend>, maps_dir: &Path) -> AfterExplore {
        let dir = maps_dir.to_owned();
        Arc::new(move |app, stopped| {
            let cancel = || {
                let m = alfred_windows::machine_state();
                stopped() || !alfred_app_maps::may_explore(m.idle_secs, m.on_ac, m.fullscreen)
            };
            let _ = teach(&order, &dir, app, false, !cancel(), &cancel);
        })
    }

    /// `alfred --school [ПРОГРАММА]`.
    pub(crate) fn run(order: &[Backend], app: Option<&str>) -> ExitCode {
        let print = |t: &str| {
            let _ = crate::setup::out::print_line(t);
        };
        let Some(dir) = crate::lessons::learn::maps_dir(std::env::var_os("LOCALAPPDATA")) else {
            print("school: нет LOCALAPPDATA, карт нет");
            return ExitCode::from(2);
        };
        let (apps, force) = match app {
            Some(a) => {
                let Some(id) = AppId::new(a) else {
                    print("school: имя программы: строчные латинские буквы, цифры, -");
                    return ExitCode::from(2);
                };
                (vec![id], true)
            }
            None => (MapStore::new(&dir).apps(), false),
        };
        for app in apps {
            let lesson = teach(order, &dir, &app, force, true, &|| false);
            print(&render(app.as_str(), lesson));
        }
        ExitCode::SUCCESS
    }
}

#[cfg(all(windows, feature = "brain"))]
pub(crate) use live::{after_explore, ask, ask_model, hopeless, run};
