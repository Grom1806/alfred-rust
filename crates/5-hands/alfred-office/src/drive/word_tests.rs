//! Правка открытого документа на поддельном Word: абзацы с видом, таблица, один шаг отмены.

use std::cell::RefCell;
use std::collections::BTreeMap;

use super::word_map::document_map;
use super::word_undo::{restore_document, take_fresh_document};
use super::*;

#[derive(Debug, Clone, Default, PartialEq)]
struct Par {
    text: String,
    cell: bool,
    /// В абзаце поле: место в документе длиннее текста.
    field: bool,
    style: i32,
    look: BTreeMap<String, f64>,
}

#[derive(Debug, Clone, PartialEq)]
enum O {
    App,
    Documents,
    Doc,
    Paragraphs(i32, i32),
    Par(usize),
    Range(i32, i32),
    /// Шрифт или формат абзаца куска.
    Look(i32, i32),
    Style(usize),
    Tables,
    Table,
    Lines(i32),
    Record,
    Selection,
    Styles,
    /// Встроенный стиль по номеру.
    Named(i32),
}

#[derive(Default)]
struct Word {
    pars: RefCell<Vec<Par>>,
    /// Первый абзац таблицы, строк, столбцов.
    table: Option<(usize, i32, i32)>,
    /// Шаги отмены и возврата отмены, как у программы: общие у дела и хозяина.
    past: RefCell<Vec<Vec<Par>>>,
    future: RefCell<Vec<Vec<Par>>>,
    /// Куски, оформленные не целым абзацем.
    parts: RefCell<Vec<(String, String)>>,
    /// Картинок в документе: с ними вид читается вопросами, а не разметкой.
    pictures: i32,
    /// Документов не открыто.
    empty: std::cell::Cell<bool>,
}

fn style_name(style: i32) -> &'static str {
    match style {
        -2 => "Заголовок 1",
        _ => "Обычный",
    }
}

fn at(i: usize) -> i32 {
    i32::try_from(i).unwrap()
}

impl Word {
    fn new(texts: &[&str]) -> Self {
        let pars = texts.iter().map(|t| Par {
            text: (*t).to_owned(),
            style: -1,
            ..Par::default()
        });
        Self {
            pars: RefCell::new(pars.collect()),
            ..Self::default()
        }
    }

    /// Дальше меняет хозяин: его правка это свой шаг отмены.
    fn step(&self) {
        self.past.borrow_mut().push(self.pars.borrow().clone());
        self.future.borrow_mut().clear();
    }

    fn texts(&self) -> Vec<String> {
        self.pars.borrow().iter().map(|p| p.text.clone()).collect()
    }

    /// Начало каждого абзаца и конец документа.
    fn starts(&self) -> Vec<i32> {
        let mut found = vec![0];
        for p in self.pars.borrow().iter() {
            let size = at(p.text.chars().count()) + 1 + if p.field { 9 } else { 0 };
            found.push(found[found.len() - 1] + size);
        }
        found
    }

    /// Абзацы, которых касается кусок.
    fn touched(&self, a: i32, b: i32) -> std::ops::Range<usize> {
        let starts = self.starts();
        let of = |x: i32| starts.iter().rposition(|&s| s <= x).unwrap();
        let last = self.pars.borrow().len() - 1;
        of(a).min(last)..of((b - 1).max(a)).min(last) + 1
    }

    fn read(&self, a: i32, b: i32) -> String {
        let starts = self.starts();
        let pars = self.pars.borrow();
        self.touched(a, b)
            .map(|i| {
                let whole = a <= starts[i] && b >= starts[i + 1];
                let skip = usize::try_from((a - starts[i]).max(0)).unwrap();
                let take = usize::try_from(b - starts[i].max(a)).unwrap();
                let end = match (whole, pars[i].cell) {
                    (false, _) => "",
                    (true, true) => "\r\u{7}",
                    (true, false) => "\r",
                };
                let text: String = pars[i].text.chars().skip(skip).take(take).collect();
                text + end
            })
            .collect()
    }
}

