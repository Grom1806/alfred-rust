//! Занятая программа: короткая вторая попытка и то, что о ней сказать.
//!
//! Повторяется только вызов, который программа отвергла, не начав ([`ComError::Busy`]). Сорванный
//! посреди выполнения ([`ComError::Unclear`]) не повторяется: сделанное сделалось бы дважды.

use std::cell::Cell;
use std::time::Duration;

use crate::com::{Com, ComError, Val};
use crate::ops::App;

/// Вызов отвергнут фильтром сообщений программы (`RPC_E_CALL_REJECTED`,
/// `RPC_E_SERVERCALL_RETRYLATER`) или самим Excel: объектная модель закрыта, пока идёт ввод
/// (`VBA_E_IGNORE`).
const REJECTED: [u32; 3] = [0x8001_0001, 0x8001_010A, 0x800A_C472];
/// Связь оборвалась, вызов мог и выполниться: `RPC_E_SERVER_DIED`, `RPC_E_SERVERFAULT`,
/// `RPC_S_CALL_FAILED`.
const LOST: [u32; 3] = [0x8001_0007, 0x8001_0105, 0x8007_06BE];

const PAUSE: Duration = Duration::from_millis(100);
/// Открытый хозяином Excel ждут столько за всё дело: ввод в ячейку сам не кончится.
const BRIEF: Duration = Duration::from_secs(1);
/// Запускающуюся программу, Word и `PowerPoint` ждут столько на каждый вызов.
const LONG: Duration = Duration::from_secs(10);

/// Чем занята программа.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hold {
    /// Хозяин правит ячейку.
    Cell,
    /// Открыто окно с вопросом.
    Dialog,
    /// Точно не видно.
    Other,
}

impl Hold {
    /// Причина и что сделать, словами хозяину.
    #[must_use]
    pub const fn said(self) -> &'static str {
        match self {
            Self::Cell => "вы правите ячейку, закончите ввод",
            Self::Dialog => "в программе открыто окно с вопросом, ответьте на него",
            Self::Other => "закончите ввод или закройте в ней открытое окно",
        }
    }
}

/// Вызов, который что-то меняет или создаёт: дважды его делать нельзя.
fn changes(name: &str, args: usize) -> bool {
    const NAMES: [&str; 25] = [
        "ApplyListTemplate",
        "ApplyStyle",
        "AutoFit",
        "Clear",
        "ClearContents",
        "Close",
        "Delete",
        "Duplicate",
        "EndCustomRecord",
        "ExportAsFixedFormat",
        "Group",
        "MoveTo",
        "Open",
        "Quit",
        "Redo",
        "Reset",
        "SaveCopyAs",
        "SetSourceData",
        "ShowAllData",
        "Solid",
        "Sort",
        "StartCustomRecord",
        "TwoColorGradient",
        "Undo",
        "Unlist",
    ];
    NAMES.contains(&name)
        || (name.starts_with("Add") && name != "Address")
        || name.starts_with("Insert")
        // Без аргументов первое читает отбор, а второе только кладёт в буфер.
        || (matches!(name, "AutoFilter" | "Copy") && args > 0)
}

/// Чем кончился неудачный вызов `name`. `code` вернул сам вызов, `inside` это код исключения из
/// него: с ним метод уже выполнялся. `put`: запись свойства.
#[must_use]
pub fn verdict(name: &str, args: usize, put: bool, code: u32, inside: Option<u32>) -> ComError {
    let real = inside.unwrap_or(code);
    let text = format!("{name}: 0x{real:08X}");
    let writes = put || changes(name, args);
    if REJECTED.contains(&real) {
        // Чтение, сорванное на полпути, ничего не меняет: его можно повторить.
        if inside.is_none() || !writes {
            return ComError::Busy(Hold::Other);
        }
        return ComError::Unclear(text);
    }
    if writes && LOST.contains(&real) {
        return ComError::Unclear(text);
    }
    ComError::Failed(text)
}

/// Что случилось с последнего [`Patience::step`]: для ответа, начато ли дело и чем прервано.
#[derive(Debug)]
pub struct Patience {
    left: Cell<Duration>,
    /// Терпение одно на всё дело, а не на каждый вызов.
    brief: Cell<bool>,
    hold: Cell<Option<Hold>>,
    unclear: Cell<bool>,
    wrote: Cell<bool>,
}

impl Patience {
    /// Начинается следующая операция. Терпение не прибавляется.
    pub fn step(&self) {
        self.hold.set(None);
        self.unclear.set(false);
        self.wrote.set(false);
    }

    /// Программа так и не освободилась.
    #[must_use]
    pub fn hold(&self) -> Option<Hold> {
        self.hold.get()
    }

