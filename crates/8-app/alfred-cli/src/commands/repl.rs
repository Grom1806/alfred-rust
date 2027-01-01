//! Цикл «строка → ход → ответ».

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use alfred_domain::{Origin, TurnEvent};
use alfred_journal::{EventLog, FileIntentLog};
use alfred_turn::{
    CancelToken, MemoryIntentLog, SkillRun, SystemClock, TurnConfig, TurnEngine, TurnInput,
    TurnReply,
};

use crate::hands::Kit;
#[cfg(feature = "brain")]
use crate::mind::brain::{Asked, Brain};
use crate::setup::engine::{pick_desktop, pick_settings, step_factory};
use crate::setup::log::CliLog;
use crate::setup::timing::format_timing;
use crate::setup::tokens::SessionTokens;

fn print_reply(
    out: &mut impl Write,
    reply: &TurnReply,
    show_events: bool,
    brain_off: bool,
) -> io::Result<()> {
    if reply.needs_brain {
        if brain_off {
            writeln!(out, "(не понял кодом; здесь будет мозг)")?;
        }
    } else {
        writeln!(out, "{}", reply.text)?;
        if let Some(read) = reply.aloud() {
            writeln!(out, "{read}")?;
        }
    }
    if let Some(tail) = &reply.tail {
        writeln!(out, "(продолжение: {tail})")?;
    }
    if show_events {
        print_events(out, &reply.events)?;
    }
    out.flush()
}

/// События хода по одному; отметки времени сворачиваются в одну строку в конце.
fn print_events(out: &mut impl Write, events: &[TurnEvent]) -> io::Result<()> {
    for event in events {
        // Отметки, круги и токены сворачиваются в строку таймингов ниже.
        if !matches!(
            event,
            TurnEvent::Mark { .. } | TurnEvent::Round { .. } | TurnEvent::Tokens { .. }
        ) {
            writeln!(out, "  {event:?}")?;
        }
    }
    if let Some(line) = format_timing(events) {
        writeln!(out, "  {line}")?;
    }
    Ok(())
}

/// Параметры текстового режима.
#[allow(clippy::struct_excessive_bools)]
pub(crate) struct Opts {
    pub(crate) show_events: bool,
    #[cfg_attr(not(feature = "brain"), allow(dead_code))]
    pub(crate) use_brain: bool,
    /// Порядок мозгов через запятую (уже проверен разбором флагов).
    #[cfg_attr(not(feature = "brain"), allow(dead_code))]
    pub(crate) brain_order: String,
    pub(crate) real: bool,
    pub(crate) journal: Option<std::path::PathBuf>,
    /// Откуда приходят фразы: окно у компьютера или удалённо (Телеграм). От этого зависит защита.
    pub(crate) channel: alfred_domain::Channel,
}

/// Просьба о голосе, точках или записях, пришедшая текстом.
#[cfg(feature = "brain")]
const ONLY_ALOUD: &str = "Это о моём голосе и виде. Скажите мне вслух, текстом я этого не меняю.";

/// Строка `--events`: прошлая просьба кончена вся, вместе с мозгом, и Альфред ждёт следующую.
const READY: &str = "(жду просьбу)";

/// Напоминания в текстовом режиме печатаются строкой в стандартный вывод.
fn print_notice(text: &str) {
    let _ = writeln!(io::stdout().lock(), "(напоминание: {text})");
}

/// Папка журнала: названная `--journal`, а с настоящими руками без флага - в папке данных.
/// `Ok(None)` - журнал в памяти (симуляция), `Err` - настоящему режиму писать некуда.
pub(crate) fn journal_dir(
    flag: Option<&Path>,
    real: bool,
    data: Option<&Path>,
) -> Result<Option<PathBuf>, ()> {
    match flag {
        Some(dir) => Ok(Some(dir.to_owned())),
        None if real => data.map(|d| Some(d.join("journal"))).ok_or(()),
        None => Ok(None),
    }
}

/// Журнал в папке; без папки события живут в памяти.
fn open_logs(journal: Option<&Path>) -> Result<(CliLog, Option<EventLog>), ()> {
    match journal {
        Some(dir) => match open_journal(dir) {
            Ok((l, e)) => Ok((CliLog::File(l), Some(e))),
            Err(e) => {
                eprintln!("журнал не открыт: {}", e.kind());
                Err(())
            }
        },
        None => Ok((CliLog::Memory(MemoryIntentLog::new()), None)),
    }
}

