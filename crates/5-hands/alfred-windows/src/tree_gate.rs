//! Можно ли читать дерево окна: защита программ, которые от чтения зависают.
//!
//! Бывает окно, при котором один запрос всего дерева раздувает программу на гигабайты и она
//! перестаёт отвечать, а запрос внутри неё идёт и после того, как мы перестали ждать. Поэтому
//! окно, которого не было при прошлом удачном чтении (или диалог у незнакомого процесса), сначала
//! обходится по одному элементу с пределами и присмотром за памятью и откликом. Обошлось —
//! этому виду окна дальше можно читать как обычно. Раздулась память — дерево при таком окне не
//! читается совсем, пока не обновится программа. Просто не ответила в срок — ждём ответа и
//! пробуем ещё раз: здоровая программа тоже бывает занята; второй раз — запрет до перезапуска
//! Альфреда. Окна больше нет — запрет не действует. Правило общее, имён программ здесь нет;
//! второй документ того же вида, что уже прочитан, заново не обходится.
//!
//! Узел, на чьих детях растёт память или пропадает ответ, запоминается по роли и классу, и при
//! этом виде окна его поддерево больше не спрашивается: остальное читается по узлам. Узел без
//! класса не запоминается: под одну роль попали бы и здоровые, тогда не читается всё окно. Кто
//! обходить по узлам не умеет, получает отказ.
//!
//! Здесь только решения (проверяются на любой ОС); окна, память и обходчик даёт `sys`.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// Сколько видов вредных узлов пропускать у окна: каждый новый стоит программе вздутия, дальше
/// дешевле не читать окно вовсе.
const MAX_SKIPS: usize = 3;
/// Отклик окна спрашивается не реже этого.
const PROBE_EVERY: Duration = Duration::from_millis(50);
/// Больше элементов осторожный обход не идёт.
const MAX_STEPS: usize = 5000;
/// Дольше осторожный обход не идёт.
const MAX_WALK: Duration = Duration::from_secs(6);
/// Узел с таким числом детей — повод сразу проверить отклик окна.
const BATCH: usize = 50;
/// Шаг дольше этого — повод проверить сразу, не дожидаясь конца пачки.
const SLOW_STEP: Duration = Duration::from_millis(200);
/// Такой рост памяти от чтения означает, что программу оно раздувает.
const MAX_GROWTH: u64 = 100 * 1024 * 1024;
/// Чтение, идущее дольше, считается зависшим: рядом второе не начинается.
const STUCK: Duration = Duration::from_secs(1);

/// Видимое окно процесса.
#[derive(Debug, Clone)]
pub(crate) struct Window {
    pub(crate) handle: u64,
    /// У окна есть владелец (диалог).
    pub(crate) owned: bool,
    /// Класс окна.
    pub(crate) class: Box<str>,
    /// Сколько у него дочерних окон: различает разные диалоги одного класса.
    pub(crate) children: u32,
}

/// Что гейт спрашивает у системы.
pub(crate) trait Env {
    /// Имя исполняемого файла и его версия.
    fn program(&self, pid: u32) -> (Box<str>, Box<str>);
    /// Видимые окна процесса.
    fn windows(&self, pid: u32) -> Vec<Window>;
    /// Занятая процессом память, байт.
    fn memory(&self, pid: u32) -> Option<u64>;
    /// Отвечает ли окно (короткое пустое сообщение).
    fn responds(&self, handle: u64) -> bool;
}

/// Вид узла дерева: тип элемента и имя класса.
pub(crate) type Node = (i32, Box<str>);

/// Узлы, детей которых спрашивать нельзя.
pub(crate) type Skips = HashSet<Node>;

/// Один шаг обхода: у какого узла спросили очередного ребёнка и что вышло.
pub(crate) struct Expanded {
    /// `None` — корень окна: пропустить его значило бы не читать окно.
    pub(crate) node: Option<Node>,
    /// Сколько нашлось; `Err` — программа не ответила в срок или узел исчез.
    pub(crate) children: Result<usize, ()>,
}

