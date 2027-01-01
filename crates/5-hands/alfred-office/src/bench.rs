//! Проверка дел на настоящей программе без единого окна: таблица из файла кладётся в новую
//! книгу в памяти, операции выполняются тем же кодом, что у хозяина, итог сверяется, затем
//! «верни как было» и сверка, что стало точно как было. Книга не сохраняется.
//!
//! Здесь ход, защита и таблицы Excel; документы Word — в [`word`].
//!
//! Программу запускает и гасит тот, кто зовёт (см. `alfred_windows::office_bench`): здесь только
//! ход одной записи, общий для любой объектной модели (настоящей и поддельной).
//!
//! Перед каждым шагом проверяется, что в программе открыта ровно наша книга и окно не видно:
//! появилась чужая (хозяин открыл файл) — прогон кончается, и ничего не закрывается.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use serde::Deserialize;

use crate::com::{Com, ComError, Val};
use crate::drive::sheet_map::sheet_map;
use crate::drive::{Options, Res, Session, run_job};
use crate::ops::{App, parse_reply};
use crate::{answer_text, restore, sheet_answer, take_fresh};

pub mod lessons;
pub mod powerpoint;
pub mod word;

/// Файл проверки: все записи для одной программы.
#[derive(Debug, Clone)]
#[allow(missing_docs)]
pub enum Suite {
    Excel(Vec<Record>),
    Word(Vec<word::Record>),
    PowerPoint(Vec<powerpoint::Record>),
    /// Одно учебное задание Excel: ответ даётся по карте листа уже внутри прогона.
    Lesson(Box<lessons::Lesson>),
}

impl Suite {
    /// Чья проверка.
    #[must_use]
    pub const fn app(&self) -> App {
        match self {
            Self::Excel(_) | Self::Lesson(_) => App::Excel,
            Self::Word(_) => App::Word,
            Self::PowerPoint(_) => App::PowerPoint,
        }
    }

    /// Сколько записей.
    #[must_use]
    #[allow(clippy::len_without_is_empty)]
    pub const fn len(&self) -> usize {
        match self {
            Self::Excel(records) => records.len(),
            Self::Word(records) => records.len(),
            Self::PowerPoint(records) => records.len(),
            Self::Lesson(_) => 1,
        }
    }

    /// Трудное задание экзамена: мозг думает дольше и возвращается к сделанному.
    #[must_use]
    pub fn long(&self) -> bool {
        matches!(self, Self::Lesson(lesson) if lesson.again.is_some())
    }

    /// Запись `i` в своей программе (см. [`Own`]); нет такой — `None`. Если после неё
    /// [`Own::alone`] ложно, программу не закрывать и не гасить, а отдать хозяину.
    pub fn check<C: Com>(&self, own: &Own<'_, C>, i: usize) -> Option<Outcome> {
        Some(match self {
            Self::Lesson(lesson) => {
                if i > 0 {
                    return None;
                }
                let record = &lesson.record;
                one(own, &record.name, None, |book| {
                    work(own, book, record, Some(lesson))
                })
            }
            Self::Excel(records) => {
                let record = records.get(i)?;
                // Пустая запись без `on_sheet`: книгу создаёт само дело, заранее своей нет.
                if record.rows.is_empty() && !record.reply.to_string().contains("\"on_sheet\"") {
                    return Some(new_table(own, record));
                }
                one(own, &record.name, record.skip.as_ref(), |book| {
                    work(own, book, record, None)
                })
            }
            Self::Word(records) => {
                let record = records.get(i)?;
                one(own, &record.name, record.skip.as_ref(), |document| {
                    word::work(own, document, record)
                })
            }
            Self::PowerPoint(records) => {
                let record = records.get(i)?;
                // Данные диаграммы программа пишет в Excel: при открытом хозяином не трогаем.
                // Спрашиваем перед самой записью: он мог открыть его посреди прогона.
                let busy = record.reply.to_string().contains("chart")
                    && own.excel.is_some_and(|open| open());
                let skip = busy
                    .then(|| "открыт Excel: диаграмму не проверяю".to_owned())
                    .or_else(|| record.skip.clone());
                one(own, &record.name, skip.as_ref(), |deck| {
                    powerpoint::work(own, deck, record)
                })
            }
        })
    }
}

/// Одна запись файла проверки Excel.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    /// Что проверяется.
    pub name: String,
    /// Ячейки с `A1`: текст, число или формула с «=».
    pub rows: Vec<Vec<serde_json::Value>>,
    /// Форматы диапазонов; ставятся до значений («@» держит «007» текстом).
    #[serde(default)]
    formats: BTreeMap<String, String>,
    /// Ответ мозга, как он его пишет: операции или ответ на вопрос.
    reply: serde_json::Value,
    /// Почему запись не выполняется: сделала бы то, чего скрытой проверке нельзя.
    #[serde(default)]
    skip: Option<String>,
    #[serde(default)]
    may_delete: bool,
    #[serde(default)]
    expect: Expect,
}

/// Что должно получиться. Адрес — `A1` или `Лист!A1`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct Expect {
    /// Строка сверяется с видимым текстом ячейки, число — с её значением.
    cells: BTreeMap<String, serde_json::Value>,
    /// Видимая заливка `#RRGGBB` (с учётом правил).
    fills: BTreeMap<String, String>,
    /// Формат ячейки.
    formats: BTreeMap<String, String>,
    /// Имена листов по порядку.
    sheets: Option<Vec<String>>,
    /// Диаграмм на всех листах.
    charts: Option<u32>,
    /// Закреплённых строк.
    frozen: Option<u32>,
    /// Строки, спрятанные отбором.
    hidden: Vec<u32>,
    /// Свойства `PageSetup`.
    page: BTreeMap<String, serde_json::Value>,
    /// Что должно быть в ответе на вопрос.
    answer: Option<String>,
    /// Что должно найтись где-нибудь на названном листе.
    contains: BTreeMap<String, Vec<serde_json::Value>>,
    /// Единственный ряд единственной диаграммы берёт значения отсюда (`$B$2:$B$10`).
    series: Option<String>,
    /// Залита ли ячейка красным (любым оттенком).
    painted: BTreeMap<String, bool>,
}

