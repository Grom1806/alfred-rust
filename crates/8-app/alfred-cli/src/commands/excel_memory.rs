//! Память удачных дел Excel: приём ([`alfred_methods`]) из сверенного дела и повтор без мозга.
//! Значений ячеек в книге нет: только слова просьбы, заголовки и роли операций.

// Вне Windows листа нет: зовут только тесты.
#![cfg_attr(not(all(windows, feature = "brain")), allow(dead_code))]

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use alfred_methods::{Book, Column, Kind, Table};

/// Единственная таблица листа по его карте. Две таблицы, безымянный или обрезанный заголовок —
/// приёма не будет.
pub(crate) fn table(map: &str) -> Option<Table> {
    let mut lines = map.lines().skip_while(|l| !l.starts_with("TABLE "));
    let head = lines.next()?.strip_prefix("TABLE ")?.strip_suffix('.')?;
    let (corners, rest) = head.split_once(", header in row ")?;
    let (head, rows) = rest.split_once(", data rows ")?;
    let (_, to) = corners.split_once(':')?;
    let (first, last) = rows.split_once('-')?;
    let mut columns = Vec::new();
    for line in lines {
        if line.starts_with("TABLE ") {
            return None;
        }
        let Some((letters, rest)) = line.split_once(" \"") else {
            continue;
        };
        if letters.is_empty() || !letters.bytes().all(|b| b.is_ascii_uppercase()) {
            continue;
        }
        let (name, rest) = rest.split_once('"')?;
        if name.is_empty() || name.ends_with('…') {
            return None;
        }
        let kind = match rest.split([' ', ';']).nth(1)? {
            "number" => Kind::Number,
            "text" => Kind::Text,
            _ => Kind::Empty,
        };
        // Даты от чисел отличает только формат ячеек.
        let format = rest
            .split_once(" format \"")
            .and_then(|(_, f)| f.split_once('"'));
        let kind = format.map_or(kind, |(format, _)| kind.formatted(format));
        let index = letters
            .bytes()
            .fold(0, |n, b| n * 26 + u32::from(b - b'A') + 1);
        columns.push(Column {
            index,
            name: name.to_owned(),
            kind,
        });
    }
    let end: String = to.chars().skip_while(char::is_ascii_uppercase).collect();
    (!columns.is_empty()).then_some(())?;
    Some(Table {
        head: head.parse().ok()?,
        first: first.parse().ok()?,
        last: last.parse().ok()?,
        end: end.parse().ok()?,
        columns,
    })
}

/// Книга приёмов в файле.
pub(crate) struct Store {
    path: Option<PathBuf>,
    pub(crate) book: Book,
}

impl Store {
    /// Прочитать книгу из папки; нет файла — пустая. Испорченная не перезаписывается.
    pub(crate) fn open(dir: Option<&Path>) -> Self {
        let path = dir.map(|d| d.join("excel-methods.json"));
        let read = match path.as_ref().map(std::fs::read) {
            None => Some(Book::default()),
            Some(Ok(bytes)) => serde_json::from_slice(&bytes).ok(),
            Some(Err(e)) if e.kind() == std::io::ErrorKind::NotFound => Some(Book::default()),
            Some(Err(_)) => None,
        };
        // Не прочиталась — работаем с пустой, но файл не трогаем.
        match read {
            Some(book) => Self { path, book },
            None => Self {
                path: None,
                book: Book::default(),
            },
        }
    }

    /// Записать через соседний файл: оборванная запись не портит книгу.
    /// `false` — на диске её нет: после закрытия выученное пропадёт.
    pub(crate) fn save(&self) -> bool {
        let Some(path) = &self.path else { return false };
        let Ok(bytes) = serde_json::to_vec(&self.book) else {
            return false;
        };
        let draft = path.with_extension("tmp");
        path.parent().map(std::fs::create_dir_all).is_some()
            && std::fs::write(&draft, bytes).is_ok()
            && std::fs::rename(&draft, path).is_ok()
    }
}

/// Одно дело с таблицей: просьба, таблица до него и операции.
type Done = (String, Table, String);
/// Дела последнего задания, с самого начала: хозяин может поправить раньше, чем кончится сверка.
static LAST: Mutex<Vec<Done>> = Mutex::new(Vec::new());

/// Книга читается с диска заново под замком файла: учёба в другом процессе не затирается.
fn with<T>(work: impl FnOnce(&mut Store) -> T) -> T {
    static HERE: Mutex<()> = Mutex::new(());
    let _here = HERE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let dir = crate::setup::data::process_data_dir();
    let _file = dir.as_deref().and_then(lock);
    work(&mut Store::open(dir.as_deref()))
}

