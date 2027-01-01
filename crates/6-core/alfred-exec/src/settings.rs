//! Системные настройки в исполнителе: тема, курсор, шрифт, мышь, громкость, обои и «верни как было».
//!
//! Исполнитель не знает Windows: он говорит с типажом [`SystemSettings`], а настоящую
//! реализацию на `alfred-system` собирает внешний слой. Перед записью запоминается запись отката
//! (последние [`UNDO_DEPTH`]); «верни как было» откатывает самую свежую.

use crate::journal::not_logged;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

use alfred_desktop::Desktop;
use alfred_domain::{
    ActionKind, ActionOutcome, ActionRequest, AppId, Evidence, FailReason, Proof, Seek, SettingCmd,
    WindowRef, WindowState,
};
use alfred_system::{Applied, Kind, Setting, SettingValue, SystemError, Undo};

use crate::services::{Detail, HandsError, UndoFn, WaitReport};
use crate::{CancelToken, Clock, Executor, IntentLog};

/// Сколько записей отката помним: не меньше, чем дел за одну просьбу (сто), иначе «верни» вернёт не все.
pub const UNDO_DEPTH: usize = 128;

/// Системные настройки глазами исполнителя (то же, что публичный API `alfred-system`).
pub trait SystemSettings: Send + Sync {
    /// Текущее значение настройки.
    fn read(&self, kind: Kind) -> Result<SettingValue, SystemError>;
    /// Применить настройку, проверив чтением.
    fn apply(&self, setting: &Setting) -> Result<Applied, SystemError>;
    /// Вернуть значение из записи отката.
    fn undo(&self, record: &Undo) -> Result<Applied, SystemError>;
}

/// Одна запись отката: настройка или файловая операция.
pub(crate) enum UndoEntry {
    /// Вернуть значение настройки и ту, что сменилась вместе с ней (звук был выключен).
    Setting(Undo, Option<Undo>),
    /// Вернуть файл на место или снять таймер (замыкание от службы).
    File(UndoFn),
    /// Вернуть кусок текста в поле программы.
    Text(crate::text_edit::TextBack),
    /// Поставить окна туда, где они стояли.
    Windows(crate::stood_back::Places),
    /// Поставить снова снятое напоминание; как его назвать хозяину.
    Reminder(Box<str>, UndoFn),
}

/// Стопка записей отката: самая свежая сверху. Настройки и файлы в одной стопке,
/// чтобы «верни как было» откатывало то, что сделано последним.
#[derive(Default)]
pub(crate) struct UndoStack(Mutex<UndoRecords>);

/// Записи с порядковыми номерами: по номеру видно, что сделано после отметки.
#[derive(Default)]
struct UndoRecords {
    entries: VecDeque<UndoRecord>,
    /// Номер последней записи.
    last: u64,
    /// Номер нынешней просьбы хозяина.
    request: u64,
    /// Последнее дело, которое само не откатывается: после какой записи и в какой просьбе.
    stuck: Option<(u64, u64)>,
}

struct UndoRecord {
    number: u64,
    request: u64,
    entry: UndoEntry,
}

/// Почему откатывать нечего.
enum NoUndo {
    Empty,
    /// Последнее сделанное не откатывается, а более раннее хозяин вернуть не просил.
    Stuck,
}

/// Оставляет ли дело след, который хозяин мог бы попросить вернуть. Отменённые таймеры
/// записываются сами, а если отменять было нечего, следа нет.
const fn leaves_trace(kind: &ActionKind) -> bool {
    matches!(
        kind,
        ActionKind::OpenApp { .. }
            | ActionKind::OpenFile { .. }
            | ActionKind::MinimizeApp { .. }
            | ActionKind::MaximizeApp { .. }
            | ActionKind::Remember { .. }
            | ActionKind::SetSetting(SettingCmd::Track(_))
    ) || kind.shows_site()
        || (kind.too_early() && !matches!(kind, ActionKind::Timers { .. }))
}

impl UndoRecords {
    /// Окно сохранили: правки в нём теперь и в файле, какой бы просьбой их ни сделали. Была ли такая
    /// правка последним делом: тогда «сохрани» своего следа не оставляет, вернуть просят её же.
    fn saved(&mut self, window: WindowRef) -> bool {
        let mut last = None;
        for record in self.entries.iter_mut().rev() {
            let edit = match &mut record.entry {
                UndoEntry::Text(back) => back.note_saved(window),
                _ => false,
            };
            last.get_or_insert(edit);
        }
        last.unwrap_or(false)
    }
}

