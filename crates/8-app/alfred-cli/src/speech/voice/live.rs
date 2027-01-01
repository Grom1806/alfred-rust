//! Живая голосовая цепь на Windows: сборка движка, дел и цикла голоса, печать событий.

mod call;
mod computer;
mod ear;
mod first;
mod fish;
mod ring;
mod speed;
mod tts;
mod typed;
mod watch;

use std::io::{self, IsTerminal as _, Write as _};
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::mpsc::{Sender, channel, sync_channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use alfred_ear::{GigasttConfig, GigasttRecognizer, GigasttServer};
use alfred_journal::EventLog;
use alfred_run::{CodeOf, CodePane, LoopEvent, Notice, VoiceLoop};
use alfred_turn::{CodeCard, CodeClick, FinalMode, SystemClock, TurnConfig, TurnEngine};
use alfred_voice::{Manner, Tts as _};
use alfred_windows::WindowsDesktop;

pub(crate) use self::computer::{russian, say};
pub(crate) use self::ear::start_server;
use self::ear::{build_ear, with_second_ear};
pub(crate) use self::fish::run as voice_key;
pub(crate) use self::speed::run as voice_speed;
use self::tts::make_tts;
use self::watch::{open_mic, wait_for_quit};
use super::VoiceOpts;
use crate::app::leave;
use crate::commands::repl::{journal_dir, open_journal};
use crate::commands::tasks::ReportNews;
use crate::setup::log::CliLog;
use crate::speech::face::{Face, FacedLog, FacedTts, Hidden, Programs, beside};
use crate::speech::io::{LoopPrinter, beat_of};
use crate::speech::panes::{CodeAsk, CodeRow, Panes, Pressed};

/// Кадров микрофона в очереди (20 мс каждый): 30 с запаса, около 1 МБ в худшем случае. Пока
/// действие кода держит цикл (окно открывается до 5 с), слова хозяина ждут, а не теряются.
const MIC_QUEUE: usize = 1500;
/// Непустое значение переменной окружения.
fn env_nonempty(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}

/// Столько без мыши и клавиатуры, и рассказывать, скорее всего, некому, секунд.
const AWAY: u64 = 10 * 60;

/// Занят ли хозяин: окно во весь экран (игра, фильм, показ), звонок, экран заперт или за компьютером
/// никого. Сколько бы ни длился звонок, переписка в нём вслух не звучит.
fn owner_busy() -> bool {
    let m = alfred_windows::machine_state();
    m.fullscreen
        || alfred_windows::screen_locked()
        || m.idle_secs.is_some_and(|s| s >= AWAY)
        || alfred_windows::display_required()
}

/// Вопрос о коде из почты в окне Альфреда.
struct CodeAsker(Panes);

impl CodePane for CodeAsker {
    fn show(&mut self, card: &CodeCard, code_of: &mut CodeOf<'_>) {
        let row = |row: &alfred_turn::CodeRow| CodeRow {
            from: row.from.to_string(),
            ago: row.ago,
            ours: row.ours,
        };
        let ask = CodeAsk {
            place: card.place.to_string(),
            left: card.until.saturating_duration_since(Instant::now()),
            rows: card.rows.iter().map(row).collect(),
        };
        self.0.code(&ask, code_of);
    }

    fn hide(&mut self) {
        self.0.hide_code();
    }

    fn clicked(&mut self) -> Option<CodeClick> {
        match self.0.take_code()? {
            Pressed::Code(row) => Some(CodeClick::Put(row)),
            Pressed::CodeClosed => Some(CodeClick::Close),
            _ => None,
        }
    }
}

/// Дела хозяина и, если есть банк голоса, повторяющееся дело дообучения слуха.
fn start_tasks(
    data: Option<&Path>,
    deliver: &crate::commands::tasks::Deliver,
    kit: &crate::hands::Kit,
    bank: Option<&Arc<alfred_voice_records::Bank>>,
) -> Option<crate::commands::tasks::Tasks> {
    let d = data?;
    let train = bank.map(|b| crate::speech::train::hook(Arc::clone(b), d));
    let tasks = crate::commands::tasks::start_with(
        &d.join("tasks"),
        deliver,
        &kit.link,
        crate::setup::engine::step_factory(true, kit.clone()),
        train,
    )?
    .with_system(Arc::clone(&kit.system))
    .watching(kit.senses.clone());
    if bank.is_some() {
        crate::speech::train::ensure_task(&tasks);
    }
    Some(tasks)
}

/// Банк голоса в папке данных. `ALFRED_VOICEBANK=0` выключает; печатается только состояние.
fn open_bank(data: Option<&Path>) -> Option<Arc<alfred_voice_records::Bank>> {
    let dir = data?.join("voicebank");
    let bank = alfred_voice_records::Bank::from_env(&dir);
    match &bank {
        Some(b) if b.is_off() => eprintln!("банк голоса: выключен, прежние записи целы"),
        Some(b) if b.is_paused() => eprintln!("банк голоса: не записываю, так сказал хозяин"),
        Some(_) => eprintln!("банк голоса: записываю фразы (ALFRED_VOICEBANK=0 выключает)"),
        None => eprintln!("банк голоса: выключен"),
    }
    if alfred_voice_records::autotrain::active_model(data?).is_some() {
        eprintln!("дообученная модель слуха выбрана (voice-model.json)");
    }
    bank.map(Arc::new)
}

/// Сервер слуха и соединение с ним, поднятые в своём потоке.
fn raise_hearing(
    opts: &VoiceOpts,
) -> JoinHandle<Result<(GigasttServer, GigasttRecognizer), String>> {
    let opts = opts.clone();
    std::thread::spawn(move || {
        let (server, addr) = start_server(&opts)?;
        GigasttRecognizer::connect(GigasttConfig::new(addr))
            .map(|rec| (server, rec))
            .map_err(|e| format!("Не слышу: слух не подключился ({e})"))
    })
}

/// Голосовой режим целиком. Выход: строка «выход» (или конец ввода) в стандартном вводе.
pub(crate) fn run(opts: &VoiceOpts) -> ExitCode {
    match run_inner(opts) {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("{msg}");
            // Окно, открытое ярлыком, закрылось бы раньше, чем строку успеют прочесть.
            if io::stdin().is_terminal() {
                eprintln!("Нажмите Enter, чтобы закрыть.");
                let _ = io::stdin().read_line(&mut String::new());
            }
            ExitCode::FAILURE
        }
    }
}