    /// Дело шло в Excel, который открыл хозяин.
    #[must_use]
    pub fn brief(&self) -> bool {
        self.brief.get()
    }

    /// Вызов оборвался посреди записи.
    #[must_use]
    pub fn unclear(&self) -> bool {
        self.unclear.get()
    }

    /// В документе уже что-то записано.
    #[must_use]
    pub fn wrote(&self) -> bool {
        self.wrote.get()
    }
}

/// Объектная модель, которая терпит мимолётную занятость.
#[derive(Debug)]
pub struct Patient<C> {
    com: C,
    state: Patience,
}

impl<C: Com> Patient<C> {
    /// Обернуть прямую связь с программой.
    pub fn new(com: C) -> Self {
        Self {
            com,
            state: Patience {
                left: Cell::new(BRIEF),
                brief: Cell::new(false),
                hold: Cell::new(None),
                unclear: Cell::new(false),
                wrote: Cell::new(false),
            },
        }
    }

    /// Связь без терпения: посмотреть, что в ней осталось.
    #[cfg(test)]
    pub(crate) fn into_inner(self) -> C {
        self.com
    }

    fn again<R>(
        &self,
        writes: bool,
        once: impl Fn() -> Result<R, ComError>,
    ) -> Result<R, ComError> {
        let state = &self.state;
        if !state.brief.get() {
            state.left.set(LONG);
        }
        loop {
            match once() {
                Err(ComError::Busy(_)) if state.left.get() >= PAUSE => {
                    state.left.set(state.left.get().saturating_sub(PAUSE));
                    if !cfg!(test) {
                        std::thread::sleep(PAUSE);
                    }
                }
                Err(ComError::Busy(_)) => {
                    let hold = match state.hold.get() {
                        Some(hold) => hold,
                        None if state.brief.get() => self.com.hold(),
                        None => Hold::Other,
                    };
                    state.hold.set(Some(hold));
                    return Err(ComError::Busy(hold));
                }
                done => {
                    if matches!(done, Err(ComError::Unclear(_))) {
                        state.unclear.set(true);
                    }
                    if writes && done.is_ok() {
                        state.wrote.set(true);
                    }
                    return done;
                }
            }
        }
    }
}

impl<C: Com> Com for Patient<C> {
    type Obj = C::Obj;

    fn patience(&self) -> Option<&Patience> {
        Some(&self.state)
    }

    fn hold(&self) -> Hold {
        self.com.hold()
    }

    fn aside(&self, window: i32) {
        self.com.aside(window);
    }

    fn aside_titled(&self, class: &str, name: &str) {
        self.com.aside_titled(class, name);
    }

    fn attach(&self, prog_id: &str) -> Result<C::Obj, ComError> {
        self.state.brief.set(prog_id == App::Excel.prog_id());
        self.again(false, || self.com.attach(prog_id))
    }

    fn create(&self, prog_id: &str) -> Result<C::Obj, ComError> {
        // Только что запущенная занята своей загрузкой, а не хозяином.
        self.state.brief.set(false);
        self.com.create(prog_id)
    }

    fn call(
        &self,
        obj: &C::Obj,
        name: &str,
        args: &[Val<C::Obj>],
    ) -> Result<Val<C::Obj>, ComError> {
        self.again(changes(name, args.len()), || self.com.call(obj, name, args))
    }

    fn save_file_copy(&self, document: &C::Obj, path: &str) -> Result<(), ComError> {
        self.again(true, || self.com.save_file_copy(document, path))
    }

    fn put(
        &self,
        obj: &C::Obj,
        name: &str,
        args: &[Val<C::Obj>],
        value: Val<C::Obj>,
    ) -> Result<(), ComError> {
        // Настройки самой программы документ не меняют.
        let own = matches!(
            name,
            "Visible" | "UserControl" | "DisplayAlerts" | "EnableEvents" | "AutomationSecurity"
        );
        self.again(!own, || self.com.put(obj, name, args, value.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Повторить можно только то, что программа не начинала.
    #[test]
    fn only_a_call_refused_before_it_ran_may_be_repeated() {
        for code in REJECTED {
            assert_eq!(
                verdict("Insert", 0, false, code, None),
                ComError::Busy(Hold::Other)
            );
            let torn = verdict("Insert", 0, false, 0x8002_0009, Some(code));
            assert!(matches!(torn, ComError::Unclear(_)), "{torn:?}");
        }
        assert!(matches!(
            verdict("Value2", 0, true, 0x8001_0007, None),
            ComError::Unclear(_)
        ));
        assert!(matches!(
            verdict("Name", 0, true, 0x8002_0009, Some(0x800A_03EC)),
            ComError::Failed(_)
        ));
    }
}