/// Чем кончилась запись.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    /// Имя записи.
    pub name: String,
    /// Расхождения «ждали — вышло»; пусто — верно.
    pub wrong: Vec<String>,
    /// Сколько заняла, мс.
    pub ms: u128,
    /// Подробности: страницы, время шагов.
    pub note: String,
    /// Не выполнялась: причина.
    pub skipped: Option<String>,
}

impl Outcome {
    /// Строка отчёта.
    #[must_use]
    pub fn line(&self) -> String {
        let note = if self.note.is_empty() {
            String::new()
        } else {
            format!(" ({})", self.note)
        };
        if let Some(why) = &self.skipped {
            format!("пропуск | {} | {why}", self.name)
        } else if self.wrong.is_empty() {
            format!("верно   | {} | {} мс{note}", self.name, self.ms)
        } else {
            format!(
                "НЕВЕРНО | {} | {} мс{note} | {}",
                self.name,
                self.ms,
                self.wrong.join("; ")
            )
        }
    }
}

/// Записи из файла `{"app":"word","records":[…]}` (ещё `powerpoint`); без `app` это Excel.
///
/// # Errors
/// Что не так в файле.
pub fn load(json: &str) -> Result<Suite, String> {
    #[derive(Deserialize)]
    struct File {
        #[serde(default)]
        app: Option<String>,
        records: Vec<serde_json::Value>,
    }
    fn all<T: serde::de::DeserializeOwned>(
        records: Vec<serde_json::Value>,
    ) -> Result<Vec<T>, String> {
        (1..)
            .zip(records)
            .map(|(i, r)| serde_json::from_value(r).map_err(|e| format!("запись {i}: {e}")))
            .collect()
    }
    let file: File = serde_json::from_str(json).map_err(|e| e.to_string())?;
    match file.app.as_deref() {
        None | Some("excel") => all(file.records).map(Suite::Excel),
        Some("word") => all(file.records).map(Suite::Word),
        Some("powerpoint") => all(file.records).map(Suite::PowerPoint),
        Some(_) => Err("проверяются только excel, word и powerpoint".to_owned()),
    }
}

/// Связь, у которой «открытая программа» — только наша, скрытая: к программе хозяина не
/// подключиться, окно не показать и не подвинуть.
pub struct Own<'a, C: Com> {
    com: &'a C,
    kind: App,
    app: C::Obj,
    /// Имя нашей книги, пока она открыта.
    book: RefCell<Option<String>>,
    /// Мягкий срок: после него новые операции и записи не начинаются.
    until: Cell<Instant>,
    /// Программа всё ещё только наша. Однажды ложь — навсегда; читает и сторож.
    clean: Arc<AtomicBool>,
    /// Почему перестала быть.
    why: Cell<&'static str>,
    /// Открыт ли сейчас у хозяина Excel.
    excel: Option<&'a dyn Fn() -> bool>,
    /// Куда класть копии построенных таблиц.
    copies: Option<PathBuf>,
}

impl<'a, C: Com> Own<'a, C> {
    /// `app` — только что запущенная своя программа вида `kind`; после `until` новое не начинается.
    pub fn new(com: &'a C, kind: App, app: C::Obj, until: Instant) -> Self {
        Self {
            com,
            kind,
            app,
            book: RefCell::new(None),
            until: Cell::new(until),
            clean: Arc::new(AtomicBool::new(true)),
            why: Cell::new(""),
            excel: None,
            copies: None,
        }
    }

