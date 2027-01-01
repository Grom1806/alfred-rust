//! Замер ввода без мыши хозяина: `alfred --mouse-probe [ПРОГРАММА] [--at X,Y] [--way …] [--here]`.
//!
//! Без программы открывается своё пробное окно с кнопкой на втором экране, и четыре пути
//! (UIA, сообщения окну, синтетические перо и касание) нажимают её по `--reps` раз. С программой
//! нажатие идёт в её открытое окно по точке `--at X,Y` (клиентские координаты); засчитано ли оно,
//! смотрит человек. Для каждого пути печатается: сработало, сдвинулся ли курсор хозяина, сменилось
//! ли окно впереди, пропала ли зажатая клавиша, миллисекунды. Запускать, когда хозяин не за
//! компьютером: касание может активировать окно под собой.

// Вне Windows замер не запускается; ядро собирается для тестов с поддельными руками.
#![cfg_attr(not(windows), allow(dead_code))]

use std::fmt::Write as _;

/// Какие пути гонять.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Way {
    /// Нажатие через UIA (только своё окно).
    Uia,
    /// Сообщения окну.
    Message,
    /// Синтетическое перо.
    Pen,
    /// Синтетическое касание.
    Touch,
    /// Перо с защитой от кражи фокуса (`WS_EX_NOACTIVATE`, возврат окна впереди).
    PenGuard,
    /// Касание с той же защитой.
    TouchGuard,
}

impl Way {
    pub(crate) const ALL: [Self; 6] = [
        Self::Uia,
        Self::Message,
        Self::Pen,
        Self::Touch,
        Self::PenGuard,
        Self::TouchGuard,
    ];

    /// Имя пути в командной строке.
    pub(crate) fn parse(s: &str) -> Option<Self> {
        match s {
            "uia" => Some(Self::Uia),
            "msg" => Some(Self::Message),
            "pen" => Some(Self::Pen),
            "touch" => Some(Self::Touch),
            "pen+g" => Some(Self::PenGuard),
            "touch+g" => Some(Self::TouchGuard),
            _ => None,
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Self::Uia => "uia",
            Self::Message => "msg",
            Self::Pen => "pen",
            Self::Touch => "touch",
            Self::PenGuard => "pen+g",
            Self::TouchGuard => "touch+g",
        }
    }
}

/// Точка `X,Y`.
pub(crate) fn parse_at(s: &str) -> Option<(i32, i32)> {
    let (x, y) = s.split_once(',')?;
    Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
}

/// Медиана.
pub(crate) fn median(v: &mut [f64]) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    Some(v[v.len() / 2])
}

/// Сводка по одному пути.
#[derive(Debug, Default)]
pub(crate) struct Sum {
    n: usize,
    sent: usize,
    worked: usize,
    counted: usize,
    cursor: usize,
    front: usize,
    keys: u32,
    sent_ms: Vec<f64>,
    seen_ms: Vec<f64>,
    errors: Vec<String>,
}

impl Sum {
    #[cfg(windows)]
    fn add(&mut self, t: &alfred_windows::pointer_probe::Trial) {
        self.n += 1;
        match &t.sent {
            Ok(()) => {
                self.sent += 1;
                self.sent_ms.push(t.sent_ms);
            }
            Err(e) => {
                if !self.errors.contains(e) {
                    self.errors.push(e.clone());
                }
            }
        }
        if let Some(ok) = t.effect {
            self.counted += 1;
            self.worked += usize::from(ok);
        }
        if let Some(ms) = t.seen_ms {
            self.seen_ms.push(ms);
        }
        self.cursor += usize::from(t.cursor_moved);
        self.front += usize::from(t.front_changed);
        self.keys += t.keys_lost;
    }

    pub(crate) fn render(&mut self, way: &str) -> String {
        let mut s = format!("{way:<6} попыток {} ушло {}", self.n, self.sent);
        if self.counted > 0 {
            let _ = write!(s, " сработало {}/{}", self.worked, self.counted);
        } else {
            s.push_str(" сработало: смотрите глазами");
        }
        let _ = write!(
            s,
            " | курсор сдвинут {} раз, окно впереди сменилось {} раз, клавиш пропало {}",
            self.cursor, self.front, self.keys
        );
        if let Some(m) = median(&mut self.sent_ms) {
            let _ = write!(s, " | отправка p50 {m:.1} мс");
        }
        if let Some(m) = median(&mut self.seen_ms) {
            let _ = write!(s, ", до результата p50 {m:.1} мс");
        }
        for e in &self.errors {
            let _ = write!(s, " | отказ: {e}");
        }
        s
    }
}

