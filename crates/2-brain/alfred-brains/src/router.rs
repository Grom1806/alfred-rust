//! Маршрутизатор мозгов: упавший провайдер заменяется следующим в том же ходу.
//!
//! Порядок хозяина: выбранный в настройках → подписка `Claude` → подписка `ChatGPT` → бесплатное
//! облако → локальная модель; платный ключ никогда не первый. Отказал посреди ответа, когда строки
//! плана уже исполняются: следующий отвечает заново, а читатель узнаёт об этом событием
//! [`BrainEvent::Anew`] и сделанное второй раз не делает.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

use alfred_claude::{BrainEvent, ErrorKind};

use crate::brain::{Brain, BrainRequest, ModelInfo, Trust};
use crate::error::ModelError;
use crate::spend::is_spent;
use crate::stream::error_done;
use crate::tier::Tier;

/// Отдых после лимита запросов или отказа ключа.
pub const COOLDOWN_LIMIT: Duration = Duration::from_mins(30);
/// Отдых после перегрузки, сбоя запуска, обрыва или молчания.
pub const COOLDOWN_SHORT: Duration = Duration::from_mins(1);
/// Сколько ждать первый кусок текста, прежде чем перейти к следующему.
pub const FIRST_TOKEN_TIMEOUT: Duration = Duration::from_secs(5);

/// Сколько ждать хвост хода после нашего прерывания: зависший провайдер не держит маршрутизатор.
const INTERRUPT_GRACE: Duration = Duration::from_secs(15);

/// Обрыв раньше этого срока повторяется один раз у того же провайдера. Дольше ждать второй раз
/// нельзя: выключенный локальный сервер в Windows отказывает секунды.
const RETRY_WITHIN: Duration = Duration::from_secs(1);

/// Запрос с таким запасом ответа — большая работа (рисунок): первый кусок приходит не сразу.
pub const BIG_ANSWER_TOKENS: u32 = 8_000;
/// Сколько тогда ждать первый кусок.
const BIG_FIRST_TOKEN_TIMEOUT: Duration = Duration::from_mins(1);

/// Терпение к единственному провайдеру (см. `patience`), во столько раз дольше обычного.
const PATIENCE_ALONE: u32 = 10;
/// Терпение к сложной просьбе, когда запасной есть.
const PATIENCE_HARD: u32 = 4;

/// Часы: подменяются в тестах, чтобы 30 минут не ждать.
pub trait Clock: Send + Sync {
    /// Текущий момент.
    fn now(&self) -> Instant;
}

/// Настоящие часы.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Instant {
        Instant::now()
    }
}

/// Вид провайдера для порядка в настройках.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProviderKind {
    /// Подписка Claude (`ClaudeCli`).
    ClaudeSubscription,
    /// Подписка `ChatGPT` (`CodexCli`).
    ChatGptSubscription,
    /// Бесплатное облако (`OpenAiCompatible`, `FreeCloud`).
    FreeCloud,
    /// Локальная модель.
    Local,
    /// Платный ключ API.
    PaidKey,
}

/// Порядок по умолчанию; `main` из настроек идёт первым, платный ключ всегда последний.
#[must_use]
pub fn default_order(main: Option<ProviderKind>) -> Vec<ProviderKind> {
    use ProviderKind::{ChatGptSubscription, ClaudeSubscription, FreeCloud, Local, PaidKey};
    let mut order = Vec::with_capacity(5);
    for k in main
        .into_iter()
        .chain([ClaudeSubscription, ChatGptSubscription, FreeCloud, Local])
    {
        if k != PaidKey && !order.contains(&k) {
            order.push(k);
        }
    }
    order.push(PaidKey);
    order
}

/// Расставляет готовые провайдеры по порядку `default_order(main)`; лишние виды пропускаются.
#[must_use]
pub fn order_providers(
    main: Option<ProviderKind>,
    mut items: Vec<(ProviderKind, Box<dyn Brain>)>,
) -> Vec<Box<dyn Brain>> {
    let mut out = Vec::with_capacity(items.len());
    for kind in default_order(main) {
        if let Some(i) = items.iter().position(|(k, _)| *k == kind) {
            out.push(items.remove(i).1);
        }
    }
    out
}