impl Com for Word {
    type Obj = O;

    fn attach(&self, _: &str) -> Result<O, ComError> {
        Ok(O::App)
    }

    fn create(&self, _: &str) -> Result<O, ComError> {
        Ok(O::App)
    }

    fn call(&self, obj: &O, name: &str, args: &[Val<O>]) -> Result<Val<O>, ComError> {
        let end = *self.starts().last().unwrap();
        let int = |i: usize| match args.get(i) {
            Some(Val::Int(n)) => *n,
            _ => 0,
        };
        Ok(match (obj, name) {
            (O::App, "Documents") => Val::Obj(O::Documents),
            (O::App, "ActiveDocument") | (O::Documents, "Item") => Val::Obj(O::Doc),
            (O::Documents, "Count") => Val::Int(i32::from(!self.empty.get())),
            (O::App, "UndoRecord") => Val::Obj(O::Record),
            (O::App, "Selection") => Val::Obj(O::Selection),
            (O::Record, "StartCustomRecord") => {
                self.step();
                Val::Empty
            }
            (O::Record, _) => {
                // Пустая запись шагом не становится.
                let same = self.past.borrow().last() == Some(&*self.pars.borrow());
                if same {
                    self.past.borrow_mut().pop();
                }
                Val::Empty
            }
            (O::Doc, "Undo" | "Redo") => {
                let (from, to) = if name == "Undo" {
                    (&self.past, &self.future)
                } else {
                    (&self.future, &self.past)
                };
                let back = from.borrow_mut().pop().unwrap();
                to.borrow_mut().push(self.pars.replace(back));
                Val::Bool(true)
            }
            (O::Doc, "FullName") => Val::Str("C:\\письмо.docx".to_owned()),
            (O::Doc, "Content") => Val::Obj(O::Range(0, end)),
            (O::Doc, "Paragraphs") => Val::Obj(O::Paragraphs(0, end)),
            (O::Doc, "Range") => Val::Obj(O::Range(int(0), int(1))),
            (O::Doc, "Tables") => Val::Obj(O::Tables),
            (O::Doc, "TrackRevisions") | (O::App, "Visible") => Val::Bool(false),
            (O::Tables, "Count") => Val::Int(i32::from(self.table.is_some())),
            (O::Tables, "Item") => Val::Obj(O::Table),
            (O::Table, "Range") => {
                let (first, rows, columns) = self.table.unwrap();
                let last = first + usize::try_from(rows * (columns + 1)).unwrap();
                Val::Obj(O::Range(self.starts()[first], self.starts()[last]))
            }
            (O::Table, "Rows") => Val::Obj(O::Lines(self.table.unwrap().1)),
            (O::Table, "Columns") => Val::Obj(O::Lines(self.table.unwrap().2)),
            (O::Lines(n), "Count") => Val::Int(*n),
            (O::Paragraphs(a, b), "Count") => Val::Int(at(self.touched(*a, *b).len())),
            (O::Paragraphs(..), "Item") => {
                let i = usize::try_from(int(0) - 1).unwrap();
                if i >= self.pars.borrow().len() {
                    return Err(ComError::Failed("нет такого абзаца".to_owned()));
                }
                Val::Obj(O::Par(i))
            }
            (O::Paragraphs(..), "Last") => Val::Obj(O::Par(self.pars.borrow().len() - 1)),
            (O::Par(i), "Range") => Val::Obj(O::Range(self.starts()[*i], self.starts()[*i + 1])),
            (O::Par(i), "Style") => Val::Obj(O::Style(*i)),
            (O::Par(i), "OutlineLevel") => match self.pars.borrow()[*i].style {
                level @ -4..=-2 => Val::Int(-1 - level),
                _ => Val::Int(10),
            },
            (O::Style(i), "NameLocal") => {
                Val::Str(style_name(self.pars.borrow()[*i].style).to_owned())
            }
            (O::Documents, "Add") => {
                self.empty.set(false);
                self.pars.replace(Self::new(&[""]).pars.take());
                Val::Obj(O::Doc)
            }
            (O::Doc, "Close") => {
                self.empty.set(true);
                Val::Empty
            }
            (O::Doc, "Name") => Val::Str("письмо.docx".to_owned()),
            (O::Doc, "Styles") => Val::Obj(O::Styles),
            (O::Doc, "InlineShapes" | "Shapes") => Val::Obj(O::Lines(self.pictures)),
            // У настоящего уже вопрос о нижнем колонтитуле заводит его в документе хозяина.
            (O::Doc, "Sections") => panic!("чтение создаёт колонтитулы"),
            (O::Doc, "WordOpenXML") => {
                let pars = self.pars.borrow();
                let one = |p: &Par| {
                    let look = format!("{} {:?}", p.style, p.look).replace('"', "'");
                    let look = format!("<w:s v=\"{look}\"/>");
                    format!("<w:p>{look}<w:r><w:t>{}</w:t></w:r></w:p>", p.text)
                };
                Val::Str(format!(
                    "<w:body>{}</w:body>",
                    pars.iter().map(one).collect::<String>()
                ))
            }
            (O::Styles, "Item") => Val::Obj(O::Named(int(0))),
            (O::Named(id), "NameLocal") => Val::Str(style_name(*id).to_owned()),
            (O::Named(id), "Font") => Val::Obj(O::Named(*id)),
            (O::Doc, "ComputeStatistics") | (O::Named(_), "Name" | "Size" | "Color") => Val::Int(1),
            (O::Range(a, _), "Start") => Val::Int(*a),
            (O::Range(_, b), "End") => Val::Int(*b),
            (O::Range(a, b), "Text") => Val::Str(self.read(*a, *b)),
            (O::Range(a, b), "Paragraphs") => Val::Obj(O::Paragraphs(*a, *b)),
            (O::Range(a, b), "FormattedText") => Val::Obj(O::Range(*a, *b)),
            (O::Look(..), "Name") => Val::Str("Calibri".to_owned()),
            (O::Range(a, b), "Font" | "ParagraphFormat") => Val::Obj(O::Look(*a, *b)),
            (O::Range(a, b), "InsertParagraphAfter") => {
                let i = self.touched(*a, *b).end - 1;
                // Как у настоящего: за знаком конца новый абзац берёт вид следующего.
                let behind = *b >= self.starts()[i + 1];
                let near = usize::from(behind && i + 1 < self.pars.borrow().len());
                let mut new = self.pars.borrow()[i + near].clone();
                new.text.clear();
                self.pars.borrow_mut().insert(i + 1, new);
                Val::Empty
            }
            (O::Range(a, b), "InsertParagraphBefore") => {
                let i = self.touched(*a, *b).start;
                let mut new = self.pars.borrow()[i].clone();
                new.text.clear();
                self.pars.borrow_mut().insert(i, new);
                Val::Empty
            }
            (O::Range(a, b), "InsertBefore") => {
                let i = self.touched(*a, *b).start;
                let Val::Str(text) = &args[0] else { panic!() };
                self.pars.borrow_mut()[i].text.insert_str(0, text);
                Val::Empty
            }
            (O::Range(a, b), "Delete") => {
                let span = self.touched(*a, *b);
                let mut pars = self.pars.borrow_mut();
                let last = span.end == pars.len();
                let end = pars[span.end - 1].clone();
                pars.drain(span);
                // Как у настоящего: последний знак остаётся, но уходит знак предыдущего абзаца, и
                // предыдущий берёт вид удалённого.
                match pars.last_mut().filter(|p| last && !p.cell) {
                    Some(near) => (near.style, near.look) = (end.style, end.look),
                    None if last => pars.push(Par {
                        text: String::new(),
                        ..end
                    }),
                    None => {}
                }
                Val::Empty
            }
            (O::Look(a, b), "Reset") => {
                for i in self.touched(*a, *b) {
                    self.pars.borrow_mut()[i].look.clear();
                }
                Val::Empty
            }
            (O::Look(a, b), name) => {
                let pars = self.pars.borrow();
                let mut all = self
                    .touched(*a, *b)
                    .map(|i| pars[i].look.get(name).copied().unwrap_or(0.0));
                let first = all.next().unwrap();
                let same = all.all(|v| v.to_bits() == first.to_bits());
                Val::Num(if same { first } else { 9_999_999.0 })
            }
            _ => return Err(ComError::Failed(format!("{obj:?}.{name}"))),
        })
    }