/// Исполнитель долгих дел над папкой данных. Напоминания печатаются строкой.
/// Симуляция держит свои дела отдельно: настоящее дело не исполнится на поддельном столе.
fn start_tasks(
    real: bool,
    kit: &Kit,
    data: Option<&Path>,
) -> Option<crate::commands::tasks::Tasks> {
    let deliver: crate::commands::tasks::Deliver = std::sync::Arc::new(print_notice);
    crate::commands::tasks::start(
        &data?.join(if real { "tasks" } else { "tasks-sim" }),
        &deliver,
        &kit.link,
        step_factory(real, kit.clone()),
    )
    .map(|t| {
        t.with_system(std::sync::Arc::clone(&kit.system))
            .watching(kit.senses.clone())
    })
}

/// Книга выученных навыков в папке данных; симуляция держит свою, как и дела: навык, выученный
/// на поддельном столе, не должен исполняться на настоящем. Нет папки данных - навыков нет.
pub(crate) fn open_skills(real: bool, data: Option<&Path>) -> Option<alfred_turn::SkillBook> {
    let dir = data?.join(if real { "skills" } else { "skills-sim" });
    match alfred_turn::SkillBook::open(&dir) {
        Ok(b) => Some(b),
        Err(e) => {
            eprintln!("навыки не открыты: {e}");
            None
        }
    }
}

/// Мозг по флагу `--brain`; память у него та же, что у рук.
#[cfg(feature = "brain")]
fn make_brain(opts: &Opts, kit: &Kit) -> Option<Brain> {
    opts.use_brain.then(|| {
        let order = crate::mind::config::parse_order(&opts.brain_order).unwrap_or_default();
        let mut brain = Brain::new(&order, kit.shared_memory.clone());
        // Как в голосе: процесс поднимается, пока хозяин ещё не написал первую просьбу.
        brain.warm();
        brain
    })
}

/// Читает фразы и отвечает в стандартный вывод, пока не кончится ввод или не скажут «выход».
pub(crate) fn run(lines: impl Iterator<Item = String>, opts: &Opts) -> ExitCode {
    run_with(lines, &mut io::stdout().lock(), opts)
}