/// Событие маршрутизатора: событие мозга или смена провайдера.
#[derive(Debug, Clone, PartialEq)]
pub enum RoutedEvent {
    /// Обычное событие текущего провайдера.
    Brain(BrainEvent),
    /// Хода переключён на другого провайдера.
    Switched {
        /// Кто отказал.
        from: Box<str>,
        /// Кто продолжает.
        to: Box<str>,
    },
}

struct Slot {
    brain: Box<dyn Brain>,
    cooldown_until: Option<Instant>,
}

/// Маршрутизатор: сам реализует [`Brain`].
pub struct BrainRouter {
    slots: Vec<Slot>,
    clock: Arc<dyn Clock>,
    first_token: Duration,
    active: Option<usize>,
    req: Option<BrainRequest>,
    first_token_deadline: Instant,
    /// До какого момента обрыв текущего провайдера ещё можно повторить; `None` — повтор уже был.
    retry_until: Option<Instant>,
    seen_text: bool,
    finished: bool,
    /// Ход прерван нами (отменённая спекуляция, «стоп»): его хвост с ошибкой — не отказ.
    interrupted: bool,
    /// До какого времени ждём хвост хода после нашего прерывания.
    interrupt_deadline: Option<Instant>,
    /// Чем кончился последний отказ: причина для хозяина, пока все на отдыхе.
    last_failure: Option<Box<str>>,
    pending: VecDeque<RoutedEvent>,
    switches: Vec<(Box<str>, Box<str>)>,
}

impl BrainRouter {
    /// Маршрутизатор над провайдерами в порядке предпочтения; настоящие часы, ожидание 5 с.
    #[must_use]
    pub fn new(providers: Vec<Box<dyn Brain>>) -> Self {
        Self::with_clock(providers, Arc::new(SystemClock))
    }

    /// То же с чужими часами (для тестов отдыха).
    #[must_use]
    pub fn with_clock(providers: Vec<Box<dyn Brain>>, clock: Arc<dyn Clock>) -> Self {
        Self {
            slots: providers
                .into_iter()
                .map(|brain| Slot {
                    brain,
                    cooldown_until: None,
                })
                .collect(),
            clock,
            first_token: FIRST_TOKEN_TIMEOUT,
            active: None,
            req: None,
            first_token_deadline: Instant::now(),
            retry_until: None,
            seen_text: false,
            finished: false,
            interrupted: false,
            interrupt_deadline: None,
            last_failure: None,
            pending: VecDeque::new(),
            switches: Vec::new(),
        }
    }

    /// Меняет предел ожидания первого куска.
    #[must_use]
    pub fn first_token_timeout(mut self, d: Duration) -> Self {
        self.first_token = d;
        self
    }

    /// Забирает накопленные смены `(откуда, куда)`.
    pub fn take_switches(&mut self) -> Vec<(Box<str>, Box<str>)> {
        std::mem::take(&mut self.switches)
    }

    /// Имя провайдера, который сейчас ведёт ход.
    #[must_use]
    pub fn active_name(&self) -> Option<Box<str>> {
        self.active.map(|i| self.slots[i].brain.info().name)
    }

    /// Ищет провайдера начиная с `from`; `prev` — кто отказал (для `Switched`).
    fn advance(&mut self, from: usize, prev: Option<Box<str>>) -> bool {
        let Some(req) = self.req.clone() else {
            return false;
        };
        let now = self.clock.now();
        for i in from..self.slots.len() {
            let info = self.slots[i].brain.info();
            if self.slots[i].cooldown_until.is_some_and(|t| now < t) {
                continue;
            }
            if req.contains_personal && info.trust == Trust::FreeCloud {
                continue;
            }
            self.retry_until = Some(Instant::now() + RETRY_WITHIN);
            let view = req.for_trust(info.trust);
            let mut begun = self.slots[i].brain.start(&view);
            // Тёплый процесс мог умереть, пока молчали: второй запуск поднимет новый.
            if matches!(&begun, Err(e) if e.kind() == ErrorKind::Other) {
                self.retry_until = None;
                begun = self.slots[i].brain.start(&view);
            }
            match begun {
                Ok(()) => {
                    self.active = Some(i);
                    self.seen_text = false;
                    self.finished = false;
                    self.interrupted = false;
                    self.interrupt_deadline = None;
                    let patience = if req.max_tokens.is_some_and(|m| m >= BIG_ANSWER_TOKENS) {
                        BIG_FIRST_TOKEN_TIMEOUT
                    } else {
                        self.first_token * self.patience(i, req.tier)
                    };
                    self.first_token_deadline = Instant::now() + patience;
                    if let Some(from_name) = prev {
                        self.switches.push((from_name.clone(), info.name.clone()));
                        self.pending.push_back(RoutedEvent::Switched {
                            from: from_name,
                            to: info.name,
                        });
                    }
                    return true;
                }
                Err(e) => {
                    // Только вид ошибки: текст отказа (вывод бэкенда, тело ответа) может нести пути и ключи.
                    self.last_failure = Some(format!("{}: {:?}", info.name, e.kind()).into());
                    self.rest(i, e.kind());
                }
            }
        }
        self.active = None;
        false
    }