impl UndoStack {
    fn lock(&self) -> MutexGuard<'_, UndoRecords> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn push(&self, record: UndoEntry) {
        let mut q = self.lock();
        if q.entries.len() == UNDO_DEPTH {
            q.entries.pop_front();
        }
        q.last += 1;
        let (number, request) = (q.last, q.request);
        q.entries.push_back(UndoRecord {
            number,
            request,
            entry: record,
        });
    }

    /// Хозяин просит новое: «верни как было» относится к последней просьбе целиком.
    pub(crate) fn new_request(&self) {
        self.lock().request += 1;
    }

    /// Дело сделано; `mark` взята до него. Записи отката нет, а след есть: запомнить это.
    fn done(&self, kind: &ActionKind, outcome: &ActionOutcome, mark: u64) {
        // «Не уверен, вышло ли» и прерванное на ходу тоже могли случиться.
        let happened = matches!(
            outcome,
            ActionOutcome::Done { .. }
                | ActionOutcome::Unknown
                | ActionOutcome::Cancelled {
                    before_start: false,
                    ..
                }
        );
        let mut q = self.lock();
        if q.last == mark && happened && leaves_trace(kind) {
            q.stuck = Some((q.last, q.request));
        }
    }

    /// Самая свежая запись; второе значение: в той же просьбе есть и то, что не откатывается.
    fn pop(&self) -> Result<(UndoRecord, bool), NoUndo> {
        let mut q = self.lock();
        let top = q.entries.back().map(|r| (r.number, r.request));
        match (top, q.stuck) {
            // Громкость и открытый сайт в одной просьбе: вернуть громкость можно.
            (Some((n, request)), Some((after, stuck))) if n <= after && request != stuck => {
                Err(NoUndo::Stuck)
            }
            (None, Some(_)) => Err(NoUndo::Stuck),
            _ => {
                let record = q.entries.pop_back().ok_or(NoUndo::Empty)?;
                let part = q.stuck.is_some_and(|(_, stuck)| stuck == record.request);
                Ok((record, part))
            }
        }
    }

    /// Последним Альфред поставил на паузу плеер хозяина.
    fn paused_last(&self) -> bool {
        matches!(
            self.lock().entries.back().map(|r| &r.entry),
            Some(UndoEntry::Setting(u, _))
                if u.kind == Kind::Playing && u.set == SettingValue::Bool(false)
        )
    }

    /// Последней Альфред менял яркость.
    fn dimmed_last(&self) -> bool {
        matches!(
            self.lock().entries.back().map(|r| &r.entry),
            Some(UndoEntry::Setting(u, _)) if u.kind == Kind::Brightness
        )
    }

    /// Вернуть неудавшийся откат на место: его номер прежний, новым он не считается.
    fn put_back(&self, record: UndoRecord) {
        self.lock().entries.push_back(record);
    }

    /// Сколько записей отката сейчас.
    pub(crate) fn len(&self) -> usize {
        self.lock().entries.len()
    }

    /// Номер последней записи: отметка для [`Self::since`].
    pub(crate) fn mark(&self) -> u64 {
        self.lock().last
    }

    /// Сколько записей сделано после отметки и ещё не откачено.
    pub(crate) fn since(&self, mark: u64) -> usize {
        self.lock()
            .entries
            .iter()
            .filter(|r| r.number > mark)
            .count()
    }
}

impl<D: Desktop, C: Clock, L: IntentLog> Executor<D, C, L> {
    /// Запомнить дело для «верни»; `mark` взята до него.
    pub(crate) fn note_done(&self, kind: &ActionKind, outcome: &ActionOutcome, mark: u64) {
        // Сохранённая правка возвращается вместе с файлом.
        let saved = match (kind, outcome) {
            (ActionKind::AppCommand { cmd }, _) if &*cmd.command != "save" => None,
            (ActionKind::AppCommand { .. }, ActionOutcome::Done { evidence }) => {
                Some(evidence.window)
            }
            (ActionKind::AppCommand { .. }, ActionOutcome::Unknown) => {
                self.desktop.foreground().ok().flatten()
            }
            _ => None,
        };
        if !saved.is_some_and(|window| self.undo.lock().saved(window)) {
            self.undo.done(kind, outcome, mark);
        }
    }
}

impl<D, C: Clock, L: IntentLog> Executor<D, C, L> {
    /// Последней Альфред менял яркость: тогда голое «прибавь» о ней.
    pub fn dimmed_last(&self) -> bool {
        self.undo.dimmed_last()
    }

