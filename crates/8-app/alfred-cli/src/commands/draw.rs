//! Рисование: `alfred --draw-test render|svg|paint ФАЙЛ …` (без мозга, для проверки) и руки
//! рисования для движка хода: мозг даёт SVG, он рендерится, сохраняется хозяину в
//! «Изображения\\Alfred» и вставляется в программу или открывается.
//!
//! Ни SVG, ни тема не попадают в журнал и историю.

use std::process::ExitCode;

#[cfg(feature = "brain")]
#[cfg_attr(not(windows), allow(dead_code))]
mod listen;
mod objects;

fn print(text: &str) {
    let _ = crate::setup::out::print_line(text);
}

/// Прочитать SVG из файла: не больше предела проверки.
fn read_svg(path: &str) -> Result<String, String> {
    use std::io::Read as _;
    let file = std::fs::File::open(path).map_err(|e| format!("не открыть файл: {}", e.kind()))?;
    let mut text = String::new();
    file.take(alfred_draw::MAX_RICH_BYTES as u64 + 1)
        .read_to_string(&mut text)
        .map_err(|e| format!("не прочитать файл: {}", e.kind()))?;
    Ok(text)
}

/// `render ФАЙЛ.svg ВЫХОД.png`, а на Windows ещё `svg ФАЙЛ [ПРОГРАММА]` и `paint ФАЙЛ`.
pub(crate) fn run_test(
    mode: &str,
    path: &str,
    extra: Option<&str>,
    main_day: Option<&str>,
) -> ExitCode {
    if mode == "palette" {
        return palette_diag(path);
    }
    if matches!(mode, "learn" | "scene" | "scene-bare" | "theme") {
        return report(objects::test(mode, path, extra, main_day));
    }
    report(read_svg(path).and_then(|svg| match mode {
        "render" => {
            let out = extra.ok_or("render: укажите выходной PNG")?;
            let started = std::time::Instant::now();
            let image = alfred_draw::render(&svg).map_err(|e| format!("SVG не принят: {e}"))?;
            std::fs::write(out, &image.png)
                .map_err(|e| format!("не записать PNG: {}", e.kind()))?;
            Ok(format!(
                "{}x{}, {} мс",
                image.width,
                image.height,
                started.elapsed().as_millis()
            ))
        }
        "plan" => plan_test(&svg, extra.ok_or("plan: укажите выходной PNG")?),
        "tune" => tune_test(&svg),
        _ => windows_test(mode, &svg, extra),
    }))
}

fn report(done: Result<String, String>) -> ExitCode {
    match done {
        Ok(text) => {
            print(&format!("draw-test: {text}"));
            ExitCode::SUCCESS
        }
        Err(why) => {
            print(&format!("draw-test: не вышло: {why}"));
            ExitCode::FAILURE
        }
    }
}

/// `palette ВЫХОД.txt`: разбор поиска палитры в своём новом окне Paint, отчёт в файл.
#[cfg(windows)]
fn palette_diag(out: &str) -> ExitCode {
    use alfred_windows::{WinDraw, WindowsDesktop};
    let hands = WinDraw::new(WindowsDesktop::new());
    match hands.palette_diag(&|| false) {
        Ok(text) => match std::fs::write(out, &text) {
            Ok(()) => {
                print(&format!("draw-test: отчёт записан, {} байт", text.len()));
                ExitCode::SUCCESS
            }
            Err(e) => {
                print(&format!("draw-test: не записать отчёт: {}", e.kind()));
                ExitCode::FAILURE
            }
        },
        Err(why) => {
            print(&format!("draw-test: не вышло: {why:?}"));
            ExitCode::FAILURE
        }
    }
}

#[cfg(not(windows))]
fn palette_diag(_out: &str) -> ExitCode {
    print("draw-test: этот режим только на Windows");
    ExitCode::FAILURE
}

/// Лист для расчёта без Paint: обычный холст.
const SHEET: alfred_draw::CanvasRect = alfred_draw::CanvasRect {
    left: 0,
    top: 0,
    right: 1152,
    bottom: 648,
};

/// Тренировка живописи на виртуальном листе: тот же порядок проб, что и в настоящей программе.
struct PaintDrill<'a> {
    image: &'a alfred_draw::Image,
    log: Vec<String>,
}