    /// Во сколько раз дольше обычного ждать первый кусок. Пять секунд хватает простой фразе;
    /// над сложной модель думает дольше, а когда заменить её некем, уход по сроку значит
    /// отказать хозяину вместо ответа (живой случай 22.12: просьба о бюджете оборвана на 5-й
    /// секунде).
    fn patience(&self, i: usize, tier: Tier) -> u32 {
        let now = self.clock.now();
        let replaced = self.slots[i + 1..]
            .iter()
            .any(|s| s.cooldown_until.is_none_or(|t| t <= now));
        match (replaced, tier) {
            (false, _) => PATIENCE_ALONE,
            (true, Tier::Main) => PATIENCE_HARD,
            (true, Tier::Fast) => 1,
        }
    }

    fn rest(&mut self, i: usize, kind: ErrorKind) {
        let d = match kind {
            ErrorKind::RateLimited | ErrorKind::Auth => COOLDOWN_LIMIT,
            _ => COOLDOWN_SHORT,
        };
        self.slots[i].cooldown_until = Some(self.clock.now() + d);
    }

    /// Обрыв до первого куска текста: один раз сразу повторить ход у того же провайдера, чтобы
    /// случайный сбой связи не отправлял его на отдых. Срок первого куска остаётся прежним.
    /// Лимит, вход, перегрузка, молчание и уже потраченные токены не повторяются.
    fn again(&mut self, i: usize) -> bool {
        if self.retry_until.take().is_none_or(|t| Instant::now() >= t) {
            return false;
        }
        let Some(req) = &self.req else {
            return false;
        };
        let brain = &mut self.slots[i].brain;
        let view = req.for_trust(brain.info().trust);
        brain.start(&view).is_ok()
    }

    /// Провайдер `i` отказал до первого куска: отдых и переход к следующему.
    fn fail(&mut self, i: usize, kind: ErrorKind, last: Option<BrainEvent>) {
        self.rest(i, kind);
        self.slots[i].brain.interrupt();
        let name = self.slots[i].brain.info().name;
        self.last_failure = Some(format!("{name}: {kind:?}").into());
        if !self.advance(i + 1, Some(name)) {
            self.pending
                .push_back(RoutedEvent::Brain(last.unwrap_or_else(|| error_done(kind))));
        }
    }

    /// Провайдер `i` отказал посреди ответа: на тот же вопрос отвечает следующий, если он есть.
    fn hand_over(&mut self, i: usize, kind: ErrorKind) -> bool {
        let name = self.slots[i].brain.info().name;
        let why = format!("{name}: {kind:?}");
        if !self.advance(i + 1, Some(name)) {
            self.active = Some(i);
            return false;
        }
        self.rest(i, kind);
        self.last_failure = Some(why.into());
        true
    }

