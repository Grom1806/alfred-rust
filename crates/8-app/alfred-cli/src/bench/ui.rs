//! Замер скорости рук внутри программ: `alfred --bench-ui ПРОГРАММА [--act] [--reps N]`.
//!
//! На уже открытом окне меряются снимок (первый, холодный, и повторные, тёплые), поиск по
//! имени, поиск по `AutomationId`, чтение состояния и, только с `--act`, действие. Без `--act`
//! ничего не нажимается и не меняется: только чтение. Печатаются p50 и p95 и сравнение с целями.
//! Имена и значения элементов не печатаются: это содержимое окна хозяина.

// Вне Windows замер не запускается; ядро собирается для тестов с поддельными руками.
#![cfg_attr(not(any(windows, test)), allow(dead_code))]

use std::fmt::Write as _;
use std::time::{Duration, Instant};

use alfred_desktop::{DesktopError, UiElement, UiHands, UiOp, UiQuery};
use alfred_domain::WindowRef;

/// Сколько повторов по умолчанию.
pub(crate) const DEFAULT_REPS: usize = 20;
/// Верхняя граница повторов: замер не должен превращаться в нагрузку.
pub(crate) const MAX_REPS: usize = 500;
/// Цель для холодного снимка окна.
pub(crate) const SNAPSHOT_TARGET: Duration = Duration::from_millis(80);
/// Цель для тёплого поиска, чтения и действия.
pub(crate) const ACT_TARGET: Duration = Duration::from_millis(30);
/// Срок одного действия в замере.
const DEADLINE: Duration = Duration::from_millis(500);
/// Сколько разных элементов берётся для поиска, чтения и действия.
const SAMPLE: usize = 5;

/// Параметры замера.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Opts {
    /// Повторов на каждый замер.
    pub(crate) reps: usize,
    /// Разрешено ли действие (по умолчанию только чтение).
    pub(crate) act: bool,
}

/// Итоги одного замера.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Stats {
    /// Название замера.
    pub(crate) name: &'static str,
    /// Сколько удачных измерений.
    pub(crate) n: usize,
    /// Медиана.
    pub(crate) p50: Duration,
    /// 95-й процентиль.
    pub(crate) p95: Duration,
    /// Цель для p95.
    pub(crate) target: Duration,
    /// Сколько вызовов кончилось ошибкой (в статистику они не входят).
    pub(crate) errors: usize,
}

impl Stats {
    /// Уложился ли p95 в цель.
    pub(crate) fn ok(&self) -> bool {
        self.n > 0 && self.p95 <= self.target
    }
}

/// Процентиль методом ближайшего ранга по отсортированным измерениям; пусто — ноль.
pub(crate) fn percentile(sorted: &[Duration], p: usize) -> Duration {
    if sorted.is_empty() {
        return Duration::ZERO;
    }
    let rank = (sorted.len() * p).div_ceil(100).clamp(1, sorted.len());
    sorted[rank - 1]
}

/// Свернуть измерения в итог.
pub(crate) fn summarize(
    name: &'static str,
    mut samples: Vec<Duration>,
    errors: usize,
    target: Duration,
) -> Stats {
    samples.sort_unstable();
    Stats {
        name,
        n: samples.len(),
        p50: percentile(&samples, 50),
        p95: percentile(&samples, 95),
        target,
        errors,
    }
}

/// Итог всего замера.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Report {
    /// Сколько элементов увидел снимок окна.
    pub(crate) elements: usize,
    /// Сколько элементов увидел первый вызов вне хода (без подписок на события).
    pub(crate) elements_plain: usize,
    /// Замеры по порядку.
    pub(crate) rows: Vec<Stats>,
}

impl Report {
    /// Все замеры уложились в цели.
    pub(crate) fn passed(&self) -> bool {
        self.elements > 0 && self.rows.iter().all(Stats::ok)
    }
}

