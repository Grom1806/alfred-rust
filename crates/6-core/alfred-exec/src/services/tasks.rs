//! Напоминания, таймеры и ожидания.

use std::fmt;

use super::{HandsError, UndoFn};

/// Дела (`alfred-tasks`): напоминания и таймеры. Сама служба их и звонит.
pub trait TaskHands: Send + Sync {
    /// Напомнить через `after_secs` секунд.
    ///
    /// # Errors
    /// [`HandsError`], если дело не записалось.
    fn remind(&self, after_secs: u32, text: &str) -> Result<Planned, HandsError>;
    /// Который час у хозяина: секунды Unix и местное смещение в минутах.
    fn now(&self) -> (i64, i32);
    /// Поставить таймер на `secs` секунд.
    ///
    /// # Errors
    /// [`HandsError`], если дело не записалось.
    fn timer(&self, secs: u32) -> Result<Planned, HandsError>;
    /// Напомнить в местное время `minute` (минута суток) в этот день. `either_half` - час сказан
    /// без «утра/вечера»: берётся ближайший из двух. Прошедшее сегодня время переносится на завтра.
    ///
    /// # Errors
    /// [`HandsError::Ambiguous`], если подходят два дня, [`HandsError::NotFound`], если такого дня
    /// не будет; иначе дело не записалось.
    fn remind_at(
        &self,
        minute: u16,
        either_half: bool,
        day: alfred_domain::RemindDay,
        text: &str,
    ) -> Result<(Reminded, Planned), HandsError>;
    /// Поставленные таймеры и напоминания: отменить, узнать остаток или число.
    ///
    /// # Errors
    /// [`HandsError`], если дела недоступны.
    fn timers(&self, op: alfred_domain::TimersOp) -> Result<TimersReport, HandsError>;
    /// Поставить ожидание: дождавшись, сказать или сделать названное.
    ///
    /// # Errors
    /// [`HandsError`], если дело не записалось или этого здесь не дождаться.
    fn wait(
        &self,
        plan: &alfred_domain::WaitPlan,
    ) -> Result<(Option<WaitNote>, Planned), HandsError>;
    /// Когда наступит названное время («в одиннадцать»), чтобы назвать его в вопросе. `None`:
    /// не узнать.
    fn soonest(&self, minute: u16, either_half: bool, tomorrow: bool) -> Option<Reminded>;
    /// Чего ждём: «закроется Excel», «докачается файл».
    ///
    /// # Errors
    /// [`HandsError`], если дела недоступны.
    fn waits(&self) -> Result<Vec<Box<str>>, HandsError>;
    /// Те же ожидания, а с `planned` расписание, для листа: только вид и срок, без слов хозяина,
    /// имён и файлов.
    fn wait_rows(&self, planned: bool) -> Vec<Coming> {
        let _ = planned;
        Vec::new()
    }
    /// Снять ожидания; возвращает, какие сняты.
    ///
    /// # Errors
    /// [`HandsError`], если дела недоступны.
    fn cancel_waits(&self, pick: &alfred_domain::WaitPick) -> Result<Vec<Box<str>>, HandsError>;
    /// Что стоит на время, ближайшее первым: дела и напоминания, «каждый день в 8:00 …».
    ///
    /// # Errors
    /// [`HandsError`], если дела недоступны.
    fn agenda(&self) -> Result<Vec<Box<str>>, HandsError>;
    /// Снять из расписания дело или напоминание по словам или времени `about`; `all` снимает всё,
    /// что подходит. Без `all` подходит несколько: ни одно не снимается, называются все.
    ///
    /// # Errors
    /// [`HandsError`], если дела недоступны или отмена не записалась.
    fn cancel_planned(&self, about: &str, all: bool) -> Result<ReminderOff, HandsError>;
    /// Снять одно напоминание по словам или времени `about`. Подходит несколько: ни одно не
    /// снимается, называются все.
    ///
    /// # Errors
    /// [`HandsError`], если дела недоступны или отмена не записалась.
    fn cancel_reminder(&self, about: &str) -> Result<ReminderOff, HandsError>;
    /// Как вернуть только что снятые таймеры и напоминания; отдаётся один раз.
    fn take_undo(&self) -> Option<UndoFn> {
        None
    }
}