    /// Стоит ли на паузе то, что Альфред остановил последним: тогда голое «дальше» о плеере.
    pub fn player_waits(&self) -> bool {
        self.undo.paused_last()
            && self
                .settings
                .as_deref()
                .is_some_and(|s| s.read(Kind::Playing) == Ok(SettingValue::Bool(false)))
    }
}

impl<D, C: Clock, L: IntentLog> Executor<D, C, L> {
    /// Нынешние громкость и яркость для мозга: «вдвое тише» без них не сосчитать. Читается только
    /// названное: монитор отвечает о яркости десятки миллисекунд.
    #[must_use]
    pub fn level_line(&self, volume: bool, brightness: bool) -> Option<String> {
        let sys = self.settings.as_deref()?;
        let read = |kind: Kind| sys.read(kind).ok().as_ref().and_then(number);
        let mut told = Vec::new();
        if volume && let Some(n) = read(Kind::Volume) {
            let muted = sys.read(Kind::Mute) == Ok(SettingValue::Bool(true));
            told.push(format!(
                "громкость {n}{}",
                if muted {
                    ", звук выключен"
                } else {
                    ""
                }
            ));
        }
        if brightness && let Some(n) = read(Kind::Brightness) {
            told.push(format!("яркость {n}"));
        }
        (!told.is_empty()).then(|| told.join("; "))
    }
}

/// Ограничить значение допустимым диапазоном.
fn shifted(current: u32, delta: i8, lo: u32, hi: u32) -> u32 {
    let moved = i64::from(current) + i64::from(delta);
    u32::try_from(moved.clamp(i64::from(lo), i64::from(hi))).unwrap_or(lo)
}

/// Число из прочитанного значения настройки.
fn number(v: &SettingValue) -> Option<u32> {
    match v {
        SettingValue::Number(n) => Some(*n),
        SettingValue::Percent(p) => Some(u32::from(*p)),
        _ => None,
    }
}

/// Настройка для команды; относительные команды читают текущее значение.
fn resolve(cmd: &SettingCmd, sys: &dyn SystemSettings) -> Result<Setting, SystemError> {
    let current = |kind: Kind| {
        sys.read(kind)
            .ok()
            .and_then(|v| number(&v))
            .ok_or(SystemError::Verify("прежнее значение не прочитано"))
    };
    Ok(match cmd {
        SettingCmd::DarkMode(d) => Setting::DarkMode(*d),
        SettingCmd::CursorSize(n) => Setting::cursor_size_clamped(u32::from(*n)),
        SettingCmd::CursorStep(d) => {
            Setting::CursorSize(shifted(current(Kind::CursorSize)?, *d, 1, 15))
        }
        SettingCmd::TextScale(n) => Setting::text_scale_clamped(u32::from(*n)),
        SettingCmd::TextStep(d) => {
            Setting::TextScale(shifted(current(Kind::TextScale)?, *d, 100, 225))
        }
        SettingCmd::MouseSpeed(n) => Setting::mouse_speed_clamped(u32::from(*n)),
        SettingCmd::MouseStep(d) => {
            Setting::MouseSpeed(shifted(current(Kind::MouseSpeed)?, *d, 1, 20))
        }
        SettingCmd::Volume(n) => Setting::volume_clamped(u32::from(*n)),
        SettingCmd::VolumeStep(d) => {
            Setting::volume_clamped(shifted(current(Kind::Volume)?, *d, 0, 100))
        }
        SettingCmd::Mute(m) => Setting::Mute(*m),
        SettingCmd::Playing(on) => Setting::Playing(*on),
        SettingCmd::Track(next) => Setting::Track(*next),
        SettingCmd::Seek(to) => Setting::Seek(*to),
        SettingCmd::Output(out) => Setting::Output(*out),
        SettingCmd::Mic(on) => Setting::Mic(*on),
        SettingCmd::Wifi(on) => Setting::Wifi(*on),
        SettingCmd::Bluetooth(on) => Setting::Bluetooth(*on),
        SettingCmd::Brightness(n) => Setting::Brightness((*n).min(100)),
        SettingCmd::BrightnessStep(d) => Setting::Brightness(
            u8::try_from(shifted(current(Kind::Brightness)?, *d, 0, 100)).unwrap_or(100),
        ),
        SettingCmd::Wallpaper(path) => Setting::Wallpaper(PathBuf::from(path.as_str())),
    })
}