fn lock(dir: &Path) -> Option<std::fs::File> {
    std::fs::create_dir_all(dir).ok()?;
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("excel-methods.lock"))
        .ok()?;
    file.lock().ok()?;
    Some(file)
}

/// Чем было удачное дело: от этого зависит, что из него запоминать.
#[derive(Debug, Clone)]
pub(crate) enum After {
    /// Ответ мозга.
    Fresh,
    /// Повтор по приёму.
    Replayed,
}

/// Запомнить удачное дело. `false`: запоминать нечего.
pub(crate) fn teach(
    book: &mut Book,
    request: &str,
    table: &Table,
    reply: &str,
    after: &After,
) -> bool {
    match after {
        After::Fresh => book.learn(request, table, reply).is_ok(),
        After::Replayed => {
            book.worked(request, table);
            true
        }
    }
}

/// Удачное задание учёбы: слова, таблица, операции и чем они были.
pub(crate) type Proof = (String, Table, String, After);

/// Перенести в рабочую книгу доказанное на учёбе: каждая группа это задания одного вида.
/// То, что живая книга уже умеет, не трогается. Возвращает, сколько видов перенесено.
pub(crate) fn adopt(groups: &[Vec<Proof>]) -> usize {
    with(|s| {
        if s.path.is_none() {
            return 0;
        }
        let moved = transfer(&mut s.book, groups);
        // Не записалось, значит, после закрытия этого не будет.
        if s.save() { moved } else { 0 }
    })
}

fn transfer(book: &mut Book, groups: &[Vec<Proof>]) -> usize {
    let mut moved = 0;
    for group in groups {
        let Some((first, ..)) = group.first() else {
            continue;
        };
        if book.asks(first) {
            continue;
        }
        let before = book.clone();
        for (request, table, reply, _) in group {
            book.pardon(request, table, reply);
        }
        for (request, table, reply, after) in group {
            teach(book, request, table, reply, after);
        }
        if book.asks(first) {
            moved += 1;
        } else {
            // Урока не хватило: поправка хозяина остаётся в силе.
            *book = before;
        }
    }
    moved
}

/// Добрать в рабочую книгу доказанное из книги учёбы (`--import-learned ФАЙЛ`).
pub(crate) fn import(file: &Path) -> std::process::ExitCode {
    let said = match read_book(file) {
        Ok(other) => with(|s| {
            if s.path.is_none() {
                return Err("своя книга не читается, ничего не менял".to_owned());
            }
            let added = s.book.import(&other);
            if !s.save() {
                return Err("книга не записалась, ничего не добавлено".to_owned());
            }
            Ok(format!(
                "добавлено приёмов: {added}, всего теперь: {}",
                s.book.len()
            ))
        }),
        Err(why) => Err(why),
    };
    let done = said.is_ok();
    let _ = crate::setup::out::print_line(&said.unwrap_or_else(|why| why));
    if done {
        std::process::ExitCode::SUCCESS
    } else {
        std::process::ExitCode::FAILURE
    }
}

fn read_book(file: &Path) -> Result<Book, String> {
    const MOST: u64 = 2_000_000;
    let size = std::fs::metadata(file)
        .map_err(|_| "файл не открылся".to_owned())?
        .len();
    if size > MOST {
        return Err("файл слишком большой для книги приёмов".to_owned());
    }
    let bytes = std::fs::read(file).map_err(|_| "файл не прочитался".to_owned())?;
    serde_json::from_slice(&bytes).map_err(|_| "это не книга приёмов".to_owned())
}

/// Копия рабочей книги: дело из частей идёт долго, замок на это время не держится.
#[cfg(all(windows, feature = "brain"))]
pub(crate) fn snapshot() -> Book {
    with(|s| s.book.clone())
}

/// Есть ли приём на эту просьбу: тогда первый мозг не зовётся.
pub(crate) fn asks(request: &str) -> bool {
    with(|s| s.book.asks(request))
}

/// Операции для просьбы и листа без мозга; `true` — приём уже вышел на двух разных таблицах.
pub(crate) fn recall(request: &str, map: &str) -> Option<(String, bool)> {
    // Приём помнит только правку: файл рядом с ней он бы потерял.
    #[cfg(windows)]
    if alfred_office::speaks_of_saving(request) {
        return None;
    }
    let table = table(map)?;
    with(|s| {
        let ops = s.book.recall(request, &table)?;
        Some((ops, s.book.mastered(request, &table)))
    })
}