    const fn collection(&self) -> &'static str {
        match self.kind {
            App::Word => "Documents",
            App::PowerPoint => "Presentations",
            App::Excel => "Workbooks",
        }
    }

    /// Как узнать, открыт ли Excel: тогда записи, которые пошли бы в него, пропускаются.
    pub fn watch_excel(&mut self, open: &'a dyn Fn() -> bool) {
        self.excel = Some(open);
    }

    /// Складывать копии построенных по пустой записи таблиц в эту папку: их смотрят глазами.
    pub fn keep_copies(&mut self, folder: PathBuf) {
        self.copies = Some(folder);
    }

    /// Книга, созданная самим прогоном, становится своей; закрытая своя забывается. Своей
    /// считается только единственная: всё сверх неё чужое.
    fn track(&self, made: &Val<C::Obj>) {
        if self.book.borrow().is_some() {
            return;
        }
        let Val::Obj(book) = made else {
            return;
        };
        let s = Session { com: self.com };
        let only = s.obj(&self.app, "Workbooks", &[]).and_then(|all| {
            if (s.number(&all, "Count")? - 1.0).abs() > 0.5 {
                return Ok(None);
            }
            let first = s.text(&s.obj(&all, "Item", &[Val::Int(1)])?, "Name")?;
            Ok((s.text(book, "Name")? == first).then_some(first))
        });
        if let Ok(Some(name)) = only {
            self.book.replace(Some(name));
        }
    }

    /// Флаг «только наша» для потока сторожа.
    #[must_use]
    pub fn clean_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.clean)
    }

    /// Вышел ли мягкий срок.
    #[must_use]
    pub fn expired(&self) -> bool {
        Instant::now() >= self.until.get()
    }

    /// Новый мягкий срок: следующему заданию в той же программе.
    pub fn renew(&self, until: Instant) {
        self.until.set(until);
    }

    /// Почему [`Self::alone`] ложно.
    #[must_use]
    pub fn why(&self) -> &'static str {
        self.why.get()
    }

    /// Программа всё ещё только наша: невидима, и открыта в ней ровно наша книга (или ни одной,
    /// пока своей нет). Однажды «нет» — навсегда.
    ///
    /// `PowerPoint` сам показывает стартовый экран и без презентации хозяина, поэтому у него
    /// чужое — это окно с презентацией или защищённый просмотр, а не сама видимость.
    pub fn alone(&self) -> bool {
        if !self.clean.load(Ordering::SeqCst) {
            return false;
        }
        let s = Session { com: self.com };
        let ours = self.book.borrow().clone();
        // `None`: только наша; иначе что именно чужое, без имён и содержимого.
        let foreign = || -> Res<Option<&'static str>> {
            if self.kind == App::PowerPoint {
                // Своя презентация без окна: любое окно с презентацией — хозяина.
                let windows = s.obj(&self.app, "Windows", &[])?;
                let protected = s
                    .obj(&self.app, "ProtectedViewWindows", &[])
                    .and_then(|w| s.number(&w, "Count"));
                if s.number(&windows, "Count")? > 0.5 {
                    return Ok(Some(FOREIGN_WINDOW));
                }
                if protected.is_ok_and(|n| n > 0.5) {
                    return Ok(Some(FOREIGN));
                }
            } else if matches!(
                s.call(&self.app, "Visible", &[])?,
                Val::Bool(true) | Val::Int(-1)
            ) {
                return Ok(Some(FOREIGN_WINDOW));
            }
            let books = s.obj(&self.app, self.collection(), &[])?;
            let open = s.number(&books, "Count")?;
            let only = match &ours {
                None => open < 0.5,
                Some(_) => (open - 1.0).abs() < 0.5,
            };
            if !only {
                return Ok(Some(FOREIGN_COUNT));
            }
            Ok(match &ours {
                Some(name) if s.text(&s.obj(&books, "Item", &[Val::Int(1)])?, "Name")? != *name => {
                    Some(FOREIGN)
                }
                _ => None,
            })
        };
        // Не ответила — не знаем: считаем чужой.
        let why = match foreign() {
            Ok(None) => return true,
            Ok(Some(why)) => why,
            Err(_) => SILENT,
        };
        self.why.set(why);
        self.clean.store(false, Ordering::SeqCst);
        false
    }

    fn only(&self, prog_id: &str) -> Result<C::Obj, ComError> {
        if prog_id == self.kind.prog_id() {
            Ok(self.app.clone())
        } else {
            Err(ComError::Failed("проверяется другая программа".to_owned()))
        }
    }
}

impl<C: Com> Com for Own<'_, C> {
    type Obj = C::Obj;

    fn attach(&self, prog_id: &str) -> Result<C::Obj, ComError> {
        self.only(prog_id)
    }

    fn create(&self, prog_id: &str) -> Result<C::Obj, ComError> {
        self.only(prog_id)
    }

    fn call(
        &self,
        obj: &C::Obj,
        name: &str,
        args: &[Val<C::Obj>],
    ) -> Result<Val<C::Obj>, ComError> {
        // Без окна активной презентации нет: это единственная своя.
        if self.kind == App::PowerPoint && name == "ActivePresentation" {
            let all = self.com.call(obj, "Presentations", &[])?;
            let Val::Obj(all) = all else {
                return Err(ComError::Failed("нет презентаций".to_owned()));
            };
            return self.com.call(&all, "Item", &[Val::Int(1)]);
        }
        if self.kind != App::Excel || !matches!(name, "Add" | "Close") {
            return self.com.call(obj, name, args);
        }
        // Имя спрашивается до закрытия: у закрытой книги его уже нет.
        let closing = name == "Close"
            && self.book.borrow().as_ref().is_some_and(
                |ours| matches!(self.com.call(obj, "Name", &[]), Ok(Val::Str(n)) if n == *ours),
            );
        let done = self.com.call(obj, name, args)?;
        if closing {
            self.book.replace(None);
        } else if name == "Add" {
            self.track(&done);
        }
        Ok(done)
    }

    fn put(
        &self,
        obj: &C::Obj,
        name: &str,
        args: &[Val<C::Obj>],
        value: Val<C::Obj>,
    ) -> Result<(), ComError> {
        // Работа у хозяина показывает окно; здесь окон не бывает.
        if matches!(name, "Visible" | "UserControl") {
            return Ok(());
        }
        self.com.put(obj, name, args, value)
    }
}

fn val<O>(value: &serde_json::Value) -> Val<O> {
    match value {
        serde_json::Value::String(s) => Val::Str(s.clone()),
        serde_json::Value::Number(n) => Val::Num(n.as_f64().unwrap_or_default()),
        serde_json::Value::Bool(b) => Val::Bool(*b),
        _ => Val::Empty,
    }
}

fn shown<O>(value: &Val<O>) -> String {
    match value {
        Val::Str(s) => s.clone(),
        Val::Num(n) => n.to_string(),
        Val::Int(n) => n.to_string(),
        Val::Bool(b) => b.to_string(),
        _ => String::new(),
    }
}

fn address(column: usize, row: usize) -> String {
    crate::ops::address(
        u32::try_from(column + 1).unwrap_or(1),
        u32::try_from(row + 1).unwrap_or(1),
    )
}

fn range<C: Com>(s: &Session<'_, C>, sheet: &C::Obj, at: &str) -> Res<C::Obj> {
    s.obj(sheet, "Range", &[Val::Str(at.to_owned())])
}