    fn put(&self, obj: &O, name: &str, _: &[Val<O>], value: Val<O>) -> Result<(), ComError> {
        match (obj, name, value) {
            (O::App, "Visible", _) => {}
            (O::Range(a, b), "Text", Val::Str(new)) => {
                let i = self.touched(*a, *b).start;
                let from = usize::try_from(a - self.starts()[i]).unwrap();
                let to = from + usize::try_from(b - a).unwrap();
                let text: Vec<char> = self.pars.borrow()[i].text.chars().collect();
                let text: String = text[..from]
                    .iter()
                    .copied()
                    .chain(new.chars())
                    .chain(text[to..].iter().copied())
                    .collect();
                self.pars.borrow_mut()[i].text = text;
            }
            (O::Range(a, b), "Style", Val::Int(id)) => {
                for i in self.touched(*a, *b) {
                    self.pars.borrow_mut()[i].style = id;
                }
            }
            (O::Range(a, b), "Style", Val::Str(name)) => {
                let id = if name == style_name(-2) { -2 } else { -1 };
                for i in self.touched(*a, *b) {
                    self.pars.borrow_mut()[i].style = id;
                }
            }
            (O::Range(a, _), "FormattedText", Val::Obj(O::Range(c, d))) => {
                let copy: Vec<Par> = self.pars.borrow()[self.touched(c, d)].to_vec();
                let i = self.touched(*a, *a).start;
                self.pars.borrow_mut().splice(i..i, copy);
            }
            (O::Look(a, b), name, value) => {
                let value = match value {
                    Val::Int(n) => f64::from(n),
                    Val::Num(n) => n,
                    _ => panic!("{name}"),
                };
                if !self.read(*a, *b).ends_with(['\r', '\u{7}']) {
                    let part = (self.read(*a, *b), name.to_owned());
                    self.parts.borrow_mut().push(part);
                }
                for i in self.touched(*a, *b) {
                    let look = &mut self.pars.borrow_mut()[i].look;
                    // То же, что у стиля, своим видом абзаца не считается.
                    if value == 0.0 {
                        look.remove(name);
                    } else {
                        look.insert(name.to_owned(), value);
                    }
                }
            }
            (obj, name, _) => return Err(ComError::Failed(format!("{obj:?}.{name}="))),
        }
        Ok(())
    }
}