/// Доказательство: окна у настройки нет, значение прочитано обратно.
fn evidence() -> Option<Evidence> {
    Some(Evidence {
        window: WindowRef::NONE,
        observed: WindowState::gone(AppId::new("system")?),
        proof: Proof::SettingRead,
    })
}

fn failed(e: &SystemError) -> ActionOutcome {
    ActionOutcome::Failed(FailReason::LaunchFailed {
        detail: e.to_string(),
    })
}

fn no_settings() -> ActionOutcome {
    ActionOutcome::Failed(FailReason::LaunchFailed {
        detail: "системные настройки не подключены".to_owned(),
    })
}

/// Итог по ответу системы: изменилось — `Done`, уже так было — `AlreadyDone`.
fn applied(a: &Applied) -> ActionOutcome {
    let Some(evidence) = evidence() else {
        return ActionOutcome::Unknown;
    };
    if a.previous == a.now {
        ActionOutcome::AlreadyDone { evidence }
    } else {
        ActionOutcome::Done { evidence }
    }
}

/// Выполнить `SetSetting`.
pub(crate) fn set<D, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    cmd: &SettingCmd,
    cancel: &CancelToken,
) -> ActionOutcome {
    if cancel.is_cancelled() {
        return ActionOutcome::Cancelled {
            before_start: true,
            observed: None,
        };
    }
    let Some(sys) = ex.settings.as_deref() else {
        return no_settings();
    };
    let setting = match resolve(cmd, sys) {
        Ok(s) => s,
        Err(e) => return failed(&e),
    };
    // Намерение до записи: сбой посреди записи оставит след для `recover`.
    if let Err(e) = ex.log.begin(req) {
        return not_logged(&e);
    }
    // «Громче» при выключенном звуке: громкость выросла бы, а тишина осталась.
    let louder = matches!(cmd, SettingCmd::Volume(1..) | SettingCmd::VolumeStep(1..));
    let silent = louder && sys.read(Kind::Mute) == Ok(SettingValue::Bool(true));
    let outcome = match sys.apply(&setting) {
        Ok(a) => {
            let sound = silent.then(|| sys.apply(&Setting::Mute(false)));
            let (sound, broken) = match sound.transpose() {
                Ok(sound) => (sound, None),
                Err(e) => (None, Some(e)),
            };
            // Прежнее видео плеер на то же место не вернёт.
            let back = !matches!(cmd, SettingCmd::Track(_));
            if back && (a.previous != a.now || sound.is_some()) {
                let sound = sound.as_ref().map(|s| s.undo.clone());
                ex.undo.push(UndoEntry::Setting(a.undo.clone(), sound));
            }
            match (broken, sound) {
                (Some(e), _) => failed(&e),
                (None, Some(sound)) => applied(&sound),
                (None, None) => applied(&a),
            }
        }
        Err(e) => failed(&e),
    };
    ex.log.finish(req.id, &outcome);
    outcome
}

/// Файловый откат одноразовый: не вышел, записи уже нет, хозяин увидит отказ.
fn once(undo: UndoFn) -> ActionOutcome {
    match undo() {
        Ok(false) => crate::world::reported("files"),
        Ok(true) => crate::world::copy_kept("files"),
        Err(e) => ActionOutcome::Failed(FailReason::LaunchFailed {
            detail: match e {
                HandsError::Refused(why) | HandsError::Failed(why) => why.to_owned(),
                _ => "откат файла не удался".to_owned(),
            },
        }),
    }
}

/// В этом запуске возвращать нечего, но прошлый мог кончиться посреди большого дела или сразу после.
fn left_undone<D, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
) -> ActionOutcome {
    let Some((files, undo)) = ex.files.as_deref().and_then(crate::FileHands::left_undone) else {
        return ActionOutcome::Failed(FailReason::NotFound);
    };
    if let Err(e) = ex.log.begin(req) {
        return not_logged(&e);
    }
    let outcome = once(undo);
    if outcome.is_success() {
        let what = format!("прежние имена и места файлов, их {files}");
        ex.put_detail(Detail::Waiting(WaitReport::Restored(what.into())));
    }
    ex.log.finish(req.id, &outcome);
    outcome
}

/// Нажатое или открытое той же просьбой осталось: сказать «вернул как было» было бы неправдой.
pub(crate) fn part_back(outcome: ActionOutcome) -> ActionOutcome {
    match outcome {
        ActionOutcome::Done { mut evidence } | ActionOutcome::AlreadyDone { mut evidence }
            if evidence.proof != Proof::CopyKept =>
        {
            evidence.proof = Proof::PartBack;
            ActionOutcome::Done { evidence }
        }
        other => other,
    }
}