/// Лист по `Лист!A1` и адрес на нём; без имени — первый лист.
fn at<'a, C: Com>(s: &Session<'_, C>, book: &C::Obj, place: &'a str) -> Res<(C::Obj, &'a str)> {
    let sheets = s.obj(book, "Worksheets", &[])?;
    let (sheet, cell) = match place.rsplit_once('!') {
        Some((name, cell)) => (Val::Str(name.to_owned()), cell),
        None => (Val::Int(1), place),
    };
    Ok((s.obj(&sheets, "Item", &[sheet])?, cell))
}

/// Формулы всех рядов всех диаграмм книги.
fn series<C: Com>(s: &Session<'_, C>, book: &C::Obj) -> Res<Vec<String>> {
    let mut found = Vec::new();
    for sheet in sheets(s, book)? {
        #[allow(clippy::cast_possible_truncation)]
        let n = count(s, &sheet, "ChartObjects")? as i32;
        for i in 1..=n {
            let holder = s.obj(&sheet, "ChartObjects", &[Val::Int(i)])?;
            let chart = s.obj(&holder, "Chart", &[])?;
            #[allow(clippy::cast_possible_truncation)]
            let n = count(s, &chart, "SeriesCollection")? as i32;
            for k in 1..=n {
                let one = s.obj(&chart, "SeriesCollection", &[Val::Int(k)])?;
                found.push(s.text(&one, "Formula")?);
            }
        }
    }
    Ok(found)
}

/// Цвет Excel (младший байт — красный): это красный любой густоты?
fn reddish(color: f64) -> bool {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let [red, green, blue, _] = (color as u32).to_le_bytes();
    red >= 150
        && red.saturating_sub(green) >= 40
        && red.saturating_sub(blue) >= 40
        && green.abs_diff(blue) <= 40
}

fn count<C: Com>(s: &Session<'_, C>, obj: &C::Obj, collection: &str) -> Res<f64> {
    let all = s.obj(obj, collection, &[])?;
    s.number(&all, "Count")
}

fn sheets<C: Com>(s: &Session<'_, C>, book: &C::Obj) -> Res<Vec<C::Obj>> {
    let all = s.obj(book, "Worksheets", &[])?;
    #[allow(clippy::cast_possible_truncation)]
    let n = s.number(&all, "Count")? as i32;
    (1..=n)
        .map(|i| s.obj(&all, "Item", &[Val::Int(i)]))
        .collect()
}

/// Всё, что «верни как было» обязано вернуть, строками «где = что».
fn snapshot<C: Com>(s: &Session<'_, C>, app: &C::Obj, book: &C::Obj) -> Res<Vec<String>> {
    let mut seen = Vec::new();
    for sheet in sheets(s, book)? {
        let name = s.text(&sheet, "Name")?;
        let used = s.obj(&sheet, "UsedRange", &[])?;
        let place = s.text(&used, "Address")?;
        seen.push(format!("{name}: занято {place}"));
        let right = count(s, &used, "Columns")?;
        let bottom = count(s, &used, "Rows")?;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let (right, bottom) = (right.min(20.0) as usize, bottom.min(60.0) as usize);
        for row in 0..bottom {
            for column in 0..right {
                let a = address(column, row);
                let cell = range(s, &sheet, &a)?;
                let font = s.obj(&cell, "Font", &[])?;
                let inside = s.obj(&cell, "Interior", &[])?;
                seen.push(format!(
                    "{name}!{a} = {} | {} | {} {} | {} {}",
                    shown(&s.call(&cell, "Formula", &[])?),
                    shown(&s.call(&cell, "NumberFormat", &[])?),
                    shown(&s.call(&font, "Bold", &[])?),
                    shown(&s.call(&inside, "Color", &[])?),
                    shown(&s.call(&cell, "HorizontalAlignment", &[])?),
                    shown(&s.call(&cell, "ColumnWidth", &[])?),
                ));
            }
        }
        for collection in ["ChartObjects", "Shapes"] {
            seen.push(format!(
                "{name}: {collection} {}",
                count(s, &sheet, collection)?
            ));
        }
        let cells = s.obj(&sheet, "Cells", &[])?;
        seen.push(format!(
            "{name}: правил {}, отбор {}",
            count(s, &cells, "FormatConditions")?,
            shown(&s.call(&sheet, "AutoFilterMode", &[])?)
        ));
        // Без принтера параметров страницы нет — ни до, ни после.
        if let Ok(setup) = s.obj(&sheet, "PageSetup", &[]) {
            for property in [
                "Orientation",
                "Zoom",
                "FitToPagesWide",
                "FitToPagesTall",
                "PrintTitleRows",
            ] {
                let value = s.call(&setup, property, &[]);
                let value = value.map_or_else(|_| "?".to_owned(), |v| shown(&v));
                seen.push(format!("{name}: {property} {value}"));
            }
        }
    }
    let window = s.obj(app, "ActiveWindow", &[])?;
    let grid = shown(&s.call(&window, "DisplayGridlines", &[])?);
    seen.push(format!("сетка {grid}"));
    Ok(seen)
}

fn prepare<C: Com>(s: &Session<'_, C>, book: &C::Obj, record: &Record) -> Res<()> {
    let (sheet, _) = at(s, book, "A1")?;
    // Имя листа не зависит от языка программы.
    s.put(&sheet, "Name", Val::Str("Данные".to_owned()))?;
    for (area, format) in &record.formats {
        let area = range(s, &sheet, area)?;
        s.put(&area, "NumberFormat", Val::Str(format.clone()))?;
    }
    for (row, line) in record.rows.iter().enumerate() {
        for (column, value) in line.iter().enumerate() {
            let cell = range(s, &sheet, &address(column, row))?;
            match value.as_str() {
                Some("") => {}
                Some(f) if f.starts_with('=') => s.put(&cell, "Formula", val(value))?,
                _ => s.put(&cell, "Value2", val(value))?,
            }
        }
    }
    // Узкий столбец показывает «###» вместо значения.
    let columns = range(s, &sheet, "A1:L1")?;
    s.put(&columns, "ColumnWidth", Val::Int(18))
}