/// Поставленный таймер или напоминание: снять именно его, а не ближайшее.
pub struct Planned {
    /// Как снять.
    pub undo: UndoFn,
}

impl fmt::Debug for Planned {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Planned").finish_non_exhaustive()
    }
}

/// Что стоит знать хозяину сразу, как ожидание поставлено.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitNote {
    /// Сейчас ничего не качается: ждём новую загрузку.
    NothingDownloading,
    /// Программа и так не открыта: ждём, пока откроется и закроется.
    NotOpen,
    /// Ближайшее время «в 8» выбрано такое.
    At(Reminded),
}

/// Итог просьбы об ожиданиях.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WaitReport {
    /// Поставлено, с оговоркой.
    Noted(WaitNote),
    /// Чего ждём или что сняли.
    Titles(Vec<Box<str>>),
    /// Чего ждём или что стоит на время: слова для голоса и строки для листа.
    Listed {
        /// Что называется вслух.
        titles: Vec<Box<str>>,
        /// Что видно на экране.
        rows: Vec<Coming>,
        /// Это расписание.
        planned: bool,
    },
    /// Что стало с напоминанием, которое просили снять.
    Reminder(ReminderOff),
    /// «Верни как было» поставило это напоминание снова.
    Restored(Box<str>),
}

/// Итог просьбы снять напоминание. Слова напоминаний хозяин говорил сам.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReminderOff {
    /// Снято это.
    Gone(Box<str>),
    /// Подходит несколько, не снято ничего.
    Which(Vec<Box<str>>),
    /// Такого нет; вот какие стоят.
    Absent(Vec<Box<str>>),
}

/// Итог просьбы о поставленных таймерах.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimersReport {
    /// Сколько отменено; для остатка и списка: сколько поставлено.
    pub count: u32,
    /// Через сколько секунд сработает ближайший из оставшихся; `None`: ничего не стоит.
    pub next_in_secs: Option<u32>,
    /// Таймера для отмены нет, а напоминаний стоит столько: их «отмени таймер» не снимает.
    pub reminders: u32,
    /// Строки листа по порядку сроков. Для отмены пусто: показывать нечего.
    pub coming: Vec<Coming>,
}

/// Одно назначенное дело, как его можно показать на экране. Текста здесь нет нарочно: экран
/// бывает виден другим.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Coming {
    /// Что это.
    pub kind: ComingKind,
    /// Когда; `None`: ждём события, срока нет.
    pub due: Option<Due>,
}

/// Вид назначенного дела.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComingKind {
    /// Таймер.
    Timer,
    /// Напоминание.
    Reminder,
    /// Дело, назначенное на время.
    Deed,
    /// Конец скачивания.
    Download,
    /// Конец установки.
    Install,
    /// Закрытие программы.
    Closing,
    /// Запуск программы.
    Opening,
    /// Выключение компьютера.
    Shutdown,
    /// Перезагрузка.
    Restart,
}

/// Срок: и остаток, и местное время, чтобы выбрать, что понятнее.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Due {
    /// Через сколько секунд.
    pub in_secs: u32,
    /// Минута суток по местному времени.
    pub minute: u16,
    /// Через сколько дней по календарю: 0 сегодня, 1 завтра.
    pub ahead: u32,
    /// День срабатывания.
    pub date: alfred_domain::Day,
}

/// На когда поставлено напоминание «в такое-то время».
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reminded {
    /// Минута суток по местному времени.
    pub minute: u16,
    /// Это уже не сегодня, а завтра.
    pub tomorrow: bool,
    /// Названный день, чтобы назвать его в ответе.
    pub named: Option<NamedDay>,
}

/// День, на который просил поставить хозяин.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NamedDay {
    /// Первый раз.
    pub date: alfred_domain::Day,
    /// Через сколько дней это будет.
    pub ahead: i64,
    /// Год уже другой.
    pub other_year: bool,
    /// По каким дням недели повторяется (маска как у `RemindDay::Every`); 0 - один раз.
    pub every: u8,
}
