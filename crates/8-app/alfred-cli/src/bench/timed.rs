//! Замер `--plan` по частям шага: поиск, действие, проверка, ожидание. Обёртки над руками и
//! часами считают только время и число вызовов; имён, подписей и текста здесь нет.

use std::fmt::Write;
use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use alfred_desktop::{
    Content, ContentLimits, DesktopError, ElementState, FieldText, Focused, InvokeOutcome,
    OpenText, Properties, PropertyLimits, UiActed, UiElement, UiHands, UiOp, UiQuery,
};
use alfred_domain::WindowRef;
use alfred_turn::{Clock, SystemClock};

/// Часть шага.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Part {
    Find,
    Act,
    Check,
    Wait,
}

const PARTS: [&str; 4] = ["поиск", "действие", "проверка", "ожидание"];

/// Счётчики одной строки плана: микросекунды и вызовы по частям.
#[derive(Debug, Default)]
pub(crate) struct Stats {
    us: [AtomicU64; 4],
    calls: [AtomicU64; 4],
}

fn micros(d: Duration) -> u64 {
    u64::try_from(d.as_micros()).unwrap_or(u64::MAX)
}

impl Stats {
    fn add(&self, part: Part, d: Duration) {
        self.us[part as usize].fetch_add(micros(d), Ordering::Relaxed);
        self.calls[part as usize].fetch_add(1, Ordering::Relaxed);
    }

    fn time<T>(&self, part: Part, f: impl FnOnce() -> T) -> T {
        let started = Instant::now();
        let out = f();
        self.add(part, started.elapsed());
        out
    }

    /// Строка чисел за время `total` и сброс счётчиков: «часть мс/вызовы», «прочее» это
    /// набор текста, опрос окон и сам движок.
    pub(crate) fn take(&self, total: Duration) -> String {
        let mut out = String::new();
        let mut known = 0;
        for (i, name) in PARTS.iter().enumerate() {
            let us = self.us[i].swap(0, Ordering::Relaxed);
            let n = self.calls[i].swap(0, Ordering::Relaxed);
            known += us;
            let _ = write!(out, "{name} {}/{n}, ", us / 1000);
        }
        let _ = write!(
            out,
            "прочее {}, всего {} мс",
            micros(total).saturating_sub(known) / 1000,
            total.as_millis()
        );
        out
    }
}

/// Часы исполнителя, считающие ожидания.
pub(crate) struct TimedClock<'a> {
    inner: SystemClock,
    stats: &'a Stats,
}

impl<'a> TimedClock<'a> {
    pub(crate) fn new(stats: &'a Stats) -> Self {
        Self {
            inner: SystemClock::new(),
            stats,
        }
    }
}

impl Clock for TimedClock<'_> {
    fn now(&self) -> Duration {
        self.inner.now()
    }

    fn sleep(&self, d: Duration) {
        self.stats.time(Part::Wait, || self.inner.sleep(d));
    }
}

/// Руки, считающие время каждого вызова; поведение то же.
pub(crate) struct TimedHands<H> {
    pub(crate) inner: H,
    pub(crate) stats: &'static Stats,
}

impl<H: UiHands> UiHands for TimedHands<H> {
    fn tap(&self, window: WindowRef, point: (i32, i32)) -> Result<(), DesktopError> {
        self.stats.time(Part::Act, || self.inner.tap(window, point))
    }

    fn drag(
        &self,
        window: WindowRef,
        path: &[(i32, i32)],
        stop: &dyn Fn() -> bool,
    ) -> Result<(), DesktopError> {
        self.stats
            .time(Part::Act, || self.inner.drag(window, path, stop))
    }

    fn find(&self, window: WindowRef, query: &UiQuery) -> Result<Vec<UiElement>, DesktopError> {
        self.stats
            .time(Part::Find, || self.inner.find(window, query))
    }

    fn states(
        &self,
        window: WindowRef,
        all: &[UiElement],
        budget: Duration,
    ) -> Vec<Option<ElementState>> {
        self.stats
            .time(Part::Check, || self.inner.states(window, all, budget))
    }

    fn find_by_id(
        &self,
        window: WindowRef,
        automation_id: &str,
    ) -> Result<Option<UiElement>, DesktopError> {
        self.stats
            .time(Part::Find, || self.inner.find_by_id(window, automation_id))
    }

    fn invoke(
        &self,
        window: WindowRef,
        el: &UiElement,
        deadline: Duration,
    ) -> Result<InvokeOutcome, DesktopError> {
        self.stats
            .time(Part::Act, || self.inner.invoke(window, el, deadline))
    }

    fn set_text(
        &self,
        window: WindowRef,
        el: &UiElement,
        text: &str,
        deadline: Duration,
    ) -> Result<InvokeOutcome, DesktopError> {
        self.stats.time(Part::Act, || {
            self.inner.set_text(window, el, text, deadline)
        })
    }

    fn act(
        &self,
        window: WindowRef,
        el: &UiElement,
        op: &UiOp,
        deadline: Duration,
    ) -> Result<UiActed, DesktopError> {
        self.stats
            .time(Part::Act, || self.inner.act(window, el, op, deadline))
    }