fn compare<C: Com>(
    s: &Session<'_, C>,
    app: &C::Obj,
    book: &C::Obj,
    expect: &Expect,
) -> Res<Vec<String>> {
    let mut wrong = Vec::new();
    if let Some(wanted) = expect.frozen {
        let window = s.obj(app, "ActiveWindow", &[])?;
        let got = s.number(&window, "SplitRow")?;
        if (got - f64::from(wanted)).abs() > 0.5 {
            wrong.push(format!("закреплено строк: ждали {wanted}, вышло {got}"));
        }
    }
    for (place, wanted) in &expect.cells {
        let (sheet, cell) = at(s, book, place)?;
        let cell = range(s, &sheet, cell)?;
        let (same, got) = if let Some(n) = wanted.as_f64() {
            let got = s.call(&cell, "Value2", &[])?;
            let same = matches!(got, Val::Num(g) if (g - n).abs() < 1e-6)
                || matches!(got, Val::Int(g) if (f64::from(g) - n).abs() < 1e-6);
            (same, shown(&got))
        } else {
            let got = shown(&s.call(&cell, "Text", &[])?);
            (wanted.as_str() == Some(got.as_str()), got)
        };
        if !same {
            wrong.push(format!("{place}: ждали {wanted}, вышло «{got}»"));
        }
    }
    for (place, wanted) in &expect.formats {
        let (sheet, cell) = at(s, book, place)?;
        let got = s.text(&range(s, &sheet, cell)?, "NumberFormat")?;
        if got != *wanted {
            wrong.push(format!("формат {place}: ждали {wanted}, вышло {got}"));
        }
    }
    for (place, wanted) in &expect.fills {
        let (sheet, cell) = at(s, book, place)?;
        let cell = range(s, &sheet, cell)?;
        let inside = s.path(&cell, &["DisplayFormat", "Interior"])?;
        let got = s.number(&inside, "Color")?;
        if (got - f64::from(crate::drive::rgb(wanted))).abs() > 0.5 {
            wrong.push(format!("заливка {place}: ждали {wanted}, вышло {got}"));
        }
    }
    for (name, wanted) in &expect.contains {
        let sheets = s.obj(book, "Worksheets", &[])?;
        let Ok(sheet) = s.obj(&sheets, "Item", &[Val::Str(name.clone())]) else {
            wrong.push(format!("листа «{name}» нет"));
            continue;
        };
        let used = s.obj(&sheet, "UsedRange", &[])?;
        let found: Vec<String> = s
            .grid(&used, "Value2")?
            .iter()
            .flatten()
            .map(shown)
            .collect();
        for value in wanted {
            if !found.contains(&shown::<C::Obj>(&val(value))) {
                wrong.push(format!("на листе «{name}» нет {value}"));
            }
        }
    }
    for (place, wanted) in &expect.painted {
        let (sheet, cell) = at(s, book, place)?;
        let cell = range(s, &sheet, cell)?;
        let inside = s.path(&cell, &["DisplayFormat", "Interior"])?;
        // Без заливки Excel отвечает белым.
        let color = s.number(&inside, "Color")?;
        let painted = (color - 16_777_215.0).abs() > 0.5;
        if painted != *wanted || (*wanted && !reddish(color)) {
            let how = match (*wanted, painted) {
                (false, _) => "залита зря",
                (true, false) => "не залита",
                (true, true) => "залита не красным",
            };
            wrong.push(format!("ячейка {place} {how}"));
        }
    }
    if let Some(wanted) = &expect.sheets {
        let got = sheets(s, book)?
            .iter()
            .map(|sheet| s.text(sheet, "Name"))
            .collect::<Res<Vec<_>>>()?;
        if got != *wanted {
            wrong.push(format!("листы: ждали {wanted:?}, вышло {got:?}"));
        }
    }
    if let Some(wanted) = expect.charts {
        let mut got = 0.0;
        for sheet in sheets(s, book)? {
            got += count(s, &sheet, "ChartObjects")?;
        }
        if (got - f64::from(wanted)).abs() > 0.5 {
            wrong.push(format!("диаграмм: ждали {wanted}, вышло {got}"));
        }
    }
    if let Some(wanted) = &expect.series {
        let found = series(s, book)?;
        if !matches!(&found[..], [one] if one.contains(&format!("!{wanted},"))) {
            wrong.push(format!(
                "ряды диаграммы: ждали один по {wanted}, вышло {found:?}"
            ));
        }
    }
    let (first, _) = at(s, book, "A1")?;
    for row in &expect.hidden {
        let lines = s.obj(&first, "Rows", &[Val::Str(format!("{row}:{row}"))])?;
        if !matches!(s.call(&lines, "Hidden", &[])?, Val::Bool(true)) {
            wrong.push(format!("строка {row} не спрятана отбором"));
        }
    }
    if !expect.page.is_empty() {
        let setup = s.obj(&first, "PageSetup", &[])?;
        for (property, wanted) in &expect.page {
            let got = shown(&s.call(&setup, property, &[])?);
            let wanted = shown::<C::Obj>(&val(wanted));
            if got != wanted {
                wrong.push(format!("{property}: ждали {wanted}, вышло {got}"));
            }
        }
    }
    Ok(wrong)
}

/// Дело записи и сверка; расхождения строками.
fn work<C: Com>(
    own: &Own<'_, C>,
    book: &C::Obj,
    record: &Record,
    lesson: Option<&lessons::Lesson>,
) -> Res<(Vec<String>, String)> {
    let mut used = String::new();
    check(own, book, record, lesson, &mut used).map(|wrong| (wrong, used))
}