/// Дело сверено и сделано без поправок.
pub(crate) fn learn(request: &str, map: &str, reply: &str, after: &After) {
    let Some(table) = table(map) else { return };
    with(|s| {
        if s.book.needs_lesson(request) {
            return;
        }
        if teach(&mut s.book, request, &table, reply, after) {
            let _ = s.save();
        }
    });
}

/// Повтор не сошёлся: приём забыт.
pub(crate) fn failed(request: &str, map: &str) {
    let Some(table) = table(map) else { return };
    forget(request, &table);
}

/// Сколько раз хозяин возвращал: сверка, начатая до этого, уже ничего не учит.
static RETURNED: AtomicU64 = AtomicU64::new(0);

/// Ход кончился: следующее дело с таблицей будет уже новым.
static TURN_OVER: AtomicBool = AtomicBool::new(false);

/// Ход кончился или начался. Само прошлое дело помнится: о нём хозяин и может сказать «не так».
pub(crate) fn turn_over() {
    TURN_OVER.store(true, Ordering::Release);
}

/// Начинается `draw`. Первый в ходе забывает дело прошлого хода, остальные добавляются к нему.
pub(crate) fn begin() {
    if TURN_OVER.swap(false, Ordering::AcqRel) {
        LAST.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
    }
}

/// Сверить дело с просьбой вторым мозгом, не задерживая ответ хозяину, и только потом
/// запомнить как `after`. Уходят слова просьбы, шапка и операции.
#[cfg(all(windows, feature = "brain"))]
pub(crate) fn check_later(request: &str, map: &str, reply: &str, after: After) {
    let (request, map, reply) = (request.to_owned(), map.to_owned(), reply.to_owned());
    let returned = RETURNED.load(Ordering::Acquire);
    std::thread::spawn(move || {
        let columns = map.split("\nRows:").next().unwrap_or_default();
        let answer = ask_check(&request, columns, &reply);
        if RETURNED.load(Ordering::Acquire) != returned {
            return;
        }
        match (answer, &after) {
            (Some(true), _) => learn(&request, &map, &reply, &after),
            (Some(false), After::Replayed) => failed(&request, &map),
            _ => {}
        }
    });
}

#[cfg(all(windows, feature = "brain"))]
fn ask_check(request: &str, columns: &str, reply: &str) -> Option<bool> {
    const SYSTEM: &str = "You check a plan of spreadsheet operations against the owner's request. \
Reply with exactly yes only if the operations do precisely what the request asks: the same columns, \
direction, comparison and numbers, nothing extra and nothing missing. Otherwise reply no.";
    let user = format!("Request: {request}\nSheet columns:\n{columns}\nOperations:\n{reply}");
    let asked = std::time::Instant::now();
    let cancel = move || asked.elapsed() >= std::time::Duration::from_secs(45);
    let answer = crate::commands::draw::ask_brain_stream(SYSTEM, &user, &cancel, &mut |_| {})?;
    Some(answer.trim().to_lowercase().starts_with("yes"))
}

/// Хозяин вернул всё как было: приём, по которому делали, под сомнением.
pub(crate) fn distrust_last() {
    for (request, table, _) in take_last() {
        forget(&request, &table);
    }
}

/// Хозяин сказал, что сделано не так: приём без нового доказательства не идёт.
pub(crate) fn corrected_last() {
    let last = take_last();
    if last.is_empty() {
        return;
    }
    with(|s| {
        for (request, table, reply) in &last {
            s.book.corrected(request, table, reply);
        }
        let _ = s.save();
    });
}

/// Хозяин сказал «верно» о последнем деле. `false`: его слова приём не ждал.
pub(crate) fn approved_last() -> bool {
    let last = LAST
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    if last.is_empty() {
        return false;
    }
    with(|s| {
        let mut heard = false;
        for (request, table, reply) in &last {
            heard |= s.book.approved(request, table, reply);
        }
        heard && s.save()
    })
}

fn take_last() -> Vec<Done> {
    RETURNED.fetch_add(1, Ordering::AcqRel);
    std::mem::take(
        &mut *LAST
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
    )
}

/// Таблицу меняют эти операции: если хозяин скажет «не так», снимется этот приём.
pub(crate) fn doing(request: &str, map: &str, reply: &str) {
    let Some(table) = table(map) else { return };
    let mut last = LAST
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    // Второй ответ на ту же просьбу заменяет первый.
    last.retain(|(said, at, _)| said != request || *at != table);
    last.push((request.to_owned(), table, reply.to_owned()));
}