/// Выполнить `UndoLast`: откатить последнее дело хозяина.
pub(crate) fn undo_last<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    cancel: &CancelToken,
) -> ActionOutcome {
    if cancel.is_cancelled() {
        return ActionOutcome::Cancelled {
            before_start: true,
            observed: None,
        };
    }
    drop(ex.take_detail());
    let (record, part) = match ex.undo.pop() {
        Ok(record) => record,
        Err(NoUndo::Empty) => return left_undone(ex, req),
        Err(NoUndo::Stuck) => {
            return ActionOutcome::Failed(FailReason::LaunchFailed {
                detail: "последнее дело само не откатывается, а более раннее я не трогал"
                    .to_owned(),
            });
        }
    };
    if let Err(e) = ex.log.begin(req) {
        ex.undo.put_back(record);
        return not_logged(&e);
    }
    let (number, request) = (record.number, record.request);
    let kept = |entry| UndoRecord {
        number,
        request,
        entry,
    };
    let outcome = match record.entry {
        UndoEntry::Setting(record, with) => {
            let Some(sys) = ex.settings.as_deref() else {
                ex.undo.put_back(kept(UndoEntry::Setting(record, with)));
                let o = no_settings();
                ex.log.finish(req.id, &o);
                return o;
            };
            match sys.undo(&record) {
                Ok(a) => match with.map(|w| sys.undo(&w)) {
                    Some(Ok(w)) => applied(&w),
                    // Звук уже переключили без нас: возвращать его незачем.
                    None | Some(Err(SystemError::Changed)) => applied(&a),
                    Some(Err(e)) => failed(&e),
                },
                Err(e) => {
                    // Не вышло: запись остаётся, хозяин может повторить. Но если значение уже
                    // поменяли без нас, запись мертва и не должна загораживать остальные.
                    if e != SystemError::Changed {
                        ex.undo.put_back(kept(UndoEntry::Setting(record, with)));
                    }
                    failed(&e)
                }
            }
        }
        UndoEntry::File(undo) => once(undo),
        UndoEntry::Text(back) => {
            let (outcome, untouched) = back.put_back(ex, cancel);
            // Ничего не послано: хозяин может вернуть окно вперёд и сказать ещё раз.
            if let Some(back) = untouched {
                ex.undo.put_back(kept(UndoEntry::Text(back)));
            }
            outcome
        }
        UndoEntry::Windows(places) => crate::stood_back::put_back(ex, &places),
        UndoEntry::Reminder(name, undo) => {
            let outcome = once(undo);
            if outcome.is_success() {
                ex.put_detail(Detail::Waiting(WaitReport::Restored(name)));
            }
            outcome
        }
    };
    let outcome = if part { part_back(outcome) } else { outcome };
    ex.log.finish(req.id, &outcome);
    outcome
}

/// Поддельные настройки для тестов: значения в памяти, список применённого, сбои по просьбе.
#[derive(Debug)]
pub struct FakeSettings {
    state: Mutex<FakeState>,
}

#[derive(Debug)]
struct FakeState {
    values: Vec<(Kind, SettingValue)>,
    applied: Vec<Setting>,
    undone: usize,
    unavailable: bool,
}

impl Default for FakeSettings {
    fn default() -> Self {
        Self::new()
    }
}

impl FakeSettings {
    /// Настройки как на чистой Windows: светлая тема, курсор 1, текст 100 %, мышь 10, громкость 50.
    pub fn new() -> Self {
        let values = vec![
            (
                Kind::DarkMode,
                SettingValue::Dark {
                    apps: false,
                    system: false,
                },
            ),
            (Kind::CursorSize, SettingValue::Number(1)),
            (Kind::TextScale, SettingValue::Number(100)),
            (Kind::MouseSpeed, SettingValue::Number(10)),
            (Kind::Volume, SettingValue::Percent(50)),
            (Kind::Mute, SettingValue::Bool(false)),
            (Kind::Playing, SettingValue::Bool(true)),
            (Kind::Track, SettingValue::Id("1".to_owned())),
            (Kind::Place, SettingValue::Number(60)),
            (Kind::Output, SettingValue::Id("Speakers".to_owned())),
            (Kind::Mic, SettingValue::Bool(true)),
            (Kind::Wifi, SettingValue::Bool(true)),
            (Kind::Bluetooth, SettingValue::Bool(true)),
            (Kind::Brightness, SettingValue::Percent(50)),
            (Kind::Wallpaper, SettingValue::Path(PathBuf::new())),
        ];
        Self {
            state: Mutex::new(FakeState {
                values,
                applied: Vec::new(),
                undone: 0,
                unavailable: false,
            }),
        }
    }