    /// Следующее событие с учётом смен провайдера.
    pub fn next_routed(&mut self, timeout: Duration) -> Option<RoutedEvent> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(e) = self.pending.pop_front() {
                return Some(e);
            }
            let active = self.active?;
            let now = Instant::now();
            let left = deadline.saturating_duration_since(now);
            let wait = if self.interrupted {
                // Своё прерывание не отказ, но и ждать хвост вечно нельзя.
                left.min(
                    self.interrupt_deadline
                        .map_or(left, |t| t.saturating_duration_since(now)),
                )
            } else if self.seen_text {
                left
            } else {
                left.min(self.first_token_deadline.saturating_duration_since(now))
            };
            let Some(ev) = self.slots[active].brain.next_event(wait) else {
                if !self.seen_text
                    && !self.interrupted
                    && Instant::now() >= self.first_token_deadline
                {
                    self.fail(active, ErrorKind::Other, None);
                    continue;
                }
                if self.interrupted
                    && !self.finished
                    && self.interrupt_deadline.is_some_and(|t| Instant::now() >= t)
                {
                    // Провайдер молчит после прерывания: закрываем ход, не засчитывая отказ.
                    self.slots[active].brain.release();
                    self.active = None;
                    self.finished = true;
                    return Some(RoutedEvent::Brain(BrainEvent::Closed));
                }
                if Instant::now() >= deadline {
                    return None;
                }
                continue;
            };
            let broke = match &ev {
                BrainEvent::Done(s) if s.is_error => s.error_kind.or(Some(ErrorKind::Other)),
                BrainEvent::Closed if !self.finished => Some(ErrorKind::Other),
                _ => None,
            };
            if let Some(kind) = broke.filter(|_| self.seen_text && !self.interrupted)
                && self.hand_over(active, kind)
            {
                return Some(RoutedEvent::Brain(BrainEvent::Anew));
            }
            match ev {
                BrainEvent::TextDelta(_) | BrainEvent::Text(_) => {
                    self.seen_text = true;
                    return Some(RoutedEvent::Brain(ev));
                }
                BrainEvent::Done(s) if s.is_error && !self.seen_text && !self.interrupted => {
                    let kind = s.error_kind.unwrap_or(ErrorKind::Other);
                    if kind == ErrorKind::Other && !is_spent(&s) && self.again(active) {
                        continue;
                    }
                    self.fail(active, kind, Some(BrainEvent::Done(s)));
                }
                BrainEvent::Closed if !self.seen_text && !self.finished && !self.interrupted => {
                    if self.again(active) {
                        continue;
                    }
                    self.fail(active, ErrorKind::Other, Some(BrainEvent::Closed));
                }
                other => {
                    if matches!(other, BrainEvent::Done(_)) {
                        self.finished = true;
                    }
                    return Some(RoutedEvent::Brain(other));
                }
            }
        }
    }
}

impl Brain for BrainRouter {
    fn start(&mut self, req: &BrainRequest) -> Result<(), ModelError> {
        if !req.same_deed {
            // Чужое могло остаться и у того, кому этот ход не достанется.
            self.deed_over();
        }
        if let Some(i) = self.active.take() {
            self.slots[i].brain.interrupt();
        }
        self.pending.clear();
        self.req = Some(req.clone());
        if self.advance(0, None) {
            Ok(())
        } else {
            Err(self
                .last_failure
                .clone()
                .map_or(ModelError::NoProvider, ModelError::Unavailable))
        }
    }

    fn next_event(&mut self, timeout: Duration) -> Option<BrainEvent> {
        let deadline = Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.next_routed(left)? {
                RoutedEvent::Brain(e) => return Some(e),
                RoutedEvent::Switched { .. } => {}
            }
        }
    }

    fn interrupt(&mut self) {
        if let Some(i) = self.active {
            self.interrupted = true;
            self.interrupt_deadline = Some(Instant::now() + INTERRUPT_GRACE);
            self.slots[i].brain.interrupt();
        }
    }

    fn warm(&mut self, system: &str) {
        // Только первый: запасные нужны редко, а процесс занимает память.
        if let Some(slot) = self.slots.first_mut() {
            slot.brain.warm(system);
        }
    }

    fn release(&mut self) {
        if let Some(i) = self.active {
            self.slots[i].brain.release();
        }
    }

    fn deed_over(&mut self) {
        for slot in &mut self.slots {
            slot.brain.deed_over();
        }
    }

    fn rest(&mut self) {
        for slot in &mut self.slots {
            slot.brain.rest();
        }
    }

    /// Прошлый ход мог вести запасной, а следующий снова начнёт главный: его отдых кончился.
    fn recalls(&self) -> bool {
        let now = self.clock.now();
        let next = (self.slots.iter()).position(|s| s.cooldown_until.is_none_or(|t| t <= now));
        self.active
            .is_some_and(|i| next == Some(i) && self.slots[i].brain.recalls())
    }

    fn forget_talk(&mut self) {
        for slot in &mut self.slots {
            slot.brain.forget_talk();
        }
    }

    fn info(&self) -> ModelInfo {
        self.active.map_or_else(
            || ModelInfo {
                name: "router".into(),
                trust: Trust::Local,
                ctx_tokens: 0,
            },
            |i| self.slots[i].brain.info(),
        )
    }
}

#[cfg(test)]
mod tests;
