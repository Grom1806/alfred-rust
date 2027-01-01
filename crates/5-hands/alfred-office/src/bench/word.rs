//! Проверка правки документа на настоящем Word: выдуманный документ из записи, карта, дело,
//! сверка, «верни как было» и сверка, что вернулось всё. Общий ход и защита в [`super`].
//!
//! Итог читается не тем кодом, который правил: текст целиком, вид прямо у абзацев, а «как было»
//! сверяется по разметке документа, которую отдаёт сама программа.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::time::Instant;

use serde::Deserialize;
use serde_json::Value;

use super::{LATE, Own, first_difference, shown, val};
use crate::com::{Com, ComError, Val};
use crate::drive::word_markup::{Piece, pieces};
use crate::drive::{Options, Res, Session, run_job};
use crate::ops::{App, parse_reply};
use crate::{
    RestoreError, answer_text, document_map, plain_answer, restore_document, take_fresh_document,
};

const NORMAL: i32 = -1;
/// Стили, которые умеет менять дело: обычный, три заголовка, название.
const STYLES: [i32; 5] = [NORMAL, -2, -3, -4, -63];

/// Свойства по полному имени: `Font.Bold`, `ParagraphFormat.Alignment`.
type Look = BTreeMap<String, Value>;

/// Одна запись файла проверки.
// Независимые условия записи, не состояния.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    /// Что проверяется.
    pub(super) name: String,
    /// Документ по порядку.
    doc: Vec<Item>,
    /// Сколько раз повторить `doc`: длинный документ.
    #[serde(default = "once")]
    times: usize,
    /// Включить запись исправлений.
    #[serde(default)]
    track: bool,
    /// Ответ мозга, как он его пишет: операции или ответ на вопрос.
    reply: Value,
    #[serde(default)]
    may_delete: bool,
    /// Хозяин прямо просил менять стили и страницу.
    #[serde(default)]
    change_owner: bool,
    /// После дела документ меняет хозяин: «верни» обязано отказаться.
    #[serde(default)]
    owner_after: bool,
    #[serde(default)]
    pub(super) skip: Option<String>,
    #[serde(default)]
    expect: Expect,
}