    fn lock(&self) -> MutexGuard<'_, FakeState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Задать значение напрямую (не считается применённым).
    pub fn set_value(&self, kind: Kind, value: SettingValue) -> &Self {
        let mut s = self.lock();
        if let Some(slot) = s.values.iter_mut().find(|(k, _)| *k == kind) {
            slot.1 = value;
        }
        drop(s);
        self
    }

    /// Все вызовы теперь отвечают «недоступно» (как не Windows).
    pub fn make_unavailable(&self) -> &Self {
        self.lock().unavailable = true;
        self
    }

    /// Текущее значение.
    pub fn value(&self, kind: Kind) -> Option<SettingValue> {
        self.lock()
            .values
            .iter()
            .find(|(k, _)| *k == kind)
            .map(|(_, v)| v.clone())
    }

    /// Применённые настройки по порядку.
    pub fn applied(&self) -> Vec<Setting> {
        self.lock().applied.clone()
    }

    /// Сколько откатов выполнено.
    pub fn undone(&self) -> usize {
        self.lock().undone
    }
}

fn fake_value(setting: &Setting) -> Option<SettingValue> {
    Some(match setting {
        Setting::DarkMode(d) => SettingValue::Dark {
            apps: *d,
            system: *d,
        },
        Setting::CursorSize(v) | Setting::TextScale(v) | Setting::MouseSpeed(v) => {
            SettingValue::Number(*v)
        }
        Setting::Wallpaper(p) => SettingValue::Path(p.clone()),
        Setting::Volume(v) | Setting::Brightness(v) => SettingValue::Percent(*v),
        Setting::Mute(m)
        | Setting::Wifi(m)
        | Setting::Bluetooth(m)
        | Setting::Playing(m)
        | Setting::Mic(m) => SettingValue::Bool(*m),
        Setting::Track(next) => SettingValue::Id(format!("next {next}")),
        Setting::Seek(Seek::Share(part)) => SettingValue::Number(u32::from(*part)),
        Setting::Seek(Seek::To(at)) => SettingValue::Number(*at),
        Setting::Seek(Seek::By(by)) => SettingValue::Number(60_u32.saturating_add_signed(*by)),
        Setting::Output(out) => SettingValue::Id(format!("{out:?}")),
        Setting::CursorScheme(_) => return None,
    })
}

impl FakeState {
    fn swap(&mut self, kind: Kind, value: SettingValue) -> Result<Applied, SystemError> {
        let slot = self
            .values
            .iter_mut()
            .find(|(k, _)| *k == kind)
            .ok_or(SystemError::Invalid("настройки нет"))?;
        let previous = std::mem::replace(&mut slot.1, value.clone());
        Ok(Applied {
            previous: previous.clone(),
            now: value.clone(),
            undo: Undo {
                kind,
                previous,
                set: value,
            },
        })
    }
}

impl SystemSettings for FakeSettings {
    fn read(&self, kind: Kind) -> Result<SettingValue, SystemError> {
        if self.lock().unavailable {
            return Err(SystemError::Unavailable);
        }
        self.value(kind)
            .ok_or(SystemError::Invalid("настройки нет"))
    }

    fn apply(&self, setting: &Setting) -> Result<Applied, SystemError> {
        let mut s = self.lock();
        if s.unavailable {
            return Err(SystemError::Unavailable);
        }
        setting.validate()?;
        let value = fake_value(setting).ok_or(SystemError::Invalid("схема курсоров не в тесте"))?;
        let applied = s.swap(setting.kind(), value)?;
        s.applied.push(setting.clone());
        Ok(applied)
    }

    fn undo(&self, record: &Undo) -> Result<Applied, SystemError> {
        let mut s = self.lock();
        if s.unavailable {
            return Err(SystemError::Unavailable);
        }
        if s.values
            .iter()
            .any(|(k, v)| *k == record.kind && *v != record.set)
        {
            return Err(SystemError::Changed);
        }
        let applied = s.swap(record.kind, record.previous.clone())?;
        s.undone += 1;
        Ok(applied)
    }
}