/// Замер (только Windows).
#[cfg(windows)]
#[allow(clippy::too_many_lines)]
pub(crate) fn run_windows(
    app: &str,
    at: Option<(i32, i32)>,
    way: Option<Way>,
    here: bool,
    reps: Option<usize>,
) -> std::process::ExitCode {
    use std::process::ExitCode;
    use std::thread::sleep;
    use std::time::Duration;

    use alfred_desktop::{UiHands, UiQuery, UiRole};
    use alfred_domain::{AppId, WindowRef};
    use alfred_windows::pointer_probe::{
        OwnProbe, Touch, measure, message_click, owner_quiet, safe_to_press,
    };

    let say = |s: &str| {
        let _ = crate::setup::out::print_line(s);
    };
    if !owner_quiet() {
        say("mouse-probe: хозяин был за компьютером меньше 3 минут назад, ввод не посылаю");
        return ExitCode::from(2);
    }
    let ways: Vec<Way> = way.map_or_else(|| Way::ALL.to_vec(), |w| vec![w]);
    let desktop = alfred_windows::WindowsDesktop::new();
    // Хозяин вернулся — свой ввод останавливается.
    let _watch = alfred_windows::watch_owner();

    let own = if app.is_empty() {
        match OwnProbe::open(here) {
            Ok(p) => Some(p),
            Err(e) => {
                say(&format!("mouse-probe: {e}"));
                return ExitCode::from(2);
            }
        }
    } else {
        None
    };
    // Чужая программа: только окно, которое открыл сам пробник (свой новый лист на втором экране).
    let mut sheet = None;
    let (top, point, counter) = if let Some(p) = &own {
        sleep(Duration::from_millis(500));
        let Some(c) = p.button_center() else {
            say("mouse-probe: центр кнопки не найден");
            return ExitCode::from(2);
        };
        (p.top(), c, Some(OwnProbe::counter()))
    } else {
        let Some(id) = AppId::new(app) else {
            say("mouse-probe: имя программы: строчные латинские буквы, цифры, -");
            return ExitCode::from(2);
        };
        if !alfred_app_maps::may_capture(id.as_str()) {
            say("mouse-probe: личная программа, в ней не пробую");
            return ExitCode::from(2);
        }
        let Some(point) = at else {
            say("mouse-probe: у программы нужна точка --at X,Y (клиентские координаты окна)");
            return ExitCode::from(2);
        };
        match crate::lessons::own_sheet::OwnSheet::open(
            &desktop,
            &id,
            &alfred_windows::owner_came,
            None,
            &|_| {},
        ) {
            Ok(s) => {
                let handle = s.window.handle;
                sheet = Some(s);
                (handle, point, None)
            }
            Err(e) => {
                say(&format!("mouse-probe: {e}"));
                return ExitCode::from(2);
            }
        }
    };
    let reps = reps.unwrap_or(if own.is_some() { 5 } else { 1 });
    let foreign = sheet.is_some();

    let mut sums: Vec<(Way, Sum)> = ways.iter().map(|w| (*w, Sum::default())).collect();
    let pen = Touch::new(true);
    let touch = Touch::new(false);
    for _ in 0..reps {
        for (w, sum) in &mut sums {
            let blocked = if foreign {
                safe_to_press(top, point).err()
            } else {
                None
            };
            if let Some(e) = blocked {
                say(&format!("mouse-probe: {} пропущен: {e}", w.name()));
                sum.n += 1;
                sum.errors.push(e);
                continue;
            }
            let trial = match w {
                Way::Uia => measure("uia", counter, || {
                    if own.is_none() {
                        return Err("UIA-путь меряется только на своём окне".to_owned());
                    }
                    let win = WindowRef {
                        handle: top,
                        pid: std::process::id(),
                    };
                    let q = UiQuery::new("Probe", Some(UiRole::Button));
                    let found = desktop.find(win, &q).map_err(|e| e.to_string())?;
                    let el = found.first().ok_or("кнопка не найдена")?;
                    desktop
                        .invoke(win, el, Duration::from_millis(500))
                        .map(|_| ())
                        .map_err(|e| e.to_string())
                }),
                Way::Message => measure("msg", counter, || message_click(top, point)),
                Way::Pen | Way::PenGuard => {
                    let guard = *w == Way::PenGuard;
                    measure(w.name(), counter, || match &pen {
                        Ok(d) => d.tap(top, point, guard),
                        Err(e) => Err(e.clone()),
                    })
                }
                Way::Touch | Way::TouchGuard => {
                    let guard = *w == Way::TouchGuard;
                    measure(w.name(), counter, || match &touch {
                        Ok(d) => d.tap(top, point, guard),
                        Err(e) => Err(e.clone()),
                    })
                }
            };
            sum.add(&trial);
            sleep(Duration::from_millis(150));
        }
    }
    for (w, sum) in &mut sums {
        say(&sum.render(w.name()));
    }
    if let Some(s) = sheet {
        s.close(&desktop);
    }
    ExitCode::SUCCESS
}

/// Не Windows: ввода нет.
#[cfg(not(windows))]
pub(crate) fn run_other() -> std::process::ExitCode {
    let _ = crate::setup::out::print_line("mouse-probe: только Windows");
    std::process::ExitCode::from(2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn point_and_way_parse() {
        assert_eq!(parse_at("12, 34"), Some((12, 34)));
        assert_eq!(parse_at("12"), None);
        assert_eq!(parse_at("a,b"), None);
        assert_eq!(Way::parse("pen"), Some(Way::Pen));
        assert_eq!(Way::parse("мышь"), None);
    }

    #[test]
    fn median_of_odd_and_empty() {
        assert_eq!(median(&mut []), None);
        assert_eq!(median(&mut [3.0, 1.0, 2.0]), Some(2.0));
    }

    #[test]
    fn summary_without_counter_asks_for_eyes() {
        let mut s = Sum {
            n: 2,
            sent: 2,
            ..Sum::default()
        };
        assert!(s.render("msg").contains("смотрите глазами"));
    }
}