/// Обход дерева по узлам.
pub(crate) trait Steps {
    /// Спросить один следующий элемент: между запросами проверяется память. `None` — дерево кончилось.
    fn step(&mut self) -> Option<Expanded>;
}

/// Почему дерево не читается.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// При этом окне программы читать нельзя.
    Marked,
    /// Программа не ответила и ещё молчит.
    Silent,
    /// Идёт осторожный обход или зависшее чтение.
    Busy,
    /// Читать можно только по узлам, а просят всё дерево одним запросом.
    Partial,
}

/// Вид окна: программа, версия, класс.
type Kind = (Box<str>, Box<str>, Box<str>);

#[derive(Default)]
struct State {
    /// Виды окон, при которых дерево не читается. `true` — доказано ростом памяти: помнится и
    /// после перезапуска.
    blocked: HashMap<Kind, bool>,
    /// Виды окон, при которых программа один раз не ответила в срок.
    slow: HashSet<Kind>,
    /// Вредные узлы по видам окон; `true` — доказано ростом памяти, помнится после перезапуска.
    skips: HashMap<Kind, HashMap<Node, bool>>,
    /// Виды окон, пройденные спокойно: вид, дочерних окон → элементов.
    safe: HashMap<(Kind, u32), usize>,
    /// Окна процесса при последнем удачном чтении.
    good: HashMap<u32, Seen>,
    /// Не ответившие процессы и окно, которым проверять отклик.
    silent: HashMap<u32, u64>,
    /// Идущие чтения.
    flying: Vec<Flight>,
    probing: HashSet<u32>,
}

/// Окна, при которых чтение прошло спокойно.
struct Seen {
    handles: HashSet<u64>,
    /// Классы обычных окон (не диалогов): второй документ такого же вида не подозрителен.
    classes: HashSet<Box<str>>,
}

/// Идущее чтение.
#[derive(Clone, Copy)]
struct Flight {
    pid: u32,
    hwnd: u64,
    since: Instant,
    /// Память программы до чтения.
    memory: Option<u64>,
}

impl State {
    /// Программе стало плохо при этом виде окна. Рост памяти считается сразу и навсегда, молчание —
    /// со второго раза и до перезапуска. Если виновный узел известен, дальше пропускается он,
    /// иначе окно не читается.
    fn blame(&mut self, kind: Kind, node: Option<&Node>, swollen: bool) {
        self.safe.retain(|(k, _), _| *k != kind);
        if !swollen && self.slow.insert(kind.clone()) {
            return;
        }
        if let Some(node) = node.filter(|(_, class)| !class.is_empty()) {
            let skips = self.skips.entry(kind.clone()).or_default();
            if skips.len() < MAX_SKIPS && !skips.contains_key(node) {
                skips.insert(node.clone(), swollen);
                return;
            }
        }
        if swollen {
            self.blocked.insert(kind, true);
        } else {
            self.blocked.entry(kind).or_insert(false);
        }
    }

    /// Плохо стало от самого чтения: виноваты новые окна, а без них — те, при которых читали по
    /// узлам.
    fn blame_read(
        &mut self,
        program: &(Box<str>, Box<str>),
        windows: &[Window],
        new: &[Window],
        swollen: bool,
    ) {
        let partial = |w: &&Window| self.skips.contains_key(&kind(program, w));
        let blamed: Vec<Kind> = if new.is_empty() {
            let listed = windows.iter().filter(partial);
            listed.map(|w| kind(program, w)).collect()
        } else {
            new.iter().map(|w| kind(program, w)).collect()
        };
        for kind in blamed {
            self.blame(kind, None, swollen);
        }
    }

    /// Что пропускать, пока открыты эти окна.
    fn skips_for(&self, program: &(Box<str>, Box<str>), windows: &[Window]) -> Skips {
        windows
            .iter()
            .filter_map(|w| self.skips.get(&kind(program, w)))
            .flat_map(|nodes| nodes.keys().cloned())
            .collect()
    }
}