/// Миллисекунды с десятыми для таблицы.
fn ms(d: Duration) -> String {
    format!("{:.1}", d.as_secs_f64() * 1000.0)
}

/// Таблица для печати.
pub(crate) fn render(r: &Report, opts: Opts) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "bench-ui: элементов в окне {} (вне хода {}), повторов {}, действия {}",
        r.elements,
        r.elements_plain,
        opts.reps,
        if opts.act {
            "включены"
        } else {
            "выключены (только чтение)"
        }
    );
    let _ = writeln!(out, "замер | n | p50 мс | p95 мс | цель мс | ошибок | итог");
    for s in &r.rows {
        let verdict = if s.n == 0 {
            "нет данных"
        } else if s.ok() {
            "ок"
        } else {
            "МЕДЛЕННО"
        };
        let _ = writeln!(
            out,
            "{} | {} | {} | {} | {} | {} | {}",
            s.name,
            s.n,
            ms(s.p50),
            ms(s.p95),
            ms(s.target),
            s.errors,
            verdict
        );
    }
    let _ = write!(
        out,
        "итог: {}",
        if r.passed() {
            "в целях"
        } else {
            "есть вне целей"
        }
    );
    out
}

/// Повторить вызов `reps` раз, собрать время удачных и число ошибок.
fn time_calls<T>(
    reps: usize,
    mut call: impl FnMut(usize) -> Result<T, DesktopError>,
) -> (Vec<Duration>, usize) {
    let mut ok = Vec::with_capacity(reps);
    let mut errors = 0;
    for i in 0..reps {
        let t = Instant::now();
        match call(i) {
            Ok(_) => ok.push(t.elapsed()),
            Err(_) => errors += 1,
        }
    }
    (ok, errors)
}

/// Прогнать замер на окне `window`. События хода включаются на время замера, чтобы тёплый
/// снимок брался из кэша так же, как в настоящем ходу; в конце выключаются.
pub(crate) fn run_bench<H: UiHands>(hands: &H, window: WindowRef, opts: Opts) -> Report {
    let reps = opts.reps.clamp(1, MAX_REPS);
    let all = UiQuery::new("", None);

    // Первый вызов вне хода: подписок нет совсем, это чистая цена обхода окна.
    let t = Instant::now();
    let plain = hands.find(window, &all);
    let plain_cold = t.elapsed();
    let plain_ok = plain.is_ok();
    let elements_plain = plain.map_or(0, |v| v.len());

    hands.turn_events(true);
    // Холодный снимок в ходу: первый обход после включения событий. Подписка заказывается
    // после него и не должна его задерживать: цель та же, что и без подписки.
    let t = Instant::now();
    let first = hands.find(window, &all);
    let cold = t.elapsed();
    let found = first.is_ok();
    let snapshot = first.unwrap_or_default();
    let mut rows = vec![
        summarize(
            "снимок (холодный, без подписки)",
            if plain_ok {
                vec![plain_cold]
            } else {
                Vec::new()
            },
            usize::from(!plain_ok),
            SNAPSHOT_TARGET,
        ),
        summarize(
            "снимок (холодный, в ходу)",
            if found { vec![cold] } else { Vec::new() },
            usize::from(!found),
            SNAPSHOT_TARGET,
        ),
    ];
    let count = snapshot.len();

    let (warm, errors) = time_calls(reps, |_| hands.find(window, &all));
    rows.push(summarize("снимок (тёплый)", warm, errors, ACT_TARGET));

    let named: Vec<&UiElement> = snapshot
        .iter()
        .filter(|e| !e.name.is_empty())
        .take(SAMPLE)
        .collect();
    if !named.is_empty() {
        let (by_name, errors) = time_calls(reps, |i| {
            let el = named[i % named.len()];
            let q = UiQuery::new(&el.name, Some(el.role));
            hands.find(window, &q)
        });
        rows.push(summarize("поиск по имени", by_name, errors, ACT_TARGET));
    }

    let with_id: Vec<&UiElement> = snapshot
        .iter()
        .filter(|e| !e.automation_id.is_empty())
        .take(SAMPLE)
        .collect();
    if !with_id.is_empty() {
        let (by_id, errors) = time_calls(reps, |i| {
            hands.find_by_id(window, &with_id[i % with_id.len()].automation_id)
        });
        rows.push(summarize(
            "поиск по AutomationId",
            by_id,
            errors,
            ACT_TARGET,
        ));
    }

    let any: Vec<&UiElement> = snapshot.iter().take(SAMPLE).collect();
    if !any.is_empty() {
        let (read, errors) = time_calls(reps, |i| hands.read(window, any[i % any.len()], DEADLINE));
        rows.push(summarize("чтение состояния", read, errors, ACT_TARGET));
    }

    if opts.act {
        // Самое мягкое действие: фокус на доступный элемент. Нажатий и записей замер не делает.
        let targets: Vec<&UiElement> = snapshot.iter().filter(|e| e.enabled).take(SAMPLE).collect();
        if !targets.is_empty() {
            let (acted, errors) = time_calls(reps, |i| {
                hands.act(window, targets[i % targets.len()], &UiOp::Focus, DEADLINE)
            });
            rows.push(summarize("действие (фокус)", acted, errors, ACT_TARGET));
        }
    }

    hands.turn_events(false);
    // Экран для мозга собирается между кругами, вне хода: только что найденное не должно стоить
    // нового чтения всего окна.
    if !any.is_empty() && hands.find(window, &all).is_ok() {
        let (read, errors) = time_calls(reps, |i| hands.read(window, any[i % any.len()], DEADLINE));
        rows.push(summarize(
            "чтение состояния вне хода",
            read,
            errors,
            ACT_TARGET,
        ));
    }
    Report {
        elements: count,
        elements_plain,
        rows,
    }
}