const fn once() -> usize {
    1
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
enum Item {
    Plain(String),
    Table(Table),
    Dressed(Dressed),
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Table {
    table: Vec<Vec<String>>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Dressed {
    text: String,
    /// Встроенный стиль по номеру программы: имя зависит от её языка.
    #[serde(default)]
    style: Option<i32>,
    #[serde(default)]
    look: Look,
    /// Вид отдельных слов.
    #[serde(default)]
    parts: BTreeMap<String, Look>,
    /// Поле в конце абзаца, например `PAGE`.
    #[serde(default)]
    field: Option<String>,
}

/// Что должно получиться. Номера абзацев с единицы, уже после дела.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct Expect {
    /// Весь текст по абзацам; конец строки таблицы — пустой абзац.
    texts: Option<Vec<String>>,
    /// Абзацы выборочно: для длинного документа.
    texts_at: BTreeMap<usize, String>,
    /// Сколько всего абзацев.
    count: Option<usize>,
    looks: BTreeMap<usize, Look>,
    /// Вид слов: абзац, слово, свойства.
    parts: Vec<Part>,
    /// Встроенные стили.
    styles: BTreeMap<usize, i32>,
    /// Знак списка: «1.».
    lists: BTreeMap<usize, String>,
    /// Что должно быть в карте для мозга.
    map: Vec<String>,
    /// Какая операция (с нуля) и с каким словом должна быть отвергнута.
    refused: BTreeMap<usize, String>,
    /// Готовый ответ на вопрос.
    answer: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Part {
    n: usize,
    text: String,
    look: Look,
}

/// Свойство `Font.Bold` куска.
fn read<C: Com>(s: &Session<'_, C>, range: &C::Obj, path: &str) -> Res<Val<C::Obj>> {
    let (of, name) = path
        .split_once('.')
        .ok_or_else(|| ComError::Failed(format!("свойство без части: {path}")))?;
    s.call(&s.obj(range, of, &[])?, name, &[])
}

fn dress<C: Com>(s: &Session<'_, C>, range: &C::Obj, look: &Look) -> Res<()> {
    for (path, value) in look {
        let (of, name) = path.split_once('.').unwrap_or((path, ""));
        s.set(range, &[of], name, val(value))?;
    }
    Ok(())
}

/// Чем вид куска отличается от нужного.
fn undressed<C: Com>(
    s: &Session<'_, C>,
    range: &C::Obj,
    look: &Look,
    place: &str,
) -> Res<Vec<String>> {
    let mut wrong = Vec::new();
    for (path, wanted) in look {
        let got = read(s, range, path)?;
        let number = match got {
            Val::Int(n) => Some(f64::from(n)),
            Val::Num(n) => Some(n),
            Val::Bool(b) => Some(if b { -1.0 } else { 0.0 }),
            _ => None,
        };
        let same = match (wanted.as_f64(), number) {
            (Some(a), Some(b)) => (a - b).abs() < 0.1,
            _ => wanted.as_str().is_some_and(|a| a == shown(&got)),
        };
        if !same {
            wrong.push(format!(
                "{place}, {path}: ждали {wanted}, вышло {}",
                shown(&got)
            ));
        }
    }
    Ok(wrong)
}

/// Начало и конец куска в знаках документа.
fn edges<C: Com>(s: &Session<'_, C>, range: &C::Obj) -> Res<(i32, i32)> {
    #[allow(clippy::cast_possible_truncation)]
    let edge = |name| s.number(range, name).map(|n| n as i32);
    Ok((edge("Start")?, edge("End")?))
}

/// Слово внутри абзаца.
fn word<C: Com>(
    s: &Session<'_, C>,
    document: &C::Obj,
    range: &C::Obj,
    word: &str,
) -> Res<Option<C::Obj>> {
    let text = s.text(range, "Text")?;
    let Some(at) = text.find(word) else {
        return Ok(None);
    };
    let size = |part: &str| i32::try_from(part.encode_utf16().count()).unwrap_or(i32::MAX);
    let from = edges(s, range)?.0 + size(&text[..at]);
    s.obj(
        document,
        "Range",
        &[Val::Int(from), Val::Int(from + size(word))],
    )
    .map(Some)
}

fn paragraph<C: Com>(s: &Session<'_, C>, document: &C::Obj, n: usize) -> Res<C::Obj> {
    let one = s.item(document, "Paragraphs", i32::try_from(n).unwrap_or(i32::MAX))?;
    s.obj(&one, "Range", &[])
}

/// Написать документ записи в новый пустой.
fn prepare<C: Com>(s: &Session<'_, C>, document: &C::Obj, record: &Record) -> Res<()> {
    // Под таблицей программа сама держит пустой абзац: в него и пишется дальше.
    let mut ready = true;
    for item in (0..record.times).flat_map(|_| &record.doc) {
        if !ready {
            let content = s.obj(document, "Content", &[])?;
            s.call(&content, "InsertParagraphAfter", &[])?;
        }
        ready = false;
        let last = s.path(document, &["Paragraphs", "Last", "Range"])?;
        let style = match item {
            Item::Dressed(d) => d.style.unwrap_or(NORMAL),
            _ => NORMAL,
        };
        for of in ["Font", "ParagraphFormat"] {
            s.call(&s.obj(&last, of, &[])?, "Reset", &[])?;
        }
        s.put(&last, "Style", Val::Int(style))?;
        match item {
            Item::Plain(text) => {
                s.call(&last, "InsertBefore", &[Val::Str(text.clone())])?;
            }
            Item::Table(Table { table }) => {
                let tables = s.obj(document, "Tables", &[])?;
                let size = |n: usize| Val::Int(i32::try_from(n).unwrap_or(1));
                let columns = table.first().map_or(1, Vec::len);
                let made = [Val::Obj(last), size(table.len()), size(columns)];
                let made = s.obj(&tables, "Add", &made)?;
                for (r, row) in (1..).zip(table) {
                    for (c, text) in (1..).zip(row) {
                        let cell = s.obj(&made, "Cell", &[Val::Int(r), Val::Int(c)])?;
                        s.set(&cell, &["Range"], "Text", Val::Str(text.clone()))?;
                    }
                }
                ready = true;
            }
            Item::Dressed(d) => {
                s.call(&last, "InsertBefore", &[Val::Str(d.text.clone())])?;
                let last = s.path(document, &["Paragraphs", "Last", "Range"])?;
                dress(s, &last, &d.look)?;
                for (text, look) in &d.parts {
                    let part = word(s, document, &last, text)?
                        .ok_or_else(|| ComError::Failed("в записи нет такого слова".to_owned()))?;
                    dress(s, &part, look)?;
                }
                if let Some(code) = &d.field {
                    let end = edges(s, &last)?.1 - 1;
                    let end = s.obj(document, "Range", &[Val::Int(end), Val::Int(end)])?;
                    let fields = s.obj(document, "Fields", &[])?;
                    // wdFieldEmpty = -1: вид поля назван самим кодом.
                    let field = [
                        Val::Obj(end),
                        Val::Int(-1),
                        Val::Str(code.clone()),
                        Val::Bool(false),
                    ];
                    s.call(&fields, "Add", &field)?;
                }
            }
        }
    }
    if record.track {
        s.put(document, "TrackRevisions", Val::Bool(true))?;
    }
    Ok(())
}

/// Текст по абзацам, как его считает программа: ячейка и конец строки таблицы тоже абзацы.
fn texts<C: Com>(s: &Session<'_, C>, document: &C::Obj) -> Res<Vec<String>> {
    let text = s.text(&s.obj(document, "Content", &[])?, "Text")?;
    let text = text.strip_suffix('\r').unwrap_or(&text);
    Ok(text
        .split('\r')
        .map(|one| one.trim_start_matches('\u{7}').to_owned())
        .collect())
}

/// Всё, что «верни как было» обязано вернуть.
fn snapshot<C: Com>(s: &Session<'_, C>, document: &C::Obj) -> Res<Vec<Piece>> {
    let mut seen = pieces(&s.text(document, "WordOpenXML")?);
    let styles = s.obj(document, "Styles", &[])?;
    for id in STYLES {
        let font = s.obj(&s.obj(&styles, "Item", &[Val::Int(id)])?, "Font", &[])?;
        let mut look = format!("стиль {id}:");
        for name in ["Name", "Size", "Color"] {
            let _ = write!(look, " {}", shown(&s.call(&font, name, &[])?));
        }
        seen.push(Piece {
            look,
            text: String::new(),
        });
    }
    Ok(seen)
}

/// Абзацы, чей текст в документе один такой: их и можно узнать после дела.
fn unique(pieces: &[Piece]) -> BTreeMap<&str, &str> {
    let mut found = BTreeMap::new();
    let mut twice = BTreeSet::new();
    for piece in pieces.iter().filter(|p| !p.text.is_empty()) {
        // Без того, что стоит до абзаца: начало таблицы ему не принадлежит.
        let look = piece.look.find("<w:p>").map_or("", |at| &piece.look[at..]);
        if found.insert(piece.text.as_str(), look).is_some() {
            twice.insert(piece.text.as_str());
        }
    }
    found.retain(|text, _| !twice.contains(text));
    found
}

fn compare<C: Com>(s: &Session<'_, C>, document: &C::Obj, expect: &Expect) -> Res<Vec<String>> {
    let mut wrong = Vec::new();
    let got = texts(s, document)?;
    if let Some(wanted) = &expect.texts
        && *wanted != got
    {
        wrong.push(format!("текст: ждали {wanted:?}, вышло {got:?}"));
    }
    if let Some(wanted) = expect.count
        && wanted != got.len()
    {
        wrong.push(format!("абзацев: ждали {wanted}, вышло {}", got.len()));
    }
    for (n, wanted) in &expect.texts_at {
        let got = n.checked_sub(1).and_then(|i| got.get(i));
        if got != Some(wanted) {
            wrong.push(format!("абзац {n}: ждали {wanted:?}, вышло {got:?}"));
        }
    }
    for (n, look) in &expect.looks {
        let range = paragraph(s, document, *n)?;
        wrong.extend(undressed(s, &range, look, &format!("абзац {n}"))?);
    }
    for part in &expect.parts {
        let place = format!("«{}» в абзаце {}", part.text, part.n);
        let range = paragraph(s, document, part.n)?;
        match word(s, document, &range, &part.text)? {
            Some(range) => wrong.extend(undressed(s, &range, &part.look, &place)?),
            None => wrong.push(format!("{place}: нет")),
        }
    }
    let styles = s.obj(document, "Styles", &[])?;
    for (n, id) in &expect.styles {
        let name = |style: &C::Obj| s.text(style, "NameLocal");
        let wanted = name(&s.obj(&styles, "Item", &[Val::Int(*id)])?)?;
        let one = s.item(document, "Paragraphs", i32::try_from(*n).unwrap_or(0))?;
        let got = name(&s.obj(&one, "Style", &[])?)?;
        if got != wanted {
            wrong.push(format!("стиль абзаца {n}: ждали {wanted}, вышло {got}"));
        }
    }
    for (n, wanted) in &expect.lists {
        let list = s.obj(&paragraph(s, document, *n)?, "ListFormat", &[])?;
        let got = s.text(&list, "ListString")?;
        if got != *wanted {
            wrong.push(format!("номер абзаца {n}: ждали {wanted}, вышло {got}"));
        }
    }
    Ok(wrong)
}

/// Абзацы, которых дело не касалось, должны остаться точно такими же.
fn untouched<C: Com>(
    s: &Session<'_, C>,
    document: &C::Obj,
    expect: &Expect,
    (before, after): (&[Piece], &[Piece]),
) -> Res<Vec<String>> {
    let now = texts(s, document)?;
    let named: BTreeSet<String> = expect
        .looks
        .keys()
        .chain(expect.styles.keys())
        .chain(expect.lists.keys())
        .copied()
        .chain(expect.parts.iter().map(|p| p.n))
        .filter_map(|n| now.get(n.checked_sub(1)?))
        .map(|text| text.chars().filter(|c| !c.is_control()).collect())
        .collect();
    let after = unique(after);
    Ok(unique(before)
        .iter()
        // У поля текст в разметке и в программе разный: такой абзац не узнать.
        .filter(|(text, was)| !named.contains(**text) && !was.contains("<w:fld"))
        .filter_map(|(text, was)| {
            let now = after.get(text)?;
            (now != was).then(|| {
                let (was, now) = first_difference(was, now);
                format!("задет абзац «{text}»: было …{was}…, стало …{now}…")
            })
        })
        .take(3)
        .collect())
}

/// Сверить, что документ точно такой же.
fn same(before: &[Piece], after: &[Piece], when: &str) -> Option<String> {
    let at = (0..before.len().max(after.len())).find(|&i| before.get(i) != after.get(i))?;
    let look = |of: &[Piece]| of.get(at).map_or_else(String::new, |p| p.look.clone());
    let (was, now) = (look(before), look(after));
    let (was, now) = first_difference(&was, &now);
    Some(format!(
        "{when} не как было, абзац {}: было …{was}…, стало …{now}…",
        at + 1
    ))
}

/// Расхождения с записью и чем она отличилась: страницы и время шагов.
pub(super) fn work<C: Com>(
    own: &Own<'_, C>,
    document: &C::Obj,
    record: &Record,
) -> Res<(Vec<String>, String)> {
    let s = &Session { com: own };
    let gone = |note: String| Ok((vec![own.why().to_owned()], note));
    if !own.alone() {
        return gone(String::new());
    }
    prepare(s, document, record)?;
    // wdStatisticPages = 2. Без принтера страниц может не быть: это не ошибка.
    let pages = s.call(document, "ComputeStatistics", &[Val::Int(2)]);
    let mut note = pages.map_or_else(|_| "? стр.".to_owned(), |n| format!("{} стр.", shown(&n)));
    let mut timed = |what: &str, from: Instant| {
        let _ = write!(note, ", {what} {} мс", from.elapsed().as_millis());
    };
    let started = Instant::now();
    let before = snapshot(s, document)?;
    timed("разметка", started);
    let started = Instant::now();
    let map = document_map(s.com)?;
    timed("карта", started);
    let Some(map) = map else {
        return Ok((vec!["карты документа нет".to_owned()], note));
    };
    let mut wrong: Vec<String> = record
        .expect
        .map
        .iter()
        .filter(|wanted| !map.text.contains(*wanted))
        .map(|wanted| format!("в карте нет «{wanted}»: {}", map.text))
        .collect();
    let reply = record.reply.to_string();
    if let Some(text) = answer_text(&reply) {
        let got = plain_answer(&text);
        if got != record.expect.answer {
            wrong.push(format!(
                "ответ: ждали {:?}, вышло {got:?}",
                record.expect.answer
            ));
        }
        wrong.extend(same(&before, &snapshot(s, document)?, "после ответа"));
        return Ok((wrong, note));
    }
    let spec = match parse_reply(App::Word, &reply) {
        Ok(spec) => spec,
        Err(e) => return Ok((vec![format!("запись не разобрана: {e}")], note)),
    };
    // Что осталось от прошлой записи, за эту не считается.
    let _ = take_fresh_document();
    let options = Options {
        pause: std::time::Duration::ZERO,
        may_delete: record.may_delete,
        change_owner: record.change_owner,
        deck: Some(map.pin),
        ..Options::default()
    };
    let started = Instant::now();
    let stop = || own.expired() || !own.alone();
    let report = run_job(s.com, App::Word, &spec, options, &stop, &|| {})?;
    timed("дело", started);
    if !own.alone() {
        return gone(note);
    }
    if report.stopped {
        return Ok((vec![LATE.to_owned()], note));
    }
    let mut refused = record.expect.refused.clone();
    for (n, why) in &report.failed {
        if refused.get(n).is_some_and(|wanted| why.contains(wanted)) {
            refused.remove(n);
        } else {
            wrong.push(format!("операция {n}: {why}"));
        }
    }
    wrong.extend(
        refused
            .iter()
            .map(|(n, why)| format!("операция {n} не отвергнута: {why}")),
    );
    // Сверка сорвалась (абзаца нет) — причина в том, что уже найдено: не терять её.
    wrong.extend(compare(s, document, &record.expect).unwrap_or_else(|e| vec![e.to_string()]));
    let after = snapshot(s, document)?;
    let id = take_fresh_document();
    if report.done == 0 {
        wrong.extend(same(&before, &after, "после отказа"));
        if id.is_some() {
            wrong.push("предложено вернуть то, чего не делали".to_owned());
        }
        return Ok((wrong, note));
    }
    wrong.extend(untouched(s, document, &record.expect, (&before, &after))?);
    let Some(id) = id else {
        wrong.push("«верни как было» не обещано".to_owned());
        return Ok((wrong, note));
    };
    if record.owner_after {
        let first = paragraph(s, document, 1)?;
        s.call(&first, "InsertBefore", &[Val::Str("Я сам. ".to_owned())])?;
        let changed = snapshot(s, document)?;
        let undone = restore_document(s.com, id);
        if undone != Err(RestoreError::Changed) {
            wrong.push(format!("«верни» поверх правки хозяина: {undone:?}"));
        }
        wrong.extend(same(
            &changed,
            &snapshot(s, document)?,
            "после отказа вернуть",
        ));
        return Ok((wrong, note));
    }
    let started = Instant::now();
    if let Err(e) = restore_document(s.com, id) {
        wrong.push(format!("«верни»: {e}"));
    }
    timed("«верни»", started);
    if !own.alone() {
        return gone(note);
    }
    wrong.extend(same(&before, &snapshot(s, document)?, "после «верни»"));
    Ok((wrong, note))
}

#[cfg(test)]
impl Record {
    /// Поддельному Word по силам только абзацы: ни таблиц, ни полей, ни списков.
    pub(crate) fn plain(&self) -> bool {
        !self.track
            && !self.change_owner
            && self.expect.lists.is_empty()
            && self.doc.iter().all(|item| match item {
                Item::Plain(_) => true,
                Item::Table(_) => false,
                Item::Dressed(d) => d.parts.is_empty() && d.field.is_none(),
            })
    }

    pub(crate) fn valid(&self) -> bool {
        let reply = self.reply.to_string();
        answer_text(&reply).is_some() || parse_reply(App::Word, &reply).is_ok()
    }
}