impl alfred_lessons::Drill for PaintDrill<'_> {
    type Way = alfred_draw::Style;

    fn reset(&mut self) -> bool {
        true
    }

    fn attempt(&mut self, way: &Self::Way) -> Option<alfred_lessons::Trial> {
        let p = alfred_draw::paint_plan(self.image, SHEET, way)?;
        self.log.push(format!(
            "кистей {}, цветов {}, предел {}: сходство {:.1}, мазков {}, точек {}",
            way.brushes.len(),
            way.colors,
            way.max_strokes,
            p.score,
            p.plan.strokes.len(),
            p.plan.points()
        ));
        Some(alfred_lessons::Trial {
            // Узнаваемость — меньшее из общего сходства и сходства в деталях.
            score: p.score.min(p.detail),
            // Мышь тратит время на каждую точку пути.
            cost: u32::try_from(p.plan.points()).unwrap_or(u32::MAX),
        })
    }
}

/// Подобрать живопись под рисунок: лучшая похожесть, а среди равных самая дешёвая.
fn tune_test(svg: &str) -> Result<String, String> {
    use alfred_draw::Style;
    let image = alfred_draw::render(svg).map_err(|e| format!("SVG не принят: {e}"))?;
    let way = |brushes: &[u8], colors, max_strokes| Style {
        brushes: brushes.to_vec(),
        colors,
        max_strokes,
        ..Style::default()
    };
    let ways = [
        way(&[3], 20, 24_000),
        way(&[18, 6, 3], 20, 6_000),
        way(&[40, 18, 8, 4, 2], 28, 6_000),
        way(&[40, 18, 8, 4, 2], 28, 12_000),
        way(&[40, 18, 8, 4, 2], 28, 24_000),
        way(&[40, 18, 8, 4, 2], 48, 12_000),
        way(&[40, 18, 8, 4, 2, 1], 48, 40_000),
    ];
    let mut drill = PaintDrill {
        image: &image,
        log: Vec::new(),
    };
    let budget = alfred_lessons::Budget {
        // Полтора пункта сходства на рисунке не видны, а мазков вдвое меньше.
        same: 1.5,
        ..alfred_lessons::Budget::default()
    };
    let learned = alfred_lessons::practice(&mut drill, &ways, 70.0, budget);
    for line in &drill.log {
        print(line);
    }
    Ok(match learned {
        alfred_lessons::Learned::Best { way, trial } => {
            format!("освоено: способ {}, сходство {:.1}", way + 1, trial.score)
        }
        other => format!("цель не взята: {other:?}"),
    })
}

/// Рассчитать живопись слоями без Paint: сколько мазков и насколько похоже выйдет.
fn plan_test(svg: &str, out: &str) -> Result<String, String> {
    let image = alfred_draw::render(svg).map_err(|e| format!("SVG не принят: {e}"))?;
    let started = std::time::Instant::now();
    let p = alfred_draw::paint_plan(&image, SHEET, &alfred_draw::Style::default())
        .ok_or("холст не подходит")?;
    let took = started.elapsed().as_millis();
    let png = p.preview.png().ok_or("PNG не собрался")?;
    std::fs::write(out, png).map_err(|e| format!("не записать PNG: {}", e.kind()))?;
    Ok(format!(
        "мазков {}, точек {}, цветов {}, сходство {:.1} из 100, расчёт {took} мс",
        p.plan.strokes.len(),
        p.plan.points(),
        p.palette.len(),
        p.score
    ))
}

#[cfg(windows)]
fn windows_test(mode: &str, svg: &str, app: Option<&str>) -> Result<String, String> {
    use alfred_windows::{WinDraw, WindowsDesktop};

    let hands = WinDraw::new(WindowsDesktop::new());
    match mode {
        "paint" => paint_test(&hands, svg, app),
        "svg" => {
            let image = alfred_draw::render(svg).map_err(|e| format!("SVG не принят: {e}"))?;
            let app = app
                .and_then(alfred_domain::AppId::new)
                .ok_or("svg: укажите программу (figma, paint, winword…)")?;
            match hands.deliver(&app, svg, &image, &|| false) {
                Ok(Some((name, seen))) => Ok(format!("вставка в {name}, видно: {seen:?}")),
                Ok(None) => Err("программа не открыта".to_owned()),
                Err(e) => Err(format!("вставка: {e:?}")),
            }
        }
        _ => Err("режим render, svg или paint".to_owned()),
    }
}