/// Разбор значения `--reps`; пустое, нулевое и слишком большое отвергаются.
pub(crate) fn parse_reps(s: &str) -> Option<usize> {
    s.parse::<usize>()
        .ok()
        .filter(|n| (1..=MAX_REPS).contains(n))
}

/// Замер на настоящем окне программы `app` (только Windows).
#[cfg(windows)]
pub(crate) fn run_windows(app: &str, opts: Opts) -> std::process::ExitCode {
    use alfred_desktop::Desktop;
    use alfred_domain::AppId;
    use std::process::ExitCode;

    let Some(id) = AppId::new(app) else {
        let _ = crate::setup::out::print_line(
            "bench-ui: имя программы: строчные латинские буквы, цифры, -",
        );
        return ExitCode::from(2);
    };
    let desktop = alfred_windows::WindowsDesktop::new();
    // Чужие программы (не из встроенного каталога) известны только индексу установленных.
    let _apps = crate::setup::apps::start(&desktop);
    let windows = match desktop.find_app(&id) {
        Ok(w) => w,
        Err(e) => {
            let _ = crate::setup::out::print_line(&format!("bench-ui: окна не прочитать: {e}"));
            return ExitCode::from(2);
        }
    };
    let Some(window) = windows.first().copied() else {
        let _ = crate::setup::out::print_line(
            "bench-ui: у программы нет открытого окна: откройте её и повторите",
        );
        return ExitCode::from(2);
    };
    let report = run_bench(&desktop, window, opts);
    let code = if report.passed() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    };
    let _ = crate::setup::out::print_line(&render(&report, opts));
    let reads = alfred_windows::window_reads(window)
        .unwrap_or_else(|e| format!("сверка чтений: не прочитано: {e}"));
    let _ = crate::setup::out::print_line(&reads);
    // Личные программы не читаются вовсе (условие `UiHands::content`).
    let content = if alfred_app_maps::may_capture(id.as_str()) {
        content_line(&desktop, window)
    } else {
        "содержимое: личная программа, не читается".to_owned()
    };
    let _ = crate::setup::out::print_line(&content);
    if std::env::var_os("ALFRED_LIVE").is_some_and(|v| v == "1")
        && alfred_app_maps::may_capture(id.as_str())
    {
        crate::bench::live::run(&desktop, window);
    }
    if alfred_app_maps::may_capture(id.as_str()) {
        let who = alfred_windows::window_sources(window)
            .unwrap_or_else(|e| format!("кто рассказал об окне: не прочитано: {e}"));
        let _ = crate::setup::out::print_line(&who);
        let _ = crate::setup::out::print_line(&properties_line(&desktop, window));
        let t = Instant::now();
        let found = alfred_exec::read_selected(&desktop, window).is_some();
        let _ = crate::setup::out::print_line(&format!(
            "к контексту мозга (выделенное, идёт рядом со снимком): {} мс, свойства {}",
            ms(t.elapsed()),
            if found { "есть" } else { "нет" }
        ));
    }
    code
}