/// Дело записи и сверка; `used` — ответ решающего, если спрашивали его.
fn check<C: Com>(
    own: &Own<'_, C>,
    book: &C::Obj,
    record: &Record,
    lesson: Option<&lessons::Lesson>,
    used: &mut String,
) -> Res<Vec<String>> {
    let s = &Session { com: own };
    let gone = || Ok(vec![own.why().to_owned()]);
    if !own.alone() {
        return gone();
    }
    prepare(s, book, record)?;
    let map = sheet_map(s.com, false);
    let (seen, pin) = map.clone().unwrap_or_default();
    let reply = match lesson {
        None => record.reply.to_string(),
        Some(lesson) => {
            let Some(reply) = map.and_then(|map| (lesson.solve)(&map.0)) else {
                return Ok(vec!["ответа на задание нет".to_owned()]);
            };
            if !own.alone() {
                return gone();
            }
            used.clone_from(&reply);
            reply
        }
    };
    if let Some(text) = answer_text(&reply) {
        let got = sheet_answer(s.com, pin, &text);
        if lesson.is_some_and(|lesson| lesson.again.is_some()) {
            return Ok(vec![format!("вместо дела только слова: {got:?}")]);
        }
        let wanted = record.expect.answer.as_deref().unwrap_or_default();
        return Ok(match got {
            Some(got) if got.contains(wanted) => Vec::new(),
            got => vec![format!("ответ: ждали «{wanted}», вышло {got:?}")],
        });
    }
    let spec = match parse_reply(App::Excel, &reply) {
        Ok(spec) => spec,
        Err(e) => return Ok(vec![format!("запись не разобрана: {e}")]),
    };
    // Без `on_sheet` дело завело бы вторую книгу, а своя здесь одна.
    let on_sheet = |op: &crate::ops::Op| matches!(op, crate::ops::Op::OnSheet {});
    if lesson.is_some() && !spec.ops.iter().any(on_sheet) {
        return Ok(vec!["мозг начал новую книгу вместо этого листа".to_owned()]);
    }
    let before = snapshot(s, &own.app, book)?;
    // Что осталось от прошлой записи, за эту не считается.
    let _ = take_fresh();
    let options = Options {
        pause: std::time::Duration::ZERO,
        may_delete: record.may_delete,
        place: pin,
        ..Options::default()
    };
    let stop = || own.expired() || !own.alone();
    let began = Instant::now();
    let report = run_job(s.com, App::Excel, &spec, options, &stop, &|| {})?;
    if let Some(lesson) = lesson {
        let ms = u64::try_from(began.elapsed().as_millis()).unwrap_or(u64::MAX);
        lesson.spent.store(ms, Ordering::Relaxed);
    }
    if !own.alone() {
        return gone();
    }
    if report.stopped {
        return Ok(vec![LATE.to_owned()]);
    }
    let mut wrong: Vec<String> = report
        .failed
        .iter()
        .map(|(n, why)| format!("операция {n}: {why}"))
        .collect();
    let again = lesson.and_then(|lesson| lesson.again.as_ref());
    if let Some(again) = again {
        // Сорвутся круги, останется хотя бы первый ответ.
        let first = format!("{} первый ответ", record.name);
        wrong.extend(copy_out(own, s, book, &first));
        wrong.extend(rounds(own, again, &seen, &reply, wrong.len())?);
        // Пока мозг думал, хозяин мог открыть свой файл.
        if !own.alone() {
            return gone();
        }
    }
    wrong.extend(compare(s, &own.app, book, &record.expect)?);
    if record.rows.is_empty() || again.is_some() {
        wrong.extend(copy_out(own, s, book, &record.name));
    }
    let Some(id) = take_fresh() else {
        wrong.push("копия для «верни как было» не снята".to_owned());
        return Ok(wrong);
    };
    if let Err(e) = restore(s.com, id) {
        let why = crate::restore_trace().unwrap_or_default();
        wrong.push(format!("«верни»: {e} [{why}]"));
    }
    if !own.alone() {
        return gone();
    }
    let after = snapshot(s, &own.app, book)?;
    if after != before {
        let gone = before.iter().find(|line| !after.contains(line));
        let new = after.iter().find(|line| !before.contains(line));
        wrong.push(format!(
            "после «верни» не как было: было {gone:?}, стало {new:?}"
        ));
    }
    Ok(wrong)
}

/// Круги проверки трудного задания: мозг видит лист до и после и досылает исправления.
fn rounds<C: Com>(
    own: &Own<'_, C>,
    again: &lessons::Again,
    before: &str,
    first: &str,
    failed: usize,
) -> Res<Vec<String>> {
    let mut wrong = Vec::new();
    for number in 0..=FIXES {
        let Some(now) = crate::job_map(own, false) else {
            wrong.push("готовый лист не прочитан".to_owned());
            break;
        };
        if own.expired() {
            wrong.push(LATE.to_owned());
            break;
        }
        let seen = again(lessons::Round {
            before,
            first,
            now: &now,
            failed,
            number,
        });
        let ops = match seen {
            lessons::Seen::Fine => break,
            lessons::Seen::Fix(_) if number == FIXES => {
                wrong.push("исправлено дважды, а мозг всё ещё недоволен".to_owned());
                break;
            }
            lessons::Seen::Fix(ops) => ops,
            lessons::Seen::Unknown(why) => {
                wrong.push(format!("проверка {}: {why}", number + 1));
                break;
            }
        };
        if !own.alone() {
            break;
        }
        let spec = crate::ops::Spec {
            name: String::new(),
            ops,
        };
        let options = Options {
            pause: std::time::Duration::ZERO,
            resume: true,
            ..Options::default()
        };
        let stop = || own.expired() || !own.alone();
        let report = run_job(own, App::Excel, &spec, options, &stop, &|| {})?;
        wrong.extend(
            report
                .failed
                .iter()
                .map(|(n, why)| format!("исправление {}, операция {n}: {why}", number + 1)),
        );
        if report.stopped {
            wrong.push(LATE.to_owned());
            break;
        }
    }
    Ok(wrong)
}