/// Живопись в Paint и проверка по снимку холста: сходство с расчётом и с образцом, время, мазки,
/// смены цвета. `shots` — папка для кадров на трети работы и в конце.
#[cfg(windows)]
fn paint_test(
    hands: &alfred_windows::WinDraw,
    svg: &str,
    shots: Option<&str>,
) -> Result<String, String> {
    let image = alfred_draw::render(svg).map_err(|e| format!("SVG не принят: {e}"))?;
    let dir = shots.map(std::path::Path::new);
    if let Some(dir) = dir {
        std::fs::create_dir_all(dir).map_err(|e| format!("папка кадров: {}", e.kind()))?;
    }
    // Короткая проверка: ALFRED_DRAW_MAX_STROKES ограничивает число мазков.
    let limit = std::env::var("ALFRED_DRAW_MAX_STROKES")
        .ok()
        .and_then(|v| v.parse::<usize>().ok());
    let started = std::time::Instant::now();
    let done = hands
        .paint(&image, &std::env::temp_dir(), dir, limit, &|| false)
        .map_err(|e| match e {
            alfred_windows::DrawFail::Draw(alfred_draw::DrawError::Stopped(
                alfred_draw::Stop::Hung,
            )) => "программа не успевает".to_owned(),
            other => format!("рисование: {other:?}"),
        })?;
    let seconds = started.elapsed().as_secs_f32();
    let scores = done.shot.as_ref().map_or_else(
        || "снимок холста снять не удалось".to_owned(),
        |shot| {
            if let Some(png) = dir.zip(shot.png()) {
                let _ = std::fs::write(png.0.join("paint_3of3.png"), png.1);
            }
            format!(
                "сходство с расчётом {:.1}, с образцом {:.1} (расчёт обещал {:.1})",
                alfred_draw::score(&done.painting.preview, shot),
                alfred_draw::score(&done.painting.target, shot),
                done.painting.score
            )
        },
    );
    Ok(format!(
        "{scores}; {seconds:.1} с, мазков {}, смен цвета {}, точек отправлено {} ({:.0} в секунду), проверено по конечному пикселю {}, подтверждено {}, самый долгий ответ окна {} мс, кисти {:?}, квадратные до {}",
        done.drawn.strokes,
        done.drawn.color_changes,
        done.drawn.points,
        f64::from(u32::try_from(done.drawn.points).unwrap_or(u32::MAX))
            / f64::from(seconds.max(0.001)),
        done.drawn.checked,
        done.drawn.proven,
        done.drawn.worst_response_ms,
        done.brushes.widths(),
        done.brushes.square_max
    ))
}

#[cfg(not(windows))]
fn windows_test(_mode: &str, _svg: &str, _app: Option<&str>) -> Result<String, String> {
    Err("этот режим только на Windows".to_owned())
}