/// Одно чтение свойств: сколько пар, у скольких значение с числом и за сколько. Только числа.
#[cfg(windows)]
fn properties_line<H: UiHands>(hands: &H, window: WindowRef) -> String {
    use alfred_desktop::PropertyLimits;

    let t = Instant::now();
    let limits = PropertyLimits { max_fields: 100 };
    match hands.properties(window, limits, Duration::from_secs(2)) {
        Ok(p) => format!(
            "свойства: {} мс, пар {}, с числом {}, обрезано {:?}",
            ms(t.elapsed()),
            p.items.len(),
            p.items
                .iter()
                .filter(|i| i.value.chars().any(|c| c.is_ascii_digit()))
                .count(),
            p.cut
        ),
        Err(e) => format!("свойства: не прочитаны: {e}"),
    }
}

/// Одно чтение содержимого окна: сколько объектов каждого вида и за сколько. Только числа.
#[cfg(windows)]
fn content_line<H: UiHands>(hands: &H, window: WindowRef) -> String {
    use alfred_desktop::{ContentKind, ContentLimits};

    let limits = ContentLimits { max_items: 500 };
    let t = Instant::now();
    let content = match hands.content(window, limits, Duration::from_secs(2)) {
        Ok(c) => c,
        Err(e) => return format!("содержимое: не прочитано: {e}"),
    };
    let mut line = format!(
        "содержимое: {} мс, объектов {}, выделено {}, обрезано {:?}",
        ms(t.elapsed()),
        content.items.len(),
        content.selected().count(),
        content.cut
    );
    for kind in [
        ContentKind::Shape,
        ContentKind::Picture,
        ContentKind::Table,
        ContentKind::Cell,
        ContentKind::Text,
        ContentKind::Document,
        ContentKind::Item,
        ContentKind::Field,
    ] {
        let n = content.items.iter().filter(|i| i.kind == kind).count();
        let _ = write!(line, ", {kind:?} {n}");
    }
    line
}