/// Память о программах; пометки переживают перезапуск в файле.
pub(crate) struct Gate {
    state: Mutex<State>,
    file: Option<PathBuf>,
}

fn kind(program: &(Box<str>, Box<str>), window: &Window) -> Kind {
    (
        program.0.clone(),
        program.1.clone(),
        window.class.replace(['\t', '\n', '\r'], " ").into(),
    )
}

/// Окна, которым пока нет доверия: не виденные при прошлом удачном чтении, а у незнакомого
/// процесса — диалоги.
fn suspects(state: &State, pid: u32, windows: &[Window]) -> Vec<Window> {
    windows
        .iter()
        .filter(|w| match state.good.get(&pid) {
            Some(seen) => {
                !seen.handles.contains(&w.handle) && (w.owned || !seen.classes.contains(&w.class))
            }
            None => w.owned,
        })
        .cloned()
        .collect()
}

impl Gate {
    pub(crate) fn new(file: Option<PathBuf>) -> Self {
        let mut state = State::default();
        let saved = file.as_ref().and_then(|f| std::fs::read_to_string(f).ok());
        for line in saved.as_deref().unwrap_or_default().lines() {
            let p: Vec<&str> = line.split('\t').collect();
            let key = |p: &[&str]| -> Kind { (p[1].into(), p[2].into(), p[3].into()) };
            match p.as_slice() {
                ["block", _, _, _] => {
                    state.blocked.insert(key(&p), true);
                }
                ["skip", _, _, _, role, class] => {
                    if let Ok(role) = role.parse() {
                        let nodes = state.skips.entry(key(&p)).or_default();
                        nodes.insert((role, (*class).into()), true);
                    }
                }
                ["safe", _, _, _, children, elements] => {
                    if let (Ok(c), Ok(n)) = (children.parse(), elements.parse()) {
                        state.safe.insert((key(&p), c), n);
                    }
                }
                _ => {}
            }
        }
        Self {
            state: Mutex::new(state),
            file,
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn save(&self, state: &State) {
        let Some(file) = &self.file else { return };
        let mut out = String::new();
        for ((e, v, c), _) in state.blocked.iter().filter(|(_, proven)| **proven) {
            let _ = writeln!(out, "block\t{e}\t{v}\t{c}");
        }
        for ((e, v, c), nodes) in &state.skips {
            for ((role, class), _) in nodes.iter().filter(|(_, proven)| **proven) {
                let class = class.replace(['\t', '\n', '\r'], " ");
                let _ = writeln!(out, "skip\t{e}\t{v}\t{c}\t{role}\t{class}");
            }
        }
        for (((e, v, c), children), elements) in &state.safe {
            let _ = writeln!(out, "safe\t{e}\t{v}\t{c}\t{children}\t{elements}");
        }
        if let Some(dir) = file.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(file, out);
    }

    /// Дерево при этих окнах под запретом или программа молчит. Ничего не читает и не обходит.
    pub(crate) fn check(&self, env: &impl Env, pid: u32) -> Result<(), Refusal> {
        let silent = self.lock().silent.get(&pid).copied();
        if let Some(handle) = silent {
            if !env.responds(handle) {
                return Err(Refusal::Silent);
            }
            self.lock().silent.remove(&pid);
        }
        let slow: Vec<Flight> = {
            let state = self.lock();
            if state.probing.contains(&pid) {
                return Err(Refusal::Busy);
            }
            let long = |f: &&Flight| f.pid == pid && f.since.elapsed() > STUCK;
            state.flying.iter().filter(long).copied().collect()
        };
        // Большое окно здоровой программы тоже читается дольше секунды: рядом с ним работать можно.
        if slow
            .iter()
            .any(|f| !env.responds(f.hwnd) || grown(f.memory, env.memory(pid)))
        {
            return Err(Refusal::Busy);
        }
        // Пометок нет — окна перечислять незачем: проверка идёт на каждый поиск.
        if self.lock().blocked.is_empty() {
            return Ok(());
        }
        let windows = env.windows(pid);
        let state = self.lock();
        let new = suspects(&state, pid, &windows);
        if new.is_empty() {
            return Ok(());
        }
        let program = env.program(pid);
        if new
            .iter()
            .any(|w| state.blocked.contains_key(&kind(&program, w)))
        {
            return Err(Refusal::Marked);
        }
        Ok(())
    }

    /// Что пропускать при нынешних окнах процесса.
    fn skips(&self, env: &impl Env, pid: u32) -> Skips {
        if self.lock().skips.is_empty() {
            return Skips::new();
        }
        let (program, windows) = (env.program(pid), env.windows(pid));
        self.lock().skips_for(&program, &windows)
    }

    /// Можно ли читать всё дерево одним запросом (и подписываться на него).
    pub(crate) fn whole(&self, env: &impl Env, pid: u32) -> Result<(), Refusal> {
        self.check(env, pid)?;
        if self.skips(env, pid).is_empty() {
            Ok(())
        } else {
            Err(Refusal::Partial)
        }
    }

    /// Прочитать дерево процесса `pid`: проверить запрет, незнакомые окна сначала обойти
    /// осторожно (`walk`), после чтения посмотреть, не навредило ли оно. `by_nodes` — чтение
    /// умеет пропускать вредные узлы, которые получает.
    pub(crate) fn read<S: Steps, T, E>(
        &self,
        env: &impl Env,
        pid: u32,
        hwnd: u64,
        by_nodes: bool,
        mut walk: impl FnMut(u64, &Skips) -> Option<S>,
        read: impl FnOnce(&Skips) -> Result<T, E>,
    ) -> Result<Result<T, E>, Refusal> {
        self.check(env, pid)?;
        let skips = self.skips(env, pid);
        if !by_nodes && !skips.is_empty() {
            return Err(Refusal::Partial);
        }
        let windows = env.windows(pid);
        let new = suspects(&self.lock(), pid, &windows);
        let mut program = None;
        if !new.is_empty() {
            program = Some(env.program(pid));
        }
        for window in &new {
            let Some(program) = &program else { break };
            let key = (kind(program, window), window.children);
            if self.lock().safe.contains_key(&key) {
                continue;
            }
            if !self.lock().probing.insert(pid) {
                return Err(Refusal::Busy);
            }
            let mut probe =
                |handle| walk(handle, &skips).map(|steps| careful(env, pid, handle, steps));
            let mut harmed = window.handle;
            let mut walked = probe(window.handle);
            // Второе обычное окно может быть просто большим документом: предел обхода ему не вина.
            // Диалог таким не бывает, у него это признак бесконечного дерева.
            if matches!(walked, Some(Err((Stop::TooBig, _)))) && !window.owned {
                walked = Some(Ok(MAX_STEPS));
            }
            // Само читаемое окно тоже: раздуть программу может и его чтение рядом с новым окном.
            // Но просто большое окно виной не считается — только вред программе.
            if matches!(walked, Some(Ok(_)))
                && window.handle != hwnd
                && let Some(Err((stop @ (Stop::Swollen | Stop::Silent), node))) = probe(hwnd)
            {
                (walked, harmed) = (Some(Err((stop, node))), hwnd);
            }
            let alive = env.windows(pid).iter().any(|w| w.handle == window.handle);
            let mut state = self.lock();
            state.probing.remove(&pid);
            match walked {
                Some(Ok(elements)) => {
                    state.safe.insert(key, elements);
                    self.save(&state);
                }
                Some(Err((Stop::TooBig, _))) if alive => {
                    state.blocked.entry(key.0).or_insert(false);
                    return Err(Refusal::Marked);
                }
                // Окно закрыли во время обхода — вины программы нет, если только её не раздуло.
                Some(Err((stop @ (Stop::Swollen | Stop::Silent), node)))
                    if alive || stop == Stop::Swollen =>
                {
                    state.blame(key.0, node.as_ref(), stop == Stop::Swollen);
                    state.silent.insert(pid, harmed);
                    self.save(&state);
                    return Err(match stop {
                        Stop::Swollen => Refusal::Marked,
                        _ => Refusal::Silent,
                    });
                }
                _ => return Err(Refusal::Busy),
            }
        }
        let before = env.memory(pid);
        let began = Instant::now();
        self.lock().flying.push(Flight {
            pid,
            hwnd,
            since: began,
            memory: before,
        });
        let result = read(&skips);
        let hung = (result.is_err() || began.elapsed() > STUCK) && !env.responds(hwnd);
        let swollen = (!new.is_empty() || !skips.is_empty()) && grown(before, env.memory(pid));
        let mut state = self.lock();
        let ours = |f: &Flight| f.pid == pid && f.since == began;
        if let Some(i) = state.flying.iter().position(ours) {
            state.flying.swap_remove(i);
        }
        if hung {
            state.silent.insert(pid, hwnd);
        }
        if swollen || hung && !new.is_empty() {
            let program = program.unwrap_or_else(|| env.program(pid));
            state.blame_read(&program, &windows, &new, swollen);
            self.save(&state);
        }
        if result.is_ok() && !hung && !swollen {
            let plain = windows.iter().filter(|w| !w.owned);
            let seen = Seen {
                handles: windows.iter().map(|w| w.handle).collect(),
                classes: plain.map(|w| w.class.clone()).collect(),
            };
            state.good.insert(pid, seen);
        }
        Ok(result)
    }
}

pub(crate) fn grown(before: Option<u64>, now: Option<u64>) -> bool {
    matches!((before, now), (Some(a), Some(b)) if b.saturating_sub(a) > MAX_GROWTH)
}

/// Почему обход не дошёл до конца.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stop {
    /// Память программы выросла.
    Swollen,
    /// Окно или UIA не ответили в срок.
    Silent,
    /// Дерево не уложилось в пределы, программа при этом здорова.
    TooBig,
    /// Дерево изменилось под обходом (элемент исчез), программа здорова: попробовать позже.
    Moved,
}

/// Осторожный обход: сколько элементов, или причина и узел, после которого стало плохо.
fn careful(
    env: &impl Env,
    pid: u32,
    handle: u64,
    mut steps: impl Steps,
) -> Result<usize, (Stop, Option<Node>)> {
    let before = env.memory(pid);
    let began = Instant::now();
    let healthy = || {
        if grown(before, env.memory(pid)) {
            Err(Stop::Swollen)
        } else if env.responds(handle) {
            Ok(())
        } else {
            Err(Stop::Silent)
        }
    };
    let mut total = 0;
    let mut probed = Instant::now();
    loop {
        let step = Instant::now();
        let Some(Expanded { node, children }) = steps.step() else {
            break;
        };
        // Память дёшево проверить после каждого узла — так виден виновный.
        if grown(before, env.memory(pid)) {
            return Err((Stop::Swollen, node));
        }
        let Ok(children) = children else {
            healthy().map_err(|stop| (stop, node.clone()))?;
            return Err(if step.elapsed() > STUCK {
                (Stop::Silent, node)
            } else {
                (Stop::Moved, None)
            });
        };
        total += children;
        if children >= BATCH || step.elapsed() > SLOW_STEP || probed.elapsed() >= PROBE_EVERY {
            healthy().map_err(|stop| (stop, node))?;
            probed = Instant::now();
        }
        if total > MAX_STEPS || began.elapsed() > MAX_WALK {
            healthy().map_err(|stop| (stop, None))?;
            return Err((Stop::TooBig, None));
        }
    }
    healthy().map_err(|stop| (stop, None))?;
    Ok(total)
}

#[cfg(test)]
mod tests;