#[cfg(all(windows, feature = "brain"))]
mod live {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, OnceLock};
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    use alfred_brains::{Brain, BrainRequest};
    use alfred_domain::AppId;
    use alfred_draw::{GenError, Image};
    use alfred_exec::{DraftOf, DrawHands, Drew, HandsError};
    use alfred_windows::{WinDraw, WindowsDesktop};

    use super::listen::{Wait, listen};
    use crate::mind::config::{Backend, Env, Plan, parse_order};

    /// Порядок мозгов, выбранный флагом `--brain-order`.
    static ORDER: OnceLock<Vec<Backend>> = OnceLock::new();

    /// Запомнить порядок мозгов для рисования.
    pub(crate) fn set_order(order: Vec<Backend>) {
        let _ = ORDER.set(order);
    }

    /// Сколько ждём SVG от мозга: богатый рисунок пишется долго.
    const BRAIN_WAIT: Duration = Duration::from_mins(5);
    /// Сколько молчания терпит взгляд на сделанное, если само дело шло ещё меньше.
    const LOOK_QUIET: Duration = Duration::from_secs(4);
    /// Предел ответа в токенах для бэкендов, где он задаётся.
    const MAX_TOKENS: u32 = 32_000;

    /// Сколько заранее поднятый процесс ждёт следующей просьбы, прежде чем освободить память.
    const SPARE_IDLE: Duration = Duration::from_mins(10);

    /// Заранее поднятый мозг для одного системного промпта: холодный старт процесса и промпта
    /// идёт за спиной у хозяина, а не между его фразой и первым токеном. Один на весь процесс,
    /// каждый раз новый и пустой: прошлый документ в разговор не попадает.
    struct Spare {
        system: String,
        brain: Box<dyn Brain>,
        /// Номер заготовки: таймер освобождения не трогает более новую.
        serial: u64,
    }

    static SPARE: Mutex<Option<Spare>> = Mutex::new(None);
    /// Заготовка уже поднимается: второй поток не нужен.
    static WARMING: AtomicBool = AtomicBool::new(false);
    /// Заготовку выбрало слово этой фразы: программа впереди её не заменяет.
    static BY_WORD: AtomicBool = AtomicBool::new(false);
    /// Следующий `draw` меняет документ впереди, даже если его слова на это не похожи.
    static ABOUT_OPEN: AtomicBool = AtomicBool::new(false);
    /// Задание следующего `draw` это слова хозяина целиком; `true`: по ним нужен новый документ.
    static HIS_WORDS: Mutex<Option<bool>> = Mutex::new(None);
    /// Файлы, которые открыло дело перед `draw`, свежий последним.
    static DEED_FILES: std::sync::Mutex<Vec<Box<str>>> = std::sync::Mutex::new(Vec::new());
    /// Прочитанное этой просьбой: по нему следующий `draw` делает документ.
    static SOURCE: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
    static SERIAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    /// Последний из них, который открывает программа `office`.
    fn opened_for(office: alfred_office::App) -> Option<alfred_office::ThisFile> {
        let into = DEED_FILES
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let ours = into.iter().rev().find(|name| office.owns(name));
        ours.map(|name| {
            let path = crate::hands::files::opened_at(name);
            alfred_office::ThisFile::of(
                path.as_deref()
                    .and_then(std::path::Path::to_str)
                    .unwrap_or(name),
            )
        })
    }

    /// Прочитанное для мозга макета. Бесплатному облаку файлы хозяина не показывают.
    fn for_design(text: &alfred_exec::ForeignText) -> String {
        if text.is_empty() || free_cloud() {
            String::new()
        } else {
            alfred_plan::office_source(text.expose())
        }
    }

    /// Прочитанное этой просьбой, строкой для мозга макета; второй раз не отдаётся.
    pub(crate) fn take_source() -> String {
        let mut source = SOURCE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        std::mem::take(&mut source)
    }

    /// Собрать мозг по порядку, выбранному флагом.
    /// Есть ли среди действующих мозгов бесплатное облако: ему из листа хозяина идёт только шапка.
    pub(crate) fn free_cloud() -> bool {
        let Some(order) = ORDER
            .get()
            .cloned()
            .or_else(|| parse_order(crate::DEFAULT_BRAIN_ORDER))
        else {
            return true;
        };
        let env = Env::from_process();
        Plan::decide(&order, &env).has_free_cloud(&env)
    }

    fn assemble() -> Option<Box<dyn Brain>> {
        let order = ORDER
            .get()
            .cloned()
            .or_else(|| parse_order(crate::DEFAULT_BRAIN_ORDER))?;
        let env = Env::from_process();
        let plan = Plan::decide(&order, &env);
        (!plan.active.is_empty()).then(|| plan.assemble(&env))
    }

    /// Поднять в фоне мозг под `system` для следующей просьбы. Старая заготовка заменяется.
    fn respawn(system: &str) {
        let system = system.to_owned();
        std::thread::spawn(move || {
            let Some(mut brain) = assemble() else {
                WARMING.store(false, Ordering::Release);
                return;
            };
            brain.warm(&system);
            WARMING.store(false, Ordering::Release);
            let serial = SERIAL.fetch_add(1, Ordering::Relaxed) + 1;
            if let Ok(mut slot) = SPARE.lock() {
                *slot = Some(Spare {
                    system,
                    brain,
                    serial,
                });
            }
            std::thread::sleep(SPARE_IDLE);
            if let Ok(mut slot) = SPARE.lock()
                && slot.as_ref().is_some_and(|s| s.serial == serial)
            {
                *slot = None;
            }
        });
    }

    /// Закрыть заготовку при выходе: статик сам не освобождается, и процесс мозга пережил бы
    /// Альфреда.
    pub(crate) fn drop_spare() {
        if let Ok(mut slot) = SPARE.lock() {
            *slot = None;
        }
    }

    /// По слову в ещё не законченной фразе поднять процесс мозга для нужной программы Office:
    /// к концу фразы он уже тёплый. Заготовка одна на всё: другая программа её заменяет.
    pub(crate) fn warm_for_phrase(text: &str) {
        let low = text.to_lowercase();
        let asked = alfred_intent::new_document(text);
        let asked = asked.and_then(|new| alfred_office::App::from_id(new.app.as_str()));
        let program = if let Some(app) = asked {
            app.title()
        } else if low.contains("презентаци") {
            "PowerPoint"
        } else if low.contains("таблиц") {
            "Excel"
        } else if low.contains("документ") || low.contains("отчёт") || low.contains("отчет")
        {
            "Word"
        } else {
            return;
        };
        BY_WORD.store(true, Ordering::Release);
        warm_system(&alfred_plan::office_system(program));
    }

    /// Поднять заготовку под `system`, если такой ещё нет.
    pub(super) fn warm_system(system: &str) {
        if SPARE
            .lock()
            .is_ok_and(|s| s.as_ref().is_some_and(|b| b.system == system))
            || WARMING.swap(true, Ordering::AcqRel)
        {
            return;
        }
        respawn(system);
    }

    /// Какой мозг понадобится следом за этим: таблицу сверяет такой же, презентацию свой.
    fn checker_of(system: &str) -> Option<String> {
        if system == alfred_plan::office_system("Excel") {
            Some(system.to_owned())
        } else if system == alfred_plan::office_system("PowerPoint") {
            Some(alfred_plan::deck_check_system())
        } else {
            None
        }
    }

    /// Разовая просьба мозгу: свой процесс и свой системный промпт, основной мозг не трогается.
    /// Процесс берётся тот, что поднят заранее по слову в фразе (`warm_for_phrase`), иначе
    /// холодный.
    pub(crate) fn ask_brain(system: &str, user: &str, cancel: &dyn Fn() -> bool) -> Option<String> {
        ask_brain_stream(system, user, cancel, &mut |_| {})
    }

    /// То же со снимком своего листа (JPEG). Картинку получает только подписка хозяина.
    pub(super) fn ask_brain_seeing(
        system: &str,
        user: &str,
        jpeg: &[u8],
        cancel: &dyn Fn() -> bool,
    ) -> Option<String> {
        let mut request = BrainRequest::new(system, user);
        request.screen = Some(alfred_brains::ScreenText {
            full: "снимок листа с рисунком Альфреда".to_owned(),
            redacted: "снимка нет".to_owned(),
            image: Some(Arc::from(jpeg)),
        });
        answer(request, BRAIN_WAIT, cancel, &mut |_| {})
    }

    /// То же, но каждый кусок ответа отдаётся `on_chunk` сразу, как пришёл, а не после `Done`.
    /// Возвращает ответ целиком.
    pub(crate) fn ask_brain_stream(
        system: &str,
        user: &str,
        cancel: &dyn Fn() -> bool,
        on_chunk: &mut dyn FnMut(&str),
    ) -> Option<String> {
        answer(
            BrainRequest::new(system, user),
            BRAIN_WAIT,
            cancel,
            on_chunk,
        )
    }

    /// Взгляд на сделанное: хозяин уже ждёт «готово». Мозг, который молчит дольше, чем шло само
    /// дело (`deed`, но не меньше [`LOOK_QUIET`]), не ждётся; начавший писать пишет до конца.
    pub(crate) fn ask_look(
        system: &str,
        user: &str,
        deed: Duration,
        cancel: &dyn Fn() -> bool,
        on_chunk: &mut dyn FnMut(&str),
    ) -> Option<String> {
        let asked = Instant::now();
        let mut first = None;
        let reply = answer(
            BrainRequest::new(system, user),
            deed.max(LOOK_QUIET),
            cancel,
            &mut |chunk| {
                first.get_or_insert_with(|| asked.elapsed().as_millis());
                on_chunk(chunk);
            },
        );
        let all = asked.elapsed().as_millis();
        match (&reply, first) {
            (Some(_), Some(first)) => {
                eprintln!("(взгляд на сделанное: первое слово {first} мс, весь {all} мс)");
            }
            _ => eprintln!("(взгляд на сделанное без ответа: {all} мс)"),
        }
        reply
    }

    fn answer(
        mut request: BrainRequest,
        quiet: Duration,
        cancel: &dyn Fn() -> bool,
        on_chunk: &mut dyn FnMut(&str),
    ) -> Option<String> {
        let spare = SPARE
            .lock()
            .ok()
            .and_then(|mut s| s.take_if(|b| b.system == request.system))
            .map(|b| b.brain);
        let mut brain = match spare {
            Some(b) => b,
            None => assemble()?,
        };
        request.max_tokens = Some(MAX_TOKENS);
        request.contains_personal = alfred_plan::carries_deck(&request.user);
        if brain.start(&request).is_err() {
            return None;
        }
        // Сделанное тут же сверяет ещё один пустой мозг: он поднимается, пока этот пишет.
        let next = checker_of(&request.system);
        let warm = || {
            if let Some(checker) = next {
                warm_system(&checker);
            }
        };
        let wait = Wait {
            whole: BRAIN_WAIT,
            quiet,
        };
        listen(brain.as_mut(), wait, cancel, warm, on_chunk)
    }

    fn brain_error(e: GenError) -> HandsError {
        match e {
            GenError::NoAnswer => HandsError::Failed("мозг не дал рисунок"),
            GenError::Invalid(_) => HandsError::Failed("рисунок не прошёл проверку"),
        }
    }

    /// Фраза, окно, когда спрашивали и умеем ли без мозга.
    type Known = Option<(String, Option<u64>, std::time::Instant, bool)>;

    /// Руки рисования для движка хода.
    pub(crate) struct LiveDraw {
        hands: WinDraw,
        desktop: WindowsDesktop,
        figma: Option<alfred_figma::Hub>,
        /// О незапущенном плагине говорим один раз.
        plugin_hinted: AtomicBool,
        /// О неудаче с Office тоже.
        office_hinted: AtomicBool,
        /// Последнее «умею без мозга»: фраза, окно, когда и что вышло.
        known: std::sync::Mutex<Known>,
    }

    impl LiveDraw {
        pub(crate) fn shared(desktop: WindowsDesktop) -> Arc<dyn DrawHands> {
            Arc::new(Self {
                hands: WinDraw::new(desktop.clone()),
                desktop,
                // Слушаем с запуска, чтобы плагин был на связи к первой просьбе.
                figma: crate::commands::figma::listen().ok().map(|(hub, _)| hub),
                plugin_hinted: AtomicBool::new(false),
                office_hinted: AtomicBool::new(false),
                known: std::sync::Mutex::new(None),
            })
        }
    }

    /// Папка рисунков Альфреда: «Изображения\\Alfred».
    pub(super) fn pictures() -> Option<std::path::PathBuf> {
        Some(
            alfred_files::KnownFolder::Pictures
                .resolve()?
                .join("Alfred"),
        )
    }

    /// Сохранить PNG и SVG в «Изображения\\Alfred».
    fn save(topic: &str, svg: &str, image: &Image) -> Option<std::path::PathBuf> {
        let dir = pictures()?;
        let time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        alfred_draw::save(&dir, topic, time, svg, &image.png).ok()
    }

    /// Просьбу целиком строит код, мозг не нужен.
    fn by_code(app: alfred_office::App, phrase: &str) -> bool {
        alfred_office::quick(app, phrase).is_some()
            || alfred_office::slides_asked(app, phrase).is_some()
    }

    /// Окно впереди сейчас.
    fn front_window(desktop: &WindowsDesktop) -> Option<u64> {
        use alfred_desktop::Desktop as _;
        desktop.foreground().ok().flatten().map(|w| w.handle)
    }

    /// То же, когда рабочего стола под рукой нет.
    pub(crate) fn front_now() -> Option<u64> {
        front_window(&WindowsDesktop::new())
    }

    impl DrawHands for LiveDraw {
        fn warm_for(&self, app: &AppId) {
            use alfred_office::App;
            if BY_WORD.load(Ordering::Acquire) {
                return;
            }
            if let Some(office) = App::from_id(app.as_str()) {
                warm_system(&alfred_plan::office_system(office.title()));
            }
        }

        fn think_ahead(
            &self,
            app: &AppId,
            phrase: &str,
            of: DraftOf,
            source: &alfred_exec::ForeignText,
        ) {
            use alfred_office::App;
            let Some(office) = App::from_id(app.as_str()) else {
                return;
            };
            let new = of == DraftOf::New;
            if alfred_turn::is_finish_phrase(phrase)
                || (new && !self.drafts(app, !source.is_empty()))
                || (!source.is_empty() && free_cloud())
            {
                return;
            }
            // Готовое в открытом документе строится без мозга. Текст и слайды по случайному совпадению
            // слов не уходят: нужна просьба о них.
            if !new
                && ((of == DraftOf::Perhaps && office != App::Excel)
                    || alfred_office::wants_new(phrase)
                    || by_code(office, phrase))
            {
                return;
            }
            let window = front_window(&self.desktop);
            let past = crate::commands::ahead::past(office, window);
            // «Убери его» бывает и не о тексте: ему нужно недавнее дело в этом окне.
            if office != App::Excel && past.is_none() && alfred_exec::edits_unnamed(phrase) {
                return;
            }
            let begun = alfred_office::Begun {
                app: office,
                phrase: phrase.to_owned(),
                new,
                source: for_design(source),
            };
            crate::commands::office::think(begun, of, (window, past));
        }

        fn may_know(&self, app: &AppId, phrase: &str) -> bool {
            alfred_office::App::from_id(app.as_str()) == Some(alfred_office::App::Excel)
                && !phrase.contains(" @ ")
                && crate::commands::excel_memory::asks(phrase)
        }

        fn knows(&self, app: &AppId, phrase: &str) -> bool {
            // «Похоже» мало: без первого мозга только то, что приём делает с этим листом.
            if !self.may_know(app, phrase) {
                return false;
            }
            // Чтение листа долгое, а за один ход спрашивают дважды: ответ держится секунду.
            let window = front_window(&self.desktop);
            let mut last = self
                .known
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some((said, at, when, answer)) = last.as_ref()
                && said == phrase
                && *at == window
                && when.elapsed() < Duration::from_secs(1)
            {
                return *answer;
            }
            let answer = alfred_windows::excel_map(free_cloud(), false)
                .is_ok_and(|map| crate::commands::excel_memory::recall(phrase, &map.0).is_some());
            *last = Some((phrase.to_owned(), window, std::time::Instant::now(), answer));
            answer
        }

        fn about_open(&self) {
            ABOUT_OPEN.store(true, Ordering::Release);
        }

        fn deed_files(&self, names: &[Box<str>]) {
            let mut into = DEED_FILES
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            *into = names.to_vec();
        }

        fn as_said(&self, new: bool) {
            if let Ok(mut his) = HIS_WORDS.lock() {
                *his = Some(new);
            }
        }

        fn source(&self, text: alfred_exec::ForeignText) {
            *SOURCE
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = for_design(&text);
        }

        fn drop_ahead(&self) {
            crate::commands::ahead::drop_early();
        }

        fn forget_ahead(&self) {
            BY_WORD.store(false, Ordering::Release);
            ABOUT_OPEN.store(false, Ordering::Release);
            if let Ok(mut his) = HIS_WORDS.lock() {
                *his = None;
            }
            crate::commands::ahead::forget();
            crate::commands::excel_memory::turn_over();
        }

        fn take_undo(&self) -> Option<alfred_exec::UndoFn> {
            let id = alfred_office::take_fresh().or_else(alfred_office::take_fresh_document)?;
            Some(Box::new(move || {
                // Вернуть просят, когда вышло не то: приём, по которому делали, забывается.
                crate::commands::excel_memory::distrust_last();
                crate::commands::ahead::remember(None);
                alfred_windows::restore_office(id).map_err(HandsError::Refused)
            }))
        }

        fn take_reread(&self) -> Option<alfred_exec::Reread> {
            crate::commands::office_seen::take()
        }

        fn corrected(&self) {
            crate::commands::excel_memory::corrected_last();
        }

        fn approved(&self) -> bool {
            crate::commands::excel_memory::approved_last()
        }

        fn has_left(&self) -> bool {
            crate::commands::office::has_unfinished()
        }

        fn forget_left(&self) {
            crate::commands::office::forget_unfinished();
        }

        fn save_open(
            &self,
            app: &AppId,
            name: &str,
            folder: &str,
        ) -> Result<alfred_exec::FileDone, HandsError> {
            let office =
                alfred_office::App::from_id(app.as_str()).ok_or(HandsError::Unavailable)?;
            crate::commands::office::save_open(office, name, folder)
        }

        fn edits(&self, app: &AppId) -> bool {
            alfred_office::App::from_id(app.as_str()).is_some_and(alfred_windows::office_installed)
        }

        fn drafts(&self, app: &AppId, files: bool) -> bool {
            self.edits(app) && !(files && free_cloud())
        }

        fn can_build(&self, app: &AppId, phrase: &str) -> bool {
            alfred_office::App::from_id(app.as_str()).is_some_and(|office| {
                by_code(office, phrase)
                    && alfred_windows::office_installed(office)
                    && alfred_windows::office_cursor_free(office)
            })
        }

        fn draw(
            &self,
            app: Option<&AppId>,
            by_hand: bool,
            topic: &str,
            cancel: &dyn Fn() -> bool,
        ) -> Result<Drew, HandsError> {
            crate::commands::office_seen::forget();
            // «Верни» после этого дела не должно забыть приём прошлого.
            crate::commands::excel_memory::begin();
            if by_hand {
                return super::objects::draw(&self.hands, super::objects::EASEL, topic, cancel);
            }
            if let Some(program) = app.and_then(|a| alfred_draw::easel(a.as_str())) {
                // Инструменты не поддались: рисунок всё же будет, вставкой.
                match super::objects::draw(&self.hands, program, topic, cancel) {
                    Err(HandsError::Failed(_)) => {}
                    done => return done,
                }
            }
            if alfred_turn::is_finish_phrase(topic) && self.has_left() {
                let done = crate::commands::office::resume(cancel).map(Some);
                crate::commands::office_seen::end(&done);
                return done.map(|done| done.unwrap_or(Drew::Stopped));
            }
            let office = app.and_then(|a| alfred_office::App::from_id(a.as_str()));
            let open = ABOUT_OPEN.swap(false, Ordering::AcqRel);
            let his = HIS_WORDS.lock().ok().and_then(|mut his| his.take());
            let learned = app.is_some_and(|app| self.knows(app, topic));
            let paper = open || learned || his.is_some();
            if let Some(office) = office.filter(|o| paper || o.suits(topic)) {
                if alfred_windows::office_installed(office) {
                    let file = opened_for(office);
                    // Файл этой программы дело уже открыло: речь о нём.
                    let his = his.map(|new| new && file.is_none());
                    let place = (front_window(&self.desktop), file);
                    let done = crate::commands::office::design(office, topic, place, his, cancel);
                    let whole = matches!(&done, Ok(Some(done)) if done.whole());
                    // Новый документ открылся в своём окне.
                    let window = front_window(&self.desktop).filter(|_| whole);
                    let deed = window.map(|window| (office, window, topic));
                    crate::commands::ahead::remember(deed);
                    crate::commands::office_seen::end(&done);
                    if let Some(done) = done? {
                        return Ok(done);
                    }
                }
                let hint = !self.office_hinted.swap(true, Ordering::Relaxed);
                let done = self.as_picture(app, topic, cancel)?;
                return Ok(if hint && done != Drew::Stopped {
                    Drew::NoOffice(Box::new(done))
                } else {
                    done
                });
            }
            let figma = app.is_some_and(|a| a.as_str().to_lowercase().contains("figma"));
            let mut hint = false;
            if figma && let Some(hub) = &self.figma {
                if hub.connected(Duration::from_secs(1)) {
                    return crate::commands::figma::design(hub, topic, cancel);
                }
                hint = !self.plugin_hinted.swap(true, Ordering::Relaxed);
            }
            let done = self.as_picture(app, topic, cancel)?;
            Ok(if hint && done != Drew::Stopped {
                Drew::NoPlugin(Box::new(done))
            } else {
                done
            })
        }
    }

    impl LiveDraw {
        /// Обычный путь: SVG от мозга, PNG и вставка в программу.
        fn as_picture(
            &self,
            app: Option<&AppId>,
            topic: &str,
            cancel: &dyn Fn() -> bool,
        ) -> Result<Drew, HandsError> {
            let system = alfred_plan::draw_system(false);
            let mut ask =
                |why: Option<&str>| ask_brain(&system, &alfred_plan::draw_user(topic, why), cancel);
            let (svg, image) =
                alfred_draw::generate(&mut ask, &alfred_draw::render).map_err(brain_error)?;
            if cancel() {
                return Ok(Drew::Stopped);
            }
            let file = save(topic, &svg, &image);
            // Не вставилось — не теряем работу: открываем сохранённую картинку.
            if let Some(app) = app
                && let Ok(Some((name, seen))) = self.hands.deliver(app, &svg, &image, cancel)
            {
                let place = name.into();
                return Ok(match seen {
                    alfred_draw::Seen::Yes => Drew::Pasted(place),
                    not => Drew::Unseen {
                        place,
                        looked: not == alfred_draw::Seen::No,
                    },
                });
            }
            let place = app.and_then(crate::setup::apps::name_of);
            match file {
                Some(path) if alfred_windows::open_image(&path) => {
                    Ok(place.map_or(Drew::Opened, |place| Drew::Apart { place }))
                }
                _ => Err(HandsError::Failed("картинку не удалось открыть")),
            }
        }
    }
}

#[cfg(all(windows, feature = "brain"))]
pub(crate) use live::{
    LiveDraw, ask_brain, ask_brain_stream, ask_look, drop_spare, free_cloud, front_now, set_order,
    take_source, warm_for_phrase,
};