fn forget(request: &str, table: &Table) {
    with(|s| {
        if s.book.failed(request, table) > 0 {
            let _ = s.save();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAP: &str = "Sheet:\nTABLE A1:C11, header in row 1, data rows 2-10.\nColumns:\nA \"Товар\" \
                       text\nB \"Цена\" number format \"0.00\"; min 1\nC \"Кол\" empty\nRows:\n2: Стол | 45";

    #[test]
    fn a_book_that_did_not_reach_the_disk_is_not_called_saved() {
        let dir = std::env::temp_dir().join(format!("alfred-book-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("excel-methods.tmp")).unwrap();
        let store = Store::open(Some(&dir));
        assert!(!store.save());
        std::fs::remove_dir(dir.join("excel-methods.tmp")).unwrap();
        assert!(store.save());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_second_draw_in_one_turn_does_not_hide_the_first() {
        let said = || {
            LAST.lock()
                .unwrap()
                .iter()
                .map(|d| d.0.clone())
                .collect::<Vec<_>>()
        };
        turn_over();
        begin();
        doing("полная просьба", MAP, "{}");
        begin();
        assert_eq!(said(), ["полная просьба"]);
        // Конец хода его ещё помнит, следующее дело уже нет.
        turn_over();
        assert_eq!(said().len(), 1);
        begin();
        assert!(said().is_empty());
    }

    #[test]
    fn a_sheet_map_gives_the_table_and_a_second_table_spoils_it() {
        let found = table(MAP).unwrap();
        assert_eq!(
            (found.head, found.first, found.last, found.end),
            (1, 2, 10, 11)
        );
        let kinds: Vec<_> = found.columns.iter().map(|c| (c.index, c.kind)).collect();
        assert_eq!(
            kinds,
            [(1, Kind::Text), (2, Kind::Number), (3, Kind::Empty)]
        );
        let two = format!("{MAP}\nTABLE F1:G3, header in row 1, data rows 2-3.\nColumns:");
        assert!(table(&two).is_none());
        assert!(table(&MAP.replace("\"Цена\"", "\"\"")).is_none());
    }

    #[test]
    fn proven_lessons_move_over_but_never_over_living_ones() {
        let request = "Добавь столбец Сумма: Цена на Кол";
        let reply = r#"{"name":"x","ops":[{"op":"on_sheet"},{"op":"range","at":"D1","values":[["Сумма"]]},{"op":"fill","range":"D2:D10","formula":"=B2*C2"}]}"#;
        let found = table(&MAP.replace("\"Кол\" empty", "\"Кол\" number")).unwrap();
        let group = vec![(request.to_owned(), found, reply.to_owned(), After::Fresh)];
        let mut book = Book::default();
        assert_eq!(transfer(&mut book, std::slice::from_ref(&group)), 1);
        let living = book.clone();
        assert_eq!(transfer(&mut book, std::slice::from_ref(&group)), 0);
        assert_eq!(book, living);
        // Из файла берётся только доказанное на двух таблицах и только чего у себя нет.
        let mut own = Book::default();
        assert_eq!(own.import(&book), 0);
        let other = table(
            &MAP.replace("\"Кол\" empty", "\"Кол\" number")
                .replace("data rows 2-10", "data rows 2-7"),
        )
        .unwrap();
        book.worked(request, &other);
        assert_eq!(own.import(&book), 1);
        assert_eq!(own.import(&book), 0);
        // Поправка снимает и то, что ещё не выучено, и запись на диск это помнит.
        let mut fresh = Book::default();
        fresh.corrected(request, &group[0].1, &group[0].2);
        assert!(fresh.learn(request, &group[0].1, &group[0].2).is_err());
        let (_, first, ops, _) = &group[0];
        book.corrected(request, first, ops);
        let text = serde_json::to_string(&book).unwrap();
        let mut book: Book = serde_json::from_str(&text).unwrap();
        assert!(!book.asks(request) && book.recall(request, &other).is_none());
        // Ровно тот же приём сам не вернётся: сверка его уже один раз одобрила.
        assert!(book.learn(request, first, ops).is_err());
        book.worked(request, &other);
        assert!(!book.asks(request));
        // Слово хозяина и ещё одна таблица; урок тоже может.
        assert!(book.approved(request, first, ops) && !book.asks(request));
        book.worked(request, &other);
        assert!(book.asks(request));
        book.corrected(request, first, ops);
        assert!(!book.approved(request, first, ops));
        assert!(book.needs_lesson(request));
    }
}