#[allow(clippy::too_many_lines)]
fn run_inner(opts: &VoiceOpts) -> Result<(), String> {
    // «Говори медленнее» переживает перезапуск.
    let manner = crate::setup::data::process_data_dir()
        .map_or_else(Manner::default, |d| Manner::kept_in(d.join("voice.txt")));
    let mut tts = make_tts(opts, manner.clone());
    let ring = ring::make(&manner, tts.sound_probe());
    // Модель слуха грузится дольше всего остального: пусть грузится, пока собирается оно.
    let hearing = raise_hearing(opts);
    // «Не показывай это» тоже.
    let hidden = crate::setup::data::process_data_dir()
        .map_or_else(Hidden::default, |d| Hidden::kept_in(d.join("shown.txt")));
    let face = opts
        .face
        .then(beside)
        .flatten()
        .and_then(|exe| Face::start(&exe, tts.sound_probe(), hidden));
    if let Some(f) = face.clone() {
        // Из потока звука только число в очередь: лицо звук не задержит.
        let _ = alfred_windows::on_level(move |v| f.level(v));
    }
    // Без лица картину показать негде, и на вопросы отвечает обычный мозг.
    #[cfg(feature = "brain")]
    let shows = face.is_some() && env_nonempty("ALFRED_SHOW").is_none_or(|v| v != "0");
    // И за стол для беседы без него сесть некому.
    #[cfg(feature = "brain")]
    let talks = shows && env_nonempty("ALFRED_TALK").is_none_or(|v| v != "0");

    let data = crate::setup::data::process_data_dir();
    // Голос всегда с настоящими руками: журнал на диске обязателен.
    let journal = journal_dir(opts.journal.as_deref(), true, data.as_deref())
        .map_err(|()| "журнал не открыт: нет папки данных, назовите её через --journal")?;
    let (log, mut events_log) = match journal.as_deref() {
        Some(dir) => {
            let (l, e) =
                open_journal(dir).map_err(|e| format!("журнал не открыт: {}", e.kind()))?;
            (CliLog::File(l), Some(e))
        }
        None => (CliLog::Memory(alfred_turn::MemoryIntentLog::new()), None),
    };
    let mut desktop = WindowsDesktop::new();
    if let Some(f) = face.clone() {
        let escort = alfred_windows::Escort::new(move |c| f.carries(c.window, c.from, c.to));
        desktop = desktop.with_escort(escort);
    }
    // Руки в мир: настоящий Chrome Альфреда, файлы, память, дела.
    // Банк голоса: записи фраз с проверенными подписями, только на этом ПК.
    let bank = open_bank(data.as_deref());
    let mut kit = crate::hands::Kit::open(true, data.as_deref());
    if let Some(b) = &bank {
        kit.own_recordings(Arc::clone(b));
    }
    // Окна: плеер, код из почты, «Мои данные» и свои. Их процесс поднимется с первым из них.
    let home = crate::setup::data::owner_dir();
    let panes = Panes::new(
        beside(),
        data.as_deref(),
        home.as_deref(),
        kit.pocket.clone(),
    );
    panes.ringing(&ring, ring::is_full);
    // Любая установленная программа, не только встроенные: индекс собирается в фоне.
    let apps = crate::setup::apps::start(&desktop);
    let programs = Programs {
        name: crate::setup::apps::name_of,
        icon: crate::setup::apps::icon_of,
    };
    let mut engine = TurnEngine::new(
        desktop,
        SystemClock::new(),
        FacedLog::new(log, face.clone(), programs),
        // Голос говорит цепочками («открой блокнот и закрой хром»): исполняем все действия.
        TurnConfig {
            final_mode: FinalMode::AllClauses,
            ..TurnConfig::default()
        },
    )
    .with_hands(std::sync::Arc::new(WindowsDesktop::new()))
    .with_explorer(std::sync::Arc::new(WindowsDesktop::new()))
    .with_eyes(std::sync::Arc::new(WindowsDesktop::new()))
    .with_settings(std::sync::Arc::new(crate::setup::os_settings::OsSettings))
    .with_own_player(Arc::new(panes.clone()))
    .with_own_windows(Arc::new(panes.clone()));
    engine = kit.attach(engine);
    if let Some(f) = face.clone() {
        // Без лица показать красное негде, и полный доступ тогда не включается.
        engine = engine.with_alarm(Arc::new(f.clone()));
        engine = engine.with_observer(Arc::new(move |detail| f.learn(detail)));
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
    // Выученные навыки: знакомая фраза исполняется без модели.
    if let Some(book) = data
        .as_deref()
        .and_then(|d| alfred_turn::SkillBook::open(&d.join("skills")).ok())
    {
        engine = engine.with_skills(book);
    }
    if let Some(diary) = data
        .as_deref()
        .and_then(|d| alfred_turn::Diary::open(&d.join("skills")).ok())
    {
        engine = engine.with_diary(diary);
    }
    if let Some(book) = crate::setup::data::kept_pages(data.as_deref()) {
        engine = engine.with_pages(book);
    }
    // Оборванное долгое дело переживает перезапуск: «продолжи».
    if let Some(d) = data.as_deref() {
        engine = engine.with_checkpoint_file(d.join("checkpoint.txt"));
        engine = engine.with_safety_file(d.join("safety.txt"));
    }
    // Карты программ: горячие клавиши для «нажми …» и фоновое обучение на событиях цикла.
    let maps = crate::lessons::learn::maps_dir(std::env::var_os("LOCALAPPDATA"));
    if let Some(dir) = maps.as_deref() {
        engine = engine.with_maps(alfred_turn::MapStore::new(dir));
        #[cfg(feature = "brain")]
        if opts.use_brain
            && let Some(order) = crate::mind::config::parse_order(&opts.brain_order)
        {
            engine = crate::lessons::leaves::attach(engine, order, dir, data.as_deref());
        }
        alfred_app_commands::install(crate::lessons::school::places(dir).0);
    }
    engine = engine.with_apps_pending(apps.first.is_empty());
    engine.extend_apps(apps.first);
    engine = engine.with_app_updates(apps.updates);
    let ready = hearing
        .join()
        .unwrap_or_else(|_| Err("Не слышу: слух не запустился".to_owned()));
    let (mut server, rec) = match ready {
        Ok(ready) => ready,
        Err(why) => {
            tts.say_and_wait("Я не слышу: слух не запустился. Причина написана в моём окне.");
            return Err(why);
        }
    };
    let mut tts = FacedTts::new(tts, face.clone());
    // После слуха: без него запуск на этом кончается, а прерванное дело уже числилось бы разобранным.
    if let Some(j) = events_log.as_mut() {
        let recovered = engine.recover();
        j.record_all(&recovered);
    }

    let (ev_tx, ev_rx) = channel::<LoopEvent>();
    let last_event = ev_tx.clone();
    let show = opts.show_events;
    #[cfg(feature = "brain")]
    let (lesson, solo) = maps
        .as_deref()
        .filter(|_| opts.use_brain)
        .and_then(|dir| {
            let order = crate::mind::config::parse_order(&opts.brain_order)?;
            Some(crate::lessons::solo::lessons_of(order, dir))
        })
        .unwrap_or_default();
    #[cfg(not(feature = "brain"))]
    let (lesson, solo) = (None, None);
    let learner = maps
        .as_deref()
        .and_then(|dir| crate::lessons::learn::Teacher::start_from_env(dir, lesson, solo));
    // Напоминания приходят голосом: исполнитель кладёт текст в очередь, цикл говорит.
    let (notice_tx, notice_rx) = channel::<Notice>();
    let (hearing_tx, wish_tx) = (notice_tx.clone(), notice_tx.clone());
    let remind_tx = notice_tx.clone();
    let deliver: crate::commands::tasks::Deliver = std::sync::Arc::new(move |text| {
        let _ = notice_tx.send(Notice::Once(text.to_owned()));
    });
    let tell_hearing = move |text: &str| {
        let _ = hearing_tx.send(Notice::Hearing(text.to_owned()));
    };
    if std::env::var_os(crate::app::guard::RAISED).is_some() {
        deliver("Я упал и поднялся сам. Если дело осталось незаконченным, скажите «продолжи».");
    }
    let calls = call::call_key(opts, &deliver);
    let (stop_kit, stop_say) = (kit.clone(), Arc::clone(&deliver));
    // «Стоп» после предупреждения снимает выключение.
    let study = maps.as_deref().map(alfred_turn::MapStore::new);
    let on_stop = move || {
        if let Some(said) = stop_kit.call_off_power() {
            stop_say(said);
            return;
        }
        // Урок ещё идёт или только что уступил этому же слову: значит «стоп» о нём.
        if let Some(saved) = study.as_ref().and_then(alfred_turn::MapStore::halt_study) {
            stop_say(match saved {
                Ok(()) => alfred_turn::STUDY_OFF,
                Err(_) => alfred_turn::STUDY_UNSAVED,
            });
        }
    };
    let hold = face.clone();
    let printer = std::thread::spawn(move || {
        print_events(
            &ev_rx,
            show,
            events_log,
            learner.as_ref(),
            face.as_ref(),
            &on_stop,
        );
    });

    let mut ear = build_ear(rec);
    // Второй слух подключается после: запись первого знакомства с ПК не уходит.
    let typed = typed::is_on();
    let first = data
        .as_deref()
        .filter(|_| !typed)
        .map(|d| first::meet(d, &mut ear, &mut tts, &mut engine, hold.as_ref()));
    #[allow(unused_mut)]
    let mut voice_loop = VoiceLoop::new(
        with_second_ear(ear, data.as_deref()),
        engine,
        tts,
        Some(ev_tx),
    )
    .with_manner(manner)
    .with_ring(ring.clone());
    if let Some(first) = first {
        voice_loop = voice_loop.with_first_phrases(first);
    }
    // Кому сказано: имя или окно разговора, «не слушай». Без правила он отвечал бы и видео на соседнем
    // экране; ALFRED_ADDRESSING=0 его выключает.
    if env_nonempty("ALFRED_ADDRESSING").is_none_or(|v| v != "0") {
        let window_ms = env_nonempty("ALFRED_ADDRESSING_WINDOW_S")
            .and_then(|v| v.parse::<u32>().ok())
            .map_or(10_000, |s| s.clamp(1, 120) * 1000);
        voice_loop = voice_loop.with_addressing(alfred_run::AddressingConfig { window_ms });
        eprintln!(
            "обращение: слушаю по имени и {} с после ответа",
            window_ms / 1000
        );
    }
    // Выученные исправления слуха и имена из памяти для словаря горячих слов.
    if let Some(store) = data
        .as_deref()
        .and_then(|d| alfred_memory::HeardStore::open(&d.join("heard")).ok())
    {
        voice_loop = voice_loop.with_heard_store(store);
    }
    if let Some(m) = kit.shared_memory.as_ref() {
        voice_loop = voice_loop.with_hot_names(&crate::hands::memory::person_names(m));
    }
    #[cfg(feature = "brain")]
    if opts.use_brain {
        let order = crate::mind::config::parse_order(&opts.brain_order).unwrap_or_default();
        let cfg = TurnConfig {
            final_mode: FinalMode::AllClauses,
            ..TurnConfig::default()
        };
        let memory = kit.shared_memory.clone();
        // Свои фразы Альфред каждый раз говорит по-другому; придумывает их Claude, пока тихо.
        // Без Claude говорит запас первого дня.
        if let Some(lively) = crate::mind::lively::open(data.as_deref()) {
            voice_loop = voice_loop.with_lively(lively.clone());
            if order.contains(&crate::mind::config::Backend::Claude) {
                crate::mind::lively::feed(lively, || {
                    alfred_windows::machine_state().fullscreen || alfred_windows::display_required()
                });
            }
        }
        if let Some(dir) = data.as_deref() {
            voice_loop = voice_loop.with_own_words(dir.join("own-words.txt"));
        }
        // Выключено, пока на ПК не сравнили, сколько верных дел с этим и без этого (`--follow`).
        voice_loop =
            voice_loop.with_follow(env_nonempty("ALFRED_FOLLOW").is_some_and(|v| v == "1"));
        voice_loop = if shows {
            let doer = crate::mind::brain::build_with_teller(&order, &cfg, memory.clone(), talks);
            let mut voice_loop = voice_loop.with_brain(doer);
            if talks {
                let (order, memory) = (order.clone(), memory.clone());
                voice_loop = voice_loop
                    .with_talker(move || crate::mind::brain::talker(&order, &cfg, memory.clone()));
            }
            let voice_loop = voice_loop
                .with_teller(move || crate::mind::brain::teller(&order, &cfg, memory.clone()));
            // Рассказы повторяются без мозга; лежат рядом с памятью.
            match data.as_deref() {
                Some(dir) => voice_loop.with_shelf(dir.join("shows")),
                None => voice_loop,
            }
        } else {
            voice_loop.with_brain(crate::mind::brain::build(&order, &cfg, memory))
        };
    }
    kit.link.ringing(ring);
    let _tasks = start_tasks(
        data.as_deref(),
        &deliver,
        &kit,
        bank.as_ref().filter(|b| !b.is_off()),
    )
    .map(|t| {
        t.reminding(Arc::new(move |text| {
            let _ = remind_tx.send(Notice::Remind(text.to_owned()));
        }))
        .reporting(Arc::new(move |news, wish| {
            let wish = wish.to_owned();
            let _ = wish_tx.send(match news {
                ReportNews::Due => Notice::Wish(wish),
                ReportNews::Off => Notice::NoWish(wish),
            });
        }))
    });
    let say = Arc::clone(&deliver);
    let phrases = typed.then(typed::phrases);
    let (over_tx, over) = channel();
    voice_loop = voice_loop
        .with_notices(notice_rx)
        .with_busy(owner_busy)
        .with_code_pane(CodeAsker(panes.clone()))
        .with_presses(move || {
            let typed = phrases.as_ref().and_then(|p| typed::next(p, &over_tx));
            typed.or_else(|| panes.phrase(|why| say(why)))
        });
    if let Some(calls) = calls {
        voice_loop = voice_loop.with_calls(calls);
    }
    if let Some(b) = &bank {
        let dir = b.dir().to_owned();
        voice_loop = voice_loop
            .with_voicebank(Arc::clone(b))
            // Итог дообучения говорится один раз, когда хозяин в следующий раз заговорит.
            .with_announcer(move || alfred_voice_records::autotrain::take_announcement(&dir));
    }

    let leaving = voice_loop.leaving();
    let (mic_tx, mic_rx) = sync_channel(MIC_QUEUE);
    if typed {
        eprintln!("печатная проба: микрофон закрыт, фразы беру из ввода");
        let worker = voice_loop.spawn(mic_rx);
        typed::keep_quiet(&mic_tx, &worker, &over);
        leaving.cancel();
        drop(mic_tx);
        say_goodbye(worker, printer, &last_event);
        if let Some(b) = &bank {
            b.flush();
        }
        return Ok(());
    }
    // Без микрофона не выходим: его подключат или разрешат, и слух заработает сам.
    let mut mic = open_mic(&mic_tx)
        .inspect(|_| eprintln!("слушаю; для выхода введите «выход»"))
        .map_err(|why| eprintln!("{why}"))
        .ok();
    let worker = voice_loop.spawn(mic_rx);

    wait_for_quit(&mut mic, &mic_tx, &worker, &mut server, opts, &tell_hearing);

    // Сначала цикл узнаёт о выходе, потом закрытый микрофон его будит.
    leaving.cancel();
    drop(mic);
    drop(mic_tx);
    say_goodbye(worker, printer, &last_event);
    if let Some(b) = &bank {
        b.flush();
    }
    Ok(())
}

/// Сколько ждать, пока цикл бросит ход: дальше журнал дописывается без него.
const LOOP_ENDS: Duration = Duration::from_secs(1);

/// Проститься с циклом и дописать журнал. Начатую запись файла хозяина цикл доводит до конца.
fn say_goodbye<T>(worker: JoinHandle<T>, printer: JoinHandle<()>, last_event: &Sender<LoopEvent>) {
    leave::begin(leave::GRACE);
    let until = Instant::now() + LOOP_ENDS;
    while !worker.is_finished() && (Instant::now() < until || alfred_exec::unfinished()) {
        std::thread::sleep(Duration::from_millis(10));
    }
    let _ = last_event.send(LoopEvent::Leaving);
    let _ = printer.join();
    if worker.is_finished() {
        // Голос и мозг уходят вместе с циклом: их конца журнал не ждёт.
        drop(worker.join());
    }
}

/// Поток печати: события цикла до закрытия канала.
fn print_events(
    rx: &std::sync::mpsc::Receiver<LoopEvent>,
    show: bool,
    journal: Option<EventLog>,
    learner: Option<&crate::lessons::learn::Teacher>,
    face: Option<&Face>,
    on_stop: &dyn Fn(),
) {
    let mut printer = LoopPrinter::new(show, journal);
    let mut out = io::stdout().lock();
    // Блокируемся на канале: пока событий нет, поток спит и ничего не опрашивает.
    while let Ok(event) = rx.recv() {
        if matches!(event, LoopEvent::Leaving) {
            break;
        }
        if let Some(f) = face {
            f.observe(&event);
        }
        if matches!(event, LoopEvent::Stopped) {
            on_stop();
        }
        if printer.handle(&mut out, &event).is_err() {
            return;
        }
        if let Some(l) = learner {
            l.beat(beat_of(&event));
        }
    }
    if let Some(summary) = printer.summary() {
        let _ = writeln!(out, "{summary}");
    }
}