fn run(word: &Word, ops: &str, may_delete: bool) -> Report {
    let map = document_map(word).unwrap().unwrap();
    go(word, map.pin, ops, may_delete)
}

fn go(word: &Word, pin: u64, ops: &str, may_delete: bool) -> Report {
    let spec = crate::parse_reply(App::Word, &format!(r#"{{"name":"т","ops":[{ops}]}}"#)).unwrap();
    let options = Options {
        pause: Duration::ZERO,
        deck: Some(pin),
        reread: true,
        may_delete,
        ..Options::default()
    };
    run_job(word, App::Word, &spec, options, &|| false, &|| {}).unwrap()
}

/// Из живого прогона: «шапку вправо, перепиши» дописывали весь текст второй раз внизу. Номера
/// все из карты, хотя абзацы по ходу дела сдвигаются.
#[test]
fn the_open_document_is_changed_in_place_by_map_numbers() {
    let _one = super::alone();
    let mut word = Word::new(&[
        "Директору Иванову",
        "Заявление",
        "Дайте отпуск. Отпуск нужен срочно.",
        "Лишнее",
        "имя",
        "отпуск",
        "",
        "Подпись",
    ]);
    for i in 4..7 {
        word.pars.get_mut()[i].cell = true;
    }
    word.pars.get_mut()[1].style = -2;
    word.table = Some((4, 1, 2));
    let map = document_map(&word).unwrap().unwrap();
    assert!(
        map.text.contains("2 [Заголовок 1] \"Заявление\""),
        "{}",
        map.text
    );
    assert!(
        map.text
            .contains("5-7 TABLE 1, 1 rows x 2 columns\n  5 \"имя\" | 6 \"отпуск\"")
    );
    let start = word.pars.borrow().clone();
    let report = go(
        &word,
        map.pin,
        r#"{"op":"edit_paragraph","n":1,"look":{"align":"right"}},
{"op":"insert_paragraphs","after":2,"texts":["Первый","Второй"]},
{"op":"edit_paragraph","n":3,"text":"Прошу дать отпуск. Отпуск нужен срочно."},
{"op":"edit_paragraph","n":3,"part":"срочно","look":{"bold":true}},
{"op":"delete_paragraphs","n":4},
{"op":"edit_paragraph","n":5,"text":"Имя"},
{"op":"replace_text","find":"отпуск","with":"отгул"},
{"op":"move_paragraphs","n":8,"after":1},
{"op":"paragraph","text":"Дата"}"#,
        true,
    );
    assert_eq!((report.failed.as_slice(), report.done), ([].as_slice(), 9));
    // Мозг получает перечитанное: новое и убранное, а не то, что собирался записать.
    let told = crate::changed(App::Word, Some(&map.text), &report.now.unwrap(), 2000);
    for line in [
        "right \"Директору Иванову\"",
        "\"Прошу дать отгул.",
        "\"Лишнее\"",
    ] {
        assert!(told.contains(line), "{line}: {told}");
    }
    assert!(!told.contains("\"Заявление\""), "{told}");
    assert_eq!(
        word.texts(),
        [
            "Директору Иванову",
            "Подпись",
            "Заявление",
            "Первый",
            "Второй",
            "Прошу дать отгул. Отгул нужен срочно.",
            "Имя",
            "отгул",
            "",
            "Дата",
            ""
        ]
    );
    {
        let pars = word.pars.borrow();
        // Вправо ушла только шапка, а текст после заголовка заголовком не стал.
        let right: Vec<_> = pars.iter().map(|p| p.look.get("Alignment")).collect();
        assert_eq!(right.iter().filter(|a| **a == Some(&2.0)).count(), 1);
        assert_eq!((pars[2].style, pars[3].style), (-2, -1));
    }
    assert_eq!(
        *word.parts.borrow(),
        [("срочно".to_owned(), "Bold".to_owned())]
    );
    // Всё дело возвращается одним шагом.
    restore_document(&word, take_fresh_document().unwrap()).unwrap();
    assert_eq!(*word.pars.borrow(), start);
}

/// Чего нельзя: тронутый хозяином абзац, абзац с полем, удаление без просьбы, возврат поверх
/// его правок. Отказ это отказ, а не «готово».
#[test]
fn what_the_owner_changed_or_did_not_ask_stays() {
    let _one = super::alone();
    // Возврат прошлого дела никто не забрал: отказ ниже не должен отдать его за свой.
    let other = Word::new(&["Раз"]);
    let edit = r#"{"op":"edit_paragraph","n":1,"text":"Один"}"#;
    assert_eq!(run(&other, edit, false).done, 1);
    let long = "а ".repeat(1000);
    let word = Word::new(&["Раз", "Два", "Три", &long]);
    let map = document_map(&word).unwrap().unwrap();
    word.pars.borrow_mut()[1].text = "Два хозяина".to_owned();
    word.pars.borrow_mut()[2].field = true;
    let ops = r#"{"op":"edit_paragraph","n":2,"text":"Нет"},
{"op":"edit_paragraph","n":3,"text":"Нет"},
{"op":"edit_paragraph","n":4,"text":"Нет"},
{"op":"delete_paragraphs","n":1},
{"op":"edit_paragraph","n":9,"look":{"bold":true}}"#;
    let before = word.texts();
    let report = go(&word, map.pin, ops, false);
    assert_eq!((report.done, report.failed.len()), (0, 5), "{report:?}");
    assert_eq!(word.texts(), before);
    assert_eq!(take_fresh_document(), None);

    let report = run(
        &word,
        r#"{"op":"edit_paragraph","n":1,"text":"Один"}"#,
        false,
    );
    assert_eq!(report.done, 1, "{report:?}");
    word.pars.borrow_mut()[0].text.push('!');
    let undone = restore_document(&word, take_fresh_document().unwrap());
    assert_eq!(undone, Err(crate::RestoreError::Changed));
    assert_eq!(word.texts()[0], "Один!");
}

/// Замечания ревизора: дело меняло только вид, хозяин потом сменил интервал, и «верни как было»
/// отменило его правку со словом «вернул». То же, когда правку хозяина отпечаток не различит.
#[test]
fn undo_never_takes_back_the_owners_own_change() {
    let _one = super::alone();
    let texts: Vec<String> = (0..150).map(|i| format!("Абзац {i}")).collect();
    let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
    let right = r#"{"op":"edit_paragraph","n":1,"look":{"align":"right"}}"#;
    // Оба способа читать вид: разметкой и, когда картинок много, вопросами.
    for pictures in [0, 9] {
        let mut word = Word::new(&texts);
        word.pictures = pictures;
        assert_eq!(run(&word, right, false).done, 1);
        let id = take_fresh_document().unwrap();
        // Интервал далеко за сотым абзацем.
        word.step();
        word.pars.borrow_mut()[140]
            .look
            .insert("LineSpacing".to_owned(), 18.0);
        let now = word.pars.borrow().clone();
        assert_eq!(
            restore_document(&word, id),
            Err(crate::RestoreError::Changed)
        );
        assert_eq!(*word.pars.borrow(), now);
    }

    // Последним шагом оказался чужой, хотя документ на вид тот же: отмена возвращается назад.
    let word = Word::new(&["Раз", "Два"]);
    run(&word, right, false);
    let id = take_fresh_document().unwrap();
    word.step();
    let now = word.pars.borrow().clone();
    assert_eq!(
        restore_document(&word, id),
        Err(crate::RestoreError::Failed)
    );
    assert_eq!(*word.pars.borrow(), now);
}

/// Стили и страница документа меняются только по просьбе, и с картой тоже; несделанное названо.
#[test]
fn a_map_does_not_open_styles_and_pages() {
    let _one = super::alone();
    let word = Word::new(&["Раз"]);
    let report = run(
        &word,
        r#"{"op":"styles","font":"Arial"},{"op":"page_numbers"},
{"op":"edit_paragraph","n":1,"look":{"bold":true}}"#,
        false,
    );
    assert_eq!((report.done, report.failed.len()), (1, 1), "{report:?}");
    assert!(report.failed[0].1.contains("не просили"));
}

/// Записи для настоящего Word (`alfred --office-check checks/word.json`) верны сами по себе:
/// каждая разбирается, а те, что по силам поддельному, сходятся вместе с «верни как было».
#[test]
fn the_shipped_records_hold_on_the_fake_word() {
    use crate::bench::{Own, Suite, load};
    let _one = super::alone();
    let suite = load(include_str!("../../../../../checks/word.json")).unwrap();
    let Suite::Word(records) = &suite else {
        panic!("не Word");
    };
    let word = Word::default();
    word.empty.set(true);
    let own = Own::new(
        &word,
        App::Word,
        O::App,
        std::time::Instant::now() + Duration::from_secs(60),
    );
    let mut done = 0;
    for (i, record) in records.iter().enumerate() {
        assert!(record.valid(), "{record:?}");
        if record.plain() {
            let outcome = suite.check(&own, i).unwrap();
            assert!(outcome.wrong.is_empty(), "{}", outcome.line());
            done += 1;
        }
    }
    assert!(done > 10 && own.alone(), "{done}");
}