/// Не Windows: рук внутри программ нет.
#[cfg(not(windows))]
pub(crate) fn run_other(_app: &str, _opts: Opts) -> std::process::ExitCode {
    let _ = crate::setup::out::print_line("bench-ui: только Windows");
    std::process::ExitCode::from(2)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alfred_desktop::{FakeUiHands, UiRole, UiScript};

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    fn window() -> WindowRef {
        WindowRef { handle: 1, pid: 1 }
    }

    fn lab() -> FakeUiHands {
        let h = FakeUiHands::new();
        for (i, name) in ["Сохранить", "Открыть", "Печать"].iter().enumerate()
        {
            let id = i32::try_from(i).unwrap_or(0);
            let mut el = UiElement::new(vec![id].into_boxed_slice(), name, UiRole::Button, true);
            el.automation_id = format!("btn{i}").into();
            h.add(el, UiScript::Done);
        }
        h
    }

    #[test]
    fn percentile_uses_nearest_rank() {
        let v: Vec<Duration> = (1..=100).map(ms).collect();
        assert_eq!(percentile(&v, 50), ms(50));
        assert_eq!(percentile(&v, 95), ms(95));
        assert_eq!(percentile(&v, 100), ms(100));
        assert_eq!(percentile(&[ms(7)], 95), ms(7));
        assert_eq!(percentile(&[], 50), Duration::ZERO);
    }

    #[test]
    fn summarize_sorts_and_counts() {
        let s = summarize("x", vec![ms(30), ms(10), ms(20)], 2, ms(25));
        assert_eq!((s.n, s.errors), (3, 2));
        assert_eq!(s.p50, ms(20));
        assert_eq!(s.p95, ms(30));
        assert!(!s.ok());
        assert!(summarize("x", vec![ms(1)], 0, ms(5)).ok());
        assert!(!summarize("x", Vec::new(), 3, ms(5)).ok());
    }

    #[test]
    fn read_only_run_never_acts() {
        let h = lab();
        let r = run_bench(
            &h,
            window(),
            Opts {
                reps: 4,
                act: false,
            },
        );
        assert_eq!(r.elements, 3);
        assert!(h.ops().is_empty(), "без --act ничего не меняется");
        assert!(h.invoked().is_empty());
        let names: Vec<_> = r.rows.iter().map(|s| s.name).collect();
        assert!(names.contains(&"поиск по имени"));
        assert!(names.contains(&"поиск по AutomationId"));
        assert!(!names.contains(&"действие (фокус)"));
        // События хода включены на время замера и выключены в конце.
        assert_eq!(h.turn_log(), vec![true, false]);
    }

    #[test]
    fn act_flag_adds_focus_only() {
        let h = lab();
        let r = run_bench(&h, window(), Opts { reps: 3, act: true });
        assert!(r.rows.iter().any(|s| s.name == "действие (фокус)"));
        assert!(h.invoked().is_empty(), "нажатий замер не делает");
        assert!(h.ops().iter().all(|(_, o)| matches!(o, UiOp::Focus)));
        assert!(!h.ops().is_empty());
    }

    #[test]
    fn empty_window_is_not_a_pass_and_render_hides_names() {
        let r = run_bench(
            &FakeUiHands::new(),
            window(),
            Opts {
                reps: 2,
                act: false,
            },
        );
        assert_eq!(r.elements, 0);
        assert!(!r.passed());
        let h = lab();
        let r = run_bench(
            &h,
            window(),
            Opts {
                reps: 2,
                act: false,
            },
        );
        let text = render(
            &r,
            Opts {
                reps: 2,
                act: false,
            },
        );
        assert!(text.contains("p95 мс"));
        assert!(!text.contains("Сохранить"), "имена элементов не печатаются");
    }

    #[test]
    fn first_call_is_reported_with_and_without_subscription() {
        let h = lab();
        let r = run_bench(
            &h,
            window(),
            Opts {
                reps: 2,
                act: false,
            },
        );
        assert_eq!(r.rows[0].name, "снимок (холодный, без подписки)");
        assert_eq!(r.rows[1].name, "снимок (холодный, в ходу)");
        assert_eq!((r.elements, r.elements_plain), (3, 3));
        // Вне хода событий не включали: журнал хода начинается с включения.
        assert_eq!(h.turn_log(), vec![true, false]);
        let text = render(
            &r,
            Opts {
                reps: 2,
                act: false,
            },
        );
        assert!(text.contains("вне хода 3"));
    }

    #[test]
    fn reps_parse_is_bounded() {
        assert_eq!(parse_reps("20"), Some(20));
        assert_eq!(parse_reps("0"), None);
        assert_eq!(parse_reps("501"), None);
        assert_eq!(parse_reps("x"), None);
    }
}