/// Таблица по пустой записи: дело само создаёт книгу, сверка, копия для глаз, «верни».
fn build<C: Com>(own: &Own<'_, C>, record: &Record) -> Res<Vec<String>> {
    let s = &Session { com: own };
    let gone = || Ok(vec![own.why().to_owned()]);
    let spec = match parse_reply(App::Excel, &record.reply.to_string()) {
        Ok(spec) => spec,
        Err(e) => return Ok(vec![format!("запись не разобрана: {e}")]),
    };
    let _ = take_fresh();
    let options = Options {
        pause: std::time::Duration::ZERO,
        may_delete: record.may_delete,
        ..Options::default()
    };
    let stop = || own.expired() || !own.alone();
    let report = run_job(s.com, App::Excel, &spec, options, &stop, &|| {})?;
    if !own.alone() {
        return gone();
    }
    if report.stopped {
        return Ok(vec![LATE.to_owned()]);
    }
    let mut wrong: Vec<String> = report
        .failed
        .iter()
        .map(|(n, why)| format!("операция {n}: {why}"))
        .collect();
    if own.book.borrow().is_none() {
        wrong.push("новая книга не создана".to_owned());
        return Ok(wrong);
    }
    let books = s.obj(&own.app, "Workbooks", &[])?;
    let book = s.obj(&books, "Item", &[Val::Int(1)])?;
    wrong.extend(compare(s, &own.app, &book, &record.expect)?);
    wrong.extend(copy_out(own, s, &book, &record.name));
    let Some(id) = take_fresh() else {
        wrong.push("копия для «верни как было» не снята".to_owned());
        return Ok(wrong);
    };
    if let Err(e) = restore(s.com, id) {
        let why = crate::restore_trace().unwrap_or_default();
        wrong.push(format!("«верни»: {e} [{why}]"));
    }
    if !own.alone() {
        return gone();
    }
    if own.book.borrow().is_some() {
        wrong.push("после «верни» новая книга осталась".to_owned());
    }
    Ok(wrong)
}

/// Копия построенного в папку отчёта; `Some` — не вышло.
fn copy_out<C: Com>(
    own: &Own<'_, C>,
    s: &Session<'_, Own<'_, C>>,
    book: &C::Obj,
    name: &str,
) -> Option<String> {
    let folder = own.copies.as_ref()?;
    let file: String = name
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect();
    // `SaveCopyAs` пишет в формате самой книги, а он у программы бывает не xlsx.
    let extension = crate::drive::excel_backup::copy_extension(s, book);
    let path = folder.join(format!("{file}.{extension}"));
    let saved = std::fs::create_dir_all(folder)
        .map_err(|e| ComError::Failed(e.to_string()))
        .and_then(|()| s.save_copy(book, &path.to_string_lossy()));
    saved.err().map(|e| format!("копия не сохранена: {e}"))
}

/// Запись, для которой книгу заранее не открывают.
fn new_table<C: Com>(own: &Own<'_, C>, record: &Record) -> Outcome {
    let started = Instant::now();
    let mut outcome = Outcome {
        name: record.name.clone(),
        wrong: Vec::new(),
        ms: 0,
        note: String::new(),
        skipped: record.skip.clone(),
    };
    if outcome.skipped.is_some() {
        return outcome;
    }
    if !own.alone() {
        outcome.wrong.push(own.why().to_owned());
        return outcome;
    }
    outcome.wrong = build(own, record).unwrap_or_else(|e| vec![e.to_string()]);
    // Осталась своя книга (сбой посередине): закрыть без сохранения.
    let s = Session { com: own };
    if own.book.borrow().is_some() && own.alone() {
        let left = s
            .obj(&own.app, "Workbooks", &[])
            .and_then(|all| s.obj(&all, "Item", &[Val::Int(1)]));
        if let Ok(book) = left {
            let _ = s.com.call(&book, "Close", &[Val::Bool(false)]);
        }
    }
    crate::forget_keepsakes();
    outcome.ms = started.elapsed().as_millis();
    outcome
}

const FOREIGN: &str = "в скрытой программе появилось чужое: прогон прекращён";
const FOREIGN_WINDOW: &str = "у скрытой программы появилось окно с файлом: прогон прекращён";
const FOREIGN_COUNT: &str = "в скрытой программе не то число открытых файлов: прогон прекращён";
const SILENT: &str = "скрытая программа не ответила: прогон прекращён";
/// Столько раз мозг досылает исправления, как и в работе.
const FIXES: usize = 2;
const LATE: &str = "срок вышел";

/// Места, где строки расходятся, с окрестностью: целиком они в отчёт не влезут.
fn first_difference(was: &str, now: &str) -> (String, String) {
    let same = was.chars().zip(now.chars()).take_while(|(a, b)| a == b);
    let from = same.count().saturating_sub(40);
    let near = |text: &str| text.chars().skip(from).take(160).collect();
    (near(was), near(now))
}

