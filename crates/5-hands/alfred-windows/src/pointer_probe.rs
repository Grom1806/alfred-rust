//! Замер способов нажать в окно, не трогая курсор хозяина (только Windows).
//!
//! Три пути: нажатие через UIA (его делает вызывающий), сообщения окну и синтетическое перо или
//! касание. Для каждого меряется, сработало ли нажатие, сдвинулся ли курсор, сменилось ли окно
//! впереди, пропала ли у хозяина зажатая клавиша и сколько это заняло. Нажатия идут только в
//! окно, названное вызывающим, и только если под точкой именно оно.

use std::thread::sleep;
use std::time::{Duration, Instant};

use crate::sys::pointer::{self, PointerFail, Snap, Synth};
use crate::sys::probe_window::Probe;

/// Сколько ждём, пока своя кнопка засчитает нажатие.
const SEEN_WAIT: Duration = Duration::from_millis(400);

/// Итог одной попытки.
#[derive(Debug, Clone, PartialEq)]
pub struct Trial {
    /// Название пути.
    pub way: &'static str,
    /// Ушло ли событие; иначе причина.
    pub sent: Result<(), String>,
    /// Миллисекунд на отправку.
    pub sent_ms: f64,
    /// Засчитала ли кнопка нажатие; `None`, если счёт не ведётся (чужое окно).
    pub effect: Option<bool>,
    /// Миллисекунд до засчитанного нажатия.
    pub seen_ms: Option<f64>,
    /// Сдвинулся ли курсор хозяина.
    pub cursor_moved: bool,
    /// Сменилось ли окно впереди.
    pub front_changed: bool,
    /// Сколько зажатых клавиш пропало.
    pub keys_lost: u32,
}

fn why(f: PointerFail) -> String {
    match f {
        PointerFail::Gone => "окна нет или оно скрыто",
        PointerFail::Covered => "в точке другое окно",
        PointerFail::Owner => "хозяин вернулся",
        PointerFail::Refused => "система отказала",
        PointerFail::Layout => "начало виртуального стола не (0,0): не проверено, не нажимаю",
        PointerFail::Uipi => "окно повышенных прав: ввод пропал бы (UIPI)",
    }
    .to_owned()
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// Измерить одно действие. `counter` читает счёт нажатий своей кнопки, если он есть.
pub fn measure(
    way: &'static str,
    counter: Option<fn() -> u32>,
    act: impl FnOnce() -> Result<(), String>,
) -> Trial {
    let before: Snap = pointer::snap();
    let clicks = counter.map(|c| c());
    let started = Instant::now();
    let sent = act();
    let sent_ms = ms(started.elapsed());
    let mut seen_ms = None;
    let mut effect = None;
    if let (Some(c), Some(base), Ok(())) = (counter, clicks, &sent) {
        effect = Some(false);
        while started.elapsed() < SEEN_WAIT {
            if c() > base {
                effect = Some(true);
                seen_ms = Some(ms(started.elapsed()));
                break;
            }
            sleep(Duration::from_millis(2));
        }
    }
    let after = pointer::snap();
    Trial {
        way,
        sent,
        sent_ms,
        effect,
        seen_ms,
        cursor_moved: before.cursor != after.cursor,
        front_changed: before.front != after.front,
        keys_lost: pointer::keys_lost(&before, &after),
    }
}

/// Своё пробное окно с кнопкой на втором экране.
#[derive(Debug)]
pub struct OwnProbe(Probe);

impl OwnProbe {
    /// Открыть; `here` разрешает основной экран, если второго нет.
    pub fn open(here: bool) -> Result<Self, String> {
        Probe::open(here).map(Self).map_err(str::to_owned)
    }

    /// Дескриптор окна.
    #[must_use]
    pub const fn top(&self) -> u64 {
        self.0.top()
    }

    /// Центр кнопки в координатах клиента окна.
    #[must_use]
    pub fn button_center(&self) -> Option<(i32, i32)> {
        self.0.button_center()
    }

    /// Счётчик нажатий кнопки.
    #[must_use]
    pub const fn counter() -> fn() -> u32 {
        Probe::clicks
    }
}

/// Путь 2: сообщения окну. `client` — точка в клиентской области `top`.
pub fn message_click(top: u64, client: (i32, i32)) -> Result<(), String> {
    pointer::post_click(top, client.0, client.1).map_err(why)
}

/// Путь 3: синтетическое перо или касание.
#[derive(Debug)]
pub struct Touch(Synth);

impl Touch {
    /// Создать устройство; ошибка на Windows старше 10 1809.
    pub fn new(pen: bool) -> Result<Self, String> {
        Synth::new(pen).map(Self).map_err(why)
    }

    /// Нажать в точке клиентской области `top`; `contain` включает защиту от кражи фокуса
    /// (`WS_EX_NOACTIVATE` и возврат окна впереди).
    pub fn tap(&self, top: u64, client: (i32, i32), contain: bool) -> Result<(), String> {
        self.0
            .tap(top, client.0, client.1, 1, contain)
            .map(|_| ())
            .map_err(why)
    }
}

/// Окно на основном экране (чужие пробные окна должны стоять на втором).
#[must_use]
pub fn on_primary(top: u64) -> bool {
    pointer::on_primary(top)
}

/// Сколько секунд тишины ввода хозяина нужно до замера.
pub const QUIET_SECS: u64 = 180;

/// Хозяин не трогал ввод последние [`QUIET_SECS`] секунд. Не узнать — считаем, что трогал.
#[must_use]
pub fn owner_quiet() -> bool {
    crate::machine_state()
        .idle_secs
        .is_some_and(|s| s >= QUIET_SECS)
}

/// Можно ли нажимать в эту точку окна: под ней элемент с читаемым именем, не пароль и не
/// опасный по правилам защиты. Иначе отказ с причиной.
pub fn safe_to_press(top: u64, client: (i32, i32)) -> Result<(), String> {
    use alfred_domain::{Reversibility, command_risk};
    let p = pointer::screen_point_of(top, client.0, client.1).map_err(why)?;
    let name = crate::hands::element_name_at(p.x, p.y)
        .map_err(|e| e.to_string())?
        .ok_or("под точкой пароль или элемент без имени: вслепую не нажимаю")?;
    if command_risk(&name) == Reversibility::Reversible {
        Ok(())
    } else {
        Err("под точкой опасный элемент: не нажимаю".to_owned())
    }
}