/// То же, но ответы пишутся в `out`: так Телеграм-мост забирает ответ хода.
#[allow(clippy::too_many_lines)]
pub(crate) fn run_with(
    mut lines: impl Iterator<Item = String>,
    out: &mut impl Write,
    opts: &Opts,
) -> ExitCode {
    let Opts {
        show_events,
        real,
        channel,
        ..
    } = *opts;
    let data = crate::setup::data::process_data_dir();
    let Ok(journal) = journal_dir(opts.journal.as_deref(), real, data.as_deref()) else {
        eprintln!("журнал не открыт: нет папки данных, назовите её через --journal");
        return ExitCode::FAILURE;
    };
    let kit = Kit::open(real, data.as_deref());
    #[cfg(feature = "brain")]
    let mut brain = make_brain(opts, &kit);
    let _tasks = start_tasks(real, &kit, data.as_deref());
    let desktop = pick_desktop(real);
    // Любая установленная программа, не только встроенные: индекс собирается в фоне.
    #[cfg(windows)]
    let apps = desktop.windows().map(crate::setup::apps::start);
    let Ok((log, mut events_log)) = open_logs(journal.as_deref()) else {
        return ExitCode::FAILURE;
    };
    let mut engine = TurnEngine::new(desktop, SystemClock::new(), log, TurnConfig::default());
    // Руки в мир: Chrome, файлы, память, дела.
    engine = kit.attach(engine);
    // Выученные навыки: знакомая фраза исполняется без модели.
    if let Some(book) = open_skills(real, data.as_deref()) {
        engine = engine.with_skills(book);
    }
    if let Some(diary) = data
        .as_deref()
        .filter(|_| real)
        .and_then(|d| alfred_turn::Diary::open(&d.join("skills")).ok())
    {
        engine = engine.with_diary(diary);
    }
    if let Some(book) = crate::setup::data::kept_pages(data.as_deref().filter(|_| real)) {
        engine = engine.with_pages(book);
    }
    // Оборванное долгое дело переживает перезапуск; на поддельном столе продолжать нечего.
    if let Some(dir) = data.as_deref().filter(|_| real) {
        engine = engine.with_checkpoint_file(dir.join("checkpoint.txt"));
        engine = engine.with_safety_file(dir.join("safety.txt"));
    }
    // Руки внутри программ («нажми …», «напечатай …») есть только у настоящего стола.
    #[cfg(windows)]
    if real {
        engine = engine.with_hands(std::sync::Arc::new(alfred_windows::WindowsDesktop::new()));
        engine = engine.with_explorer(std::sync::Arc::new(alfred_windows::WindowsDesktop::new()));
        engine = engine.with_eyes(std::sync::Arc::new(alfred_windows::WindowsDesktop::new()));
    }
    // Самопроверка шагов по снимку окна (только живой стол).
    #[cfg(all(windows, feature = "brain"))]
    if real && crate::mind::self_check::enabled() {
        engine = engine.with_check(Box::new(crate::mind::self_check::LiveCheck::default()));
    }
    #[cfg(feature = "brain")]
    if real && crate::mind::asked::enabled() {
        engine = engine.with_judge(Box::new(crate::mind::asked::LiveJudge::default()));
    }
    #[cfg(all(windows, feature = "brain"))]
    if real {
        engine = crate::mind::look::attach(engine);
    }
    // Настройки: настоящие только с `--real` на Windows, иначе поддельные.
    engine = engine.with_settings(pick_settings(real));
    // Карты программ: горячие клавиши для «нажми …» и фоновое обучение (только Windows, `--real`).
    #[cfg(windows)]
    let mut learner = None;
    #[cfg(windows)]
    if real && let Some(dir) = crate::lessons::learn::maps_dir(std::env::var_os("LOCALAPPDATA")) {
        engine = engine.with_maps(alfred_turn::MapStore::new(&dir));
        #[cfg(feature = "brain")]
        if opts.use_brain
            && let Some(order) = crate::mind::config::parse_order(&opts.brain_order)
        {
            engine = crate::lessons::leaves::attach(engine, order, &dir, data.as_deref());
        }
        alfred_app_commands::install(crate::lessons::school::places(&dir).0);
        #[cfg(feature = "brain")]
        let (lesson, solo) = opts
            .use_brain
            .then(|| crate::mind::config::parse_order(&opts.brain_order))
            .flatten()
            .map_or_default(|order| crate::lessons::solo::lessons_of(order, &dir));
        #[cfg(not(feature = "brain"))]
        let (lesson, solo) = (None, None);
        learner = crate::lessons::learn::Teacher::start_from_env(&dir, lesson, solo);
    }
    #[cfg(windows)]
    if let Some(apps) = apps {
        engine = engine.with_apps_pending(apps.first.is_empty());
        engine.extend_apps(apps.first);
        engine = engine.with_app_updates(apps.updates);
    }
    if let Some(events_log) = events_log.as_mut()
        && report_recovered(&engine.recover(), events_log).is_err()
    {
        return ExitCode::FAILURE;
    }
    let cancel = CancelToken::new();
    let mut tally = SessionTokens::default();
    loop {
        // Спрашиваем у мозга перед каждой строкой: так он узнаёт и о том, что умение кончилось.
        #[cfg(feature = "brain")]
        let own = brain.as_mut().and_then(Brain::take_own).map(String::from);
        #[cfg(not(feature = "brain"))]
        let own: Option<String> = None;
        // Мозгу с руками такую фразу не отдать: «удали мои записи голоса» он понял бы как файлы.
        #[cfg(feature = "brain")]
        if own
            .as_deref()
            .is_some_and(alfred_plan::OwnSkill::needs_voice)
        {
            if writeln!(out, "{ONLY_ALOUD}").is_err() {
                return ExitCode::FAILURE;
            }
            continue;
        }
        let line = if own.is_some() {
            own
        } else {
            // Проба не должна угадывать конец хода по тишине: мозг, взявшийся после кода, молчит дольше.
            if show_events && writeln!(out, "{READY}").and_then(|()| out.flush()).is_err() {
                return ExitCode::FAILURE;
            }
            lines.next()
        };
        let Some(line) = line else {
            break;
        };
        let text = line.trim();
        if text.is_empty() {
            continue;
        }
        if crate::is_exit(text) {
            break;
        }
        // «Стоп» после предупреждения снимает выключение; голос делает это сам.
        if alfred_run::is_stop_phrase(text)
            && let Some(said) = kit.call_off_power()
        {
            print_notice(said);
            continue;
        }
        let input = TurnInput {
            text,
            origin: Origin::Owner { channel },
        };
        #[cfg(windows)]
        if let Some(l) = learner.as_ref() {
            l.beat(crate::lessons::learn::Beat::Wake);
        }
        let reply = engine.handle(input, &cancel);
        #[cfg(windows)]
        if let Some(l) = learner.as_ref() {
            l.beat(crate::lessons::learn::Beat::Done);
        }
        if let Some(events_log) = events_log.as_mut() {
            events_log.record_all(&reply.events);
        }
        tally.observe_all(&reply.events);
        #[cfg(feature = "brain")]
        let brain_off = brain.is_none();
        #[cfg(not(feature = "brain"))]
        let brain_off = true;
        // После «да» остаток относится ко всей прежней просьбе, а не к этому слову.
        let whole = engine.whole(text);
        let text = whole.as_str();
        #[cfg(feature = "brain")]
        if let Some(brain) = brain.as_mut().filter(|_| !reply.needs_brain) {
            brain.done_without(text, &reply.events);
        }
        // Сделанное кодом видно сразу.
        if !reply.needs_brain && print_reply(out, &reply, show_events, brain_off).is_err() {
            return ExitCode::FAILURE;
        }
        // Чего код не понял: сначала выученный навык (без модели и без токенов), потом мозг.
        if let Some(rest) = reply.for_brain(text) {
            let owner = Origin::Owner { channel };
            let run = engine.run_skill_rest((text, rest), &reply, owner, &cancel);
            // Навык подвёл и понижен: попытка видна в журнале, дальше мозг в том же ходу.
            if let SkillRun::Done(plan) | SkillRun::Failed(plan) = &run {
                if let Some(events_log) = events_log.as_mut() {
                    events_log.record_all(&plan.events);
                }
                tally.observe_all(&plan.events);
            }
            if let SkillRun::Done(plan) = &run {
                #[cfg(feature = "brain")]
                if let Some(brain) = brain.as_mut() {
                    brain.done_without(rest, &plan.events);
                }
                if print_skill(out, plan, show_events).is_err() {
                    return ExitCode::FAILURE;
                }
                continue;
            }
        }
        if reply.needs_brain && print_reply(out, &reply, show_events, brain_off).is_err() {
            return ExitCode::FAILURE;
        }
        #[cfg(feature = "brain")]
        if let (Some(rest), Some(brain)) = (reply.for_brain(text), brain.as_mut()) {
            let asked = brain.ask_rest(&mut engine, text, rest, &cancel);
            note_asked(&asked, events_log.as_mut(), &mut tally);
            if let Asked::Plan(plan, _) = &asked {
                brain.forget_if_asked(&plan.events);
            }
            if print_asked(out, &asked, show_events).is_err() {
                return ExitCode::FAILURE;
            }
        }
        #[cfg(feature = "brain")]
        if let Some(news) = brain.as_mut().and_then(Brain::take_notice)
            && writeln!(out, "{news}").is_err()
        {
            return ExitCode::FAILURE;
        }
    }
    if tally.print_summary(out).is_err() {
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

/// Разобрать действия, начатые до сбоя, записать итоги и сообщить их число.
fn report_recovered(recovered: &[TurnEvent], events_log: &mut EventLog) -> io::Result<()> {
    events_log.record_all(recovered);
    writeln!(
        io::stdout().lock(),
        "(журнал: восстановлено итогов — {})",
        recovered.len()
    )
}

/// Открыть папку журнала: создать, если её нет.
pub(crate) fn open_journal(dir: &Path) -> io::Result<(FileIntentLog, EventLog)> {
    std::fs::create_dir_all(dir)?;
    Ok((
        FileIntentLog::open(&dir.join("intents.jsonl"))?,
        EventLog::open(&dir.join("events.jsonl"))?,
    ))
}

/// Записать события плана мозга в журнал и учёт токенов.
#[cfg(feature = "brain")]
fn note_asked(asked: &Asked, events_log: Option<&mut EventLog>, tally: &mut SessionTokens) {
    if let Asked::Plan(plan, _) = asked {
        if let Some(log) = events_log {
            log.record_all(&plan.events);
        }
        tally.observe_all(&plan.events);
    }
}

/// Печать ответа выученного навыка: пометка об источнике и ноль токенов.
fn print_skill(
    out: &mut impl Write,
    plan: &alfred_turn::PlanReply,
    show_events: bool,
) -> io::Result<()> {
    writeln!(out, "(навык, токенов 0)")?;
    if !plan.text.is_empty() {
        writeln!(out, "{}", plan.text)?;
    }
    if let Some(read) = plan.aloud() {
        writeln!(out, "{read}")?;
    }
    if show_events {
        print_events(out, &plan.events)?;
    }
    out.flush()
}

/// Печать ответа мозга: текст плана, при `--events` события, пометка о сбое.
#[cfg(feature = "brain")]
fn print_asked(out: &mut impl Write, asked: &Asked, show_events: bool) -> io::Result<()> {
    match asked {
        Asked::Plan(plan, note) => {
            if !plan.text.is_empty() {
                writeln!(out, "{}", plan.text)?;
            }
            if let Some(read) = plan.aloud() {
                writeln!(out, "{read}")?;
            }
            if show_events {
                print_events(out, &plan.events)?;
            }
            if let Some(note) = note {
                writeln!(out, "{note}")?;
            }
        }
        Asked::Unavailable(note) => {
            writeln!(
                out,
                "{}",
                note.unwrap_or("(не понял кодом; мозг недоступен)")
            )?;
        }
    }
    out.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn real_mode_always_has_a_journal_on_disk() {
        let data = Path::new("data");
        assert_eq!(
            journal_dir(None, true, Some(data)),
            Ok(Some(data.join("journal")))
        );
        assert_eq!(
            journal_dir(Some(Path::new("j")), true, Some(data)),
            Ok(Some(PathBuf::from("j")))
        );
        assert_eq!(journal_dir(None, false, Some(data)), Ok(None));
        assert_eq!(journal_dir(None, true, None), Err(()));
    }
}