/// Одна запись: новая книга или документ, дело и сверка, закрыть без сохранения.
fn one<C: Com>(
    own: &Own<'_, C>,
    name: &str,
    skip: Option<&String>,
    work: impl FnOnce(&C::Obj) -> Res<(Vec<String>, String)>,
) -> Outcome {
    let started = Instant::now();
    let mut outcome = Outcome {
        name: name.to_owned(),
        wrong: Vec::new(),
        ms: 0,
        note: String::new(),
        skipped: skip.cloned(),
    };
    if outcome.skipped.is_some() {
        return outcome;
    }
    if !own.alone() {
        outcome.wrong.push(own.why().to_owned());
        return outcome;
    }
    let s = Session { com: own };
    let done = s
        .obj(&own.app, own.collection(), &[])
        .and_then(|all| {
            // msoFalse = 0: презентация без окна.
            let windowless = [Val::Int(0)];
            let args: &[Val<C::Obj>] = match own.kind {
                App::PowerPoint => &windowless,
                _ => &[],
            };
            s.obj(&all, "Add", args)
        })
        .and_then(|book| {
            own.book.replace(Some(s.text(&book, "Name")?));
            let done = work(&book);
            // `PowerPoint` один на всех: открытое хозяином посреди прогона попало в наш
            // процесс. Свою невидимую презентацию закрываем по сохранённому объекту всегда.
            let ours = own.alone();
            if ours || own.kind == App::PowerPoint {
                // Не сохранять: у Word это wdDoNotSaveChanges.
                let unsaved: &[Val<C::Obj>] = match own.kind {
                    App::Word => &[Val::Int(0)],
                    // У `PowerPoint` закрытие не спрашивает и не сохраняет.
                    App::PowerPoint => &[],
                    App::Excel => &[Val::Bool(false)],
                };
                let closed = s.com.call(&book, "Close", unsaved);
                if ours {
                    closed?;
                }
                own.book.replace(None);
            }
            done
        });
    // Копии листов, отложенные при «верни», проверке не нужны.
    crate::forget_keepsakes();
    match done {
        Ok((wrong, note)) => (outcome.wrong, outcome.note) = (wrong, note),
        Err(e) => outcome.wrong = vec![e.to_string()],
    }
    outcome.ms = started.elapsed().as_millis();
    outcome
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::time::{Duration, Instant};

    use super::{Own, Session};
    use crate::com::{Com, ComError, Val};
    use crate::ops::App;

    /// Только список открытых книг по именам; третье поле — окна с презентациями.
    #[derive(Default)]
    struct Books(
        RefCell<Vec<String>>,
        std::cell::Cell<u32>,
        std::cell::Cell<i32>,
        bool,
    );

    impl Com for Books {
        type Obj = String;
        fn attach(&self, _: &str) -> Result<String, ComError> {
            Ok("app".to_owned())
        }
        fn create(&self, _: &str) -> Result<String, ComError> {
            Ok("app".to_owned())
        }
        fn call(
            &self,
            obj: &String,
            name: &str,
            _: &[Val<String>],
        ) -> Result<Val<String>, ComError> {
            Ok(match name {
                // Видна только программа слайдов: её стартовый экран сам по себе не чужой.
                "Visible" => Val::Bool(self.3),
                "Workbooks" | "Presentations" => Val::Obj("books".to_owned()),
                "Windows" => Val::Obj("windows".to_owned()),
                "Count" if obj == "windows" => Val::Int(self.2.get()),
                "Count" => Val::Int(i32::try_from(self.0.borrow().len()).unwrap_or(0)),
                "Item" => Val::Obj(self.0.borrow()[0].clone()),
                "Name" => Val::Str(obj.clone()),
                "Add" => {
                    self.1.set(self.1.get() + 1);
                    let book = format!("Книга{}", self.1.get());
                    self.0.borrow_mut().push(book.clone());
                    Val::Obj(book)
                }
                "Close" => {
                    self.0.borrow_mut().retain(|b| b != obj);
                    Val::Empty
                }
                _ => Val::Empty,
            })
        }
        fn put(
            &self,
            _: &String,
            _: &str,
            _: &[Val<String>],
            _: Val<String>,
        ) -> Result<(), ComError> {
            Ok(())
        }
    }

    #[test]
    fn a_book_made_by_the_run_is_ours_and_a_second_one_is_not() {
        let fake = Books::default();
        let until = Instant::now() + Duration::from_secs(60);
        let own = Own::new(&fake, App::Excel, "app".to_owned(), until);
        let s = Session { com: &own };
        let books = "books".to_owned();
        let first = s.obj(&books, "Add", &[]).unwrap();
        assert!(own.alone(), "{}", own.why());
        // Своя закрылась — следующая созданная снова своя.
        own.call(&first, "Close", &[]).unwrap();
        s.obj(&books, "Add", &[]).unwrap();
        assert!(own.alone());
        s.obj(&books, "Add", &[]).unwrap();
        assert!(!own.alone(), "две книги");
    }

    #[test]
    fn the_start_screen_of_powerpoint_is_not_foreign_but_a_window_is() {
        let fake = Books {
            3: true,
            ..Books::default()
        };
        let until = Instant::now() + Duration::from_secs(60);
        let own = Own::new(&fake, App::PowerPoint, "app".to_owned(), until);
        assert!(own.alone(), "{}", own.why());
        fake.2.set(1);
        assert!(!own.alone());
    }

    /// Файл проверки читается, и каждая операция в нём настоящая.
    #[test]
    fn the_shipped_records_are_valid_replies() {
        let file = include_str!("../../../../checks/excel.json");
        let super::Suite::Excel(records) = super::load(file).unwrap() else {
            panic!("не Excel");
        };
        assert!(records.len() > 10);
        for record in &records {
            let reply = record.reply.to_string();
            if record.skip.is_none() && crate::answer_text(&reply).is_none() {
                let spec = crate::ops::parse_reply(crate::ops::App::Excel, &reply);
                assert!(spec.is_ok(), "{}: {spec:?}", record.name);
            }
        }
    }
}