    fn send_keys(&self, window: WindowRef, chord: &str) -> Result<(), DesktopError> {
        self.stats
            .time(Part::Act, || self.inner.send_keys(window, chord))
    }

    fn send_sequence(&self, window: WindowRef, sequence: &str) -> Result<(), DesktopError> {
        self.stats
            .time(Part::Act, || self.inner.send_sequence(window, sequence))
    }

    fn read(
        &self,
        window: WindowRef,
        el: &UiElement,
        deadline: Duration,
    ) -> Result<ElementState, DesktopError> {
        self.stats
            .time(Part::Check, || self.inner.read(window, el, deadline))
    }

    fn focused_value(&self) -> Result<Option<Box<str>>, DesktopError> {
        self.stats.time(Part::Check, || self.inner.focused_value())
    }

    fn focused_is_password(&self) -> Result<bool, DesktopError> {
        self.stats
            .time(Part::Check, || self.inner.focused_is_password())
    }

    fn click_field(
        &self,
        window: WindowRef,
        el: &UiElement,
        stop: &dyn Fn() -> bool,
    ) -> Result<(), DesktopError> {
        self.stats
            .time(Part::Act, || self.inner.click_field(window, el, stop))
    }

    fn input_at(&self) -> Result<alfred_desktop::InputAt, DesktopError> {
        self.stats.time(Part::Check, || self.inner.input_at())
    }

    fn input_back(&self, window: WindowRef) -> Result<bool, DesktopError> {
        self.stats
            .time(Part::Check, || self.inner.input_back(window))
    }

    fn input_focused_within(&self, area: alfred_desktop::UiRect) -> bool {
        self.stats
            .time(Part::Check, || self.inner.input_focused_within(area))
    }

    fn dialog_in_focus(&self) -> Result<Option<Vec<Focused>>, DesktopError> {
        self.stats
            .time(Part::Check, || self.inner.dialog_in_focus())
    }

    fn focused_is_cell(&self) -> Result<bool, DesktopError> {
        self.stats
            .time(Part::Check, || self.inner.focused_is_cell())
    }

    fn focused_element(&self) -> Result<Option<Focused>, DesktopError> {
        self.stats
            .time(Part::Check, || self.inner.focused_element())
    }

    fn content(
        &self,
        window: WindowRef,
        limits: ContentLimits,
        deadline: Duration,
    ) -> Result<Content, DesktopError> {
        // Идёт в своём потоке рядом с ходом: в части шага не считается.
        self.inner.content(window, limits, deadline)
    }

    fn open_text(
        &self,
        window: WindowRef,
        document: Option<&UiElement>,
        max_chars: usize,
        deadline: Duration,
    ) -> Result<Option<OpenText>, DesktopError> {
        self.inner.open_text(window, document, max_chars, deadline)
    }

    fn field_text(&self, window: WindowRef, deadline: Duration) -> Result<FieldText, DesktopError> {
        self.inner.field_text(window, deadline)
    }

    fn select_piece(
        &self,
        window: WindowRef,
        field: &FieldText,
        cut: Range<usize>,
        deadline: Duration,
    ) -> Result<(), DesktopError> {
        self.inner.select_piece(window, field, cut, deadline)
    }

    fn selected_text(
        &self,
        window: WindowRef,
        document: &UiElement,
        max_chars: usize,
        deadline: Duration,
    ) -> Result<Option<OpenText>, DesktopError> {
        self.inner
            .selected_text(window, document, max_chars, deadline)
    }

    fn inside(
        &self,
        window: WindowRef,
        el: &UiElement,
        deadline: Duration,
    ) -> Result<Vec<UiElement>, DesktopError> {
        self.stats
            .time(Part::Find, || self.inner.inside(window, el, deadline))
    }

    fn outside_documents(&self, window: WindowRef) -> Result<Vec<UiElement>, DesktopError> {
        self.stats
            .time(Part::Find, || self.inner.outside_documents(window))
    }

    fn in_view(
        &self,
        window: WindowRef,
        el: &UiElement,
        deadline: Duration,
    ) -> Result<Vec<UiElement>, DesktopError> {
        self.stats
            .time(Part::Find, || self.inner.in_view(window, el, deadline))
    }

    fn properties(
        &self,
        window: WindowRef,
        limits: PropertyLimits,
        deadline: Duration,
    ) -> Result<Properties, DesktopError> {
        self.inner.properties(window, limits, deadline)
    }

    fn focused_runtime_id(&self) -> Result<Option<Box<[i32]>>, DesktopError> {
        self.stats
            .time(Part::Check, || self.inner.focused_runtime_id())
    }

    fn partial(&self, window: WindowRef) -> bool {
        self.inner.partial(window)
    }

    fn can_send_keys(&self, chord: &str) -> bool {
        self.inner.can_send_keys(chord)
    }

    fn can_send_sequence(&self, sequence: &str) -> bool {
        self.inner.can_send_sequence(sequence)
    }

    fn turn_events(&self, on: bool) {
        self.inner.turn_events(on);
    }
}
