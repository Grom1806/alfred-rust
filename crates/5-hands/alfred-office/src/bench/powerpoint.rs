//! Проверка на настоящем `PowerPoint`: выдуманная презентация без окна из записи, карта, дело,
//! сверка с ожиданием, «верни как было» и сверка, что вернулось всё. Общий ход и защита в
//! [`super`].

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::Deserialize;
use serde_json::Value;

use super::{LATE, Own, shown};
use crate::com::{Com, ComError, Val};
use crate::drive::{Options, Res, Session, run_job};
use crate::ops::{App, parse_reply};
use crate::{RestoreError, deck_map, restore, take_fresh};

/// Одна запись файла проверки.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    /// Что проверяется.
    pub(super) name: String,
    /// Слайды выдуманной презентации по порядку.
    slides: Vec<Slide>,
    /// Ответ мозга, как он его пишет. `"@2.1"` — номер первой фигуры второго слайда.
    pub(super) reply: Value,
    #[serde(default)]
    may_delete: bool,
    /// Второму слайду дать свой образец: вставка из копии берёт оформление получателя.
    #[serde(default)]
    second_design: bool,
    /// После дела хозяин правит последний слайд: «верни» обязано его не убрать.
    #[serde(default)]
    owner_after: bool,
    #[serde(default)]
    pub(super) skip: Option<String>,
    #[serde(default)]
    expect: Expect,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct Slide {
    title: String,
    body: Vec<String>,
    table: Vec<Vec<String>>,
    notes: String,
}

/// Что должно получиться. Номера слайдов с единицы, уже после дела.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct Expect {
    /// Сколько слайдов.
    count: Option<usize>,
    /// Слова, которые должны быть на слайде.
    texts: BTreeMap<usize, Vec<String>>,
    /// Чего не должно остаться нигде.
    gone: Vec<String>,
    /// Вид фигуры `"2.1"`: `Size`, `Bold`, `Color.RGB` её текста.
    looks: BTreeMap<String, BTreeMap<String, f64>>,
    /// Диаграмм и таблиц всего.
    charts: Option<u32>,
    tables: Option<u32>,
    /// Какая операция (с нуля) и с каким словом должна быть отвергнута.
    refused: BTreeMap<usize, String>,
}

fn whole<C: Com>(s: &Session<'_, C>, obj: &C::Obj, name: &str) -> Res<i32> {
    #[allow(clippy::cast_possible_truncation)]
    s.number(obj, name).map(|n| n as i32)
}

fn items<C: Com>(s: &Session<'_, C>, obj: &C::Obj, collection: &str) -> Res<Vec<C::Obj>> {
    let all = s.obj(obj, collection, &[])?;
    (1..=whole(s, &all, "Count")?)
        .map(|i| s.obj(&all, "Item", &[Val::Int(i)]))
        .collect()
}

fn nth<C: Com>(s: &Session<'_, C>, obj: &C::Obj, collection: &str, n: usize) -> Res<C::Obj> {
    s.item(obj, collection, i32::try_from(n).unwrap_or(i32::MAX))
}

fn is<C: Com>(s: &Session<'_, C>, obj: &C::Obj, name: &str) -> bool {
    matches!(s.call(obj, name, &[]), Ok(Val::Int(-1) | Val::Bool(true)))
}

fn say<C: Com>(s: &Session<'_, C>, shape: &C::Obj, text: &str) -> Res<()> {
    s.set(
        shape,
        &["TextFrame", "TextRange"],
        "Text",
        Val::Str(text.to_owned()),
    )
}

/// Написать презентацию записи в новую пустую.
fn prepare<C: Com>(s: &Session<'_, C>, deck: &C::Obj, record: &Record) -> Res<()> {
    let slides = s.obj(deck, "Slides", &[])?;
    for (i, wanted) in (1..).zip(&record.slides) {
        // ppLayoutText = 2, ppLayoutTitleOnly = 11.
        let layout = if wanted.body.is_empty() { 11 } else { 2 };
        let slide = s.obj(&slides, "Add", &[Val::Int(i), Val::Int(layout)])?;
        let shapes = s.obj(&slide, "Shapes", &[])?;
        say(s, &s.obj(&shapes, "Item", &[Val::Int(1)])?, &wanted.title)?;
        if !wanted.body.is_empty() {
            let body = s.obj(&shapes, "Item", &[Val::Int(2)])?;
            say(s, &body, &wanted.body.join("\r"))?;
        }
        if !wanted.table.is_empty() {
            let size = |n: usize| Val::Int(i32::try_from(n).unwrap_or(1));
            let columns = wanted.table.first().map_or(1, Vec::len);
            let made = [size(wanted.table.len()), size(columns)];
            let table = s.obj(&s.obj(&shapes, "AddTable", &made)?, "Table", &[])?;
            for (r, row) in (1..).zip(&wanted.table) {
                for (c, text) in (1..).zip(row) {
                    let cell = s.obj(&table, "Cell", &[Val::Int(r), Val::Int(c)])?;
                    say(s, &s.obj(&cell, "Shape", &[])?, text)?;
                }
            }
        }
        if !wanted.notes.is_empty() {
            let page = s.path(&slide, &["NotesPage", "Shapes"])?;
            say(s, &s.item(&page, "Placeholders", 2)?, &wanted.notes)?;
        }
    }
    if record.second_design {
        let designs = s.obj(deck, "Designs", &[])?;
        let first = s.obj(&designs, "Item", &[Val::Int(1)])?;
        let second = s.obj(&designs, "Clone", &[Val::Obj(first)])?;
        let fill = s.path(&second, &["SlideMaster", "Background", "Fill"])?;
        s.call(&fill, "Solid", &[])?;
        // Тёмно-синий в `BGR`: чужой образец после вставки будет виден сразу.
        s.set(&fill, &["ForeColor"], "RGB", Val::Int(0x0060_3010))?;
        s.put(&nth(s, deck, "Slides", 2)?, "Design", Val::Obj(second))?;
    }
    Ok(())
}

/// `"@2.1"` в ответе — постоянный номер фигуры: его даёт программа.
fn aimed<C: Com>(s: &Session<'_, C>, deck: &C::Obj, value: &Value) -> Res<Value> {
    Ok(match value {
        Value::String(text) => match text.strip_prefix('@') {
            Some(place) => Value::from(whole(s, &shape(s, deck, place)?, "Id")?),
            None => value.clone(),
        },
        Value::Array(all) => Value::Array(
            all.iter()
                .map(|one| aimed(s, deck, one))
                .collect::<Res<_>>()?,
        ),
        Value::Object(all) => Value::Object(
            all.iter()
                .map(|(key, one)| Ok((key.clone(), aimed(s, deck, one)?)))
                .collect::<Res<_>>()?,
        ),
        _ => value.clone(),
    })
}

/// Фигура по `"слайд.фигура"`.
fn shape<C: Com>(s: &Session<'_, C>, deck: &C::Obj, place: &str) -> Res<C::Obj> {
    let (slide, shape) = place
        .split_once('.')
        .and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)))
        .ok_or_else(|| ComError::Failed(format!("в записи нет такого места: {place}")))?;
    nth(s, &nth(s, deck, "Slides", slide)?, "Shapes", shape)
}

fn text<C: Com>(s: &Session<'_, C>, shape: &C::Obj) -> String {
    s.path(shape, &["TextFrame", "TextRange"])
        .and_then(|range| s.text(&range, "Text"))
        .unwrap_or_default()
}

/// Всё написанное на слайде.
fn written<C: Com>(s: &Session<'_, C>, slide: &C::Obj) -> Res<String> {
    let mut out = String::new();
    for one in items(s, slide, "Shapes")? {
        if is(s, &one, "HasTable") {
            let table = s.obj(&one, "Table", &[])?;
            let rows = whole(s, &s.obj(&table, "Rows", &[])?, "Count")?;
            let columns = whole(s, &s.obj(&table, "Columns", &[])?, "Count")?;
            for r in 1..=rows {
                for c in 1..=columns {
                    let cell = s.obj(&table, "Cell", &[Val::Int(r), Val::Int(c)])?;
                    out.push_str(&text(s, &s.obj(&cell, "Shape", &[])?));
                    out.push('|');
                }
            }
        } else if is(s, &one, "HasTextFrame") {
            out.push_str(&text(s, &one));
            out.push('|');
        }
    }
    Ok(out)
}

fn read<C: Com>(s: &Session<'_, C>, obj: &C::Obj, path: &[&str], name: &str) -> String {
    s.path(obj, path)
        .and_then(|of| s.call(&of, name, &[]))
        .map_or_else(|_| "?".to_owned(), |v| shown(&v))
}

/// Всё, что «верни как было» обязано вернуть. Постоянные номера не в счёт: вернувшийся из копии
/// слайд получает новый.
fn snapshot<C: Com>(s: &Session<'_, C>, deck: &C::Obj) -> Res<Vec<String>> {
    let mut seen = Vec::new();
    for (n, slide) in (1..).zip(items(s, deck, "Slides")?) {
        seen.push(format!(
            "слайд {n}: образец {}, фон свой {} {}, анимаций {}, заметки {}",
            read(s, &slide, &["Design"], "Name"),
            read(s, &slide, &[], "FollowMasterBackground"),
            read(s, &slide, &["Background", "Fill", "ForeColor"], "RGB"),
            read(s, &slide, &["TimeLine", "MainSequence"], "Count"),
            s.path(&slide, &["NotesPage", "Shapes"])
                .and_then(|page| s.item(&page, "Placeholders", 2))
                .map_or_else(|_| String::new(), |one| text(s, &one)),
        ));
        for (i, one) in (1..).zip(items(s, &slide, "Shapes")?) {
            let mut line = format!("слайд {n}, фигура {i}:");
            for name in ["Type", "Left", "Top", "Width", "Height"] {
                let _ = write!(line, " {:.0}", s.number(&one, name)?);
            }
            if is(s, &one, "HasTextFrame") {
                let font = ["TextFrame", "TextRange", "Font"];
                let _ = write!(
                    line,
                    " «{}» {} {} {}",
                    text(s, &one),
                    read(s, &one, &font, "Size"),
                    read(s, &one, &font, "Bold"),
                    read(s, &one, &["TextFrame", "TextRange", "Font", "Color"], "RGB"),
                );
            }
            seen.push(line);
        }
        seen.push(format!("слайд {n}: тексты {}", written(s, &slide)?));
    }
    Ok(seen)
}

fn compare<C: Com>(s: &Session<'_, C>, deck: &C::Obj, expect: &Expect) -> Res<Vec<String>> {
    let mut wrong = Vec::new();
    let slides = items(s, deck, "Slides")?;
    if let Some(wanted) = expect.count
        && wanted != slides.len()
    {
        wrong.push(format!("слайдов: ждали {wanted}, вышло {}", slides.len()));
    }
    let texts = slides
        .iter()
        .map(|slide| written(s, slide))
        .collect::<Res<Vec<_>>>()?;
    for (n, words) in &expect.texts {
        let got = n.checked_sub(1).and_then(|i| texts.get(i));
        for word in words {
            if !got.is_some_and(|got| got.contains(word)) {
                wrong.push(format!("на слайде {n} нет «{word}»: {got:?}"));
            }
        }
    }
    for word in &expect.gone {
        if texts.iter().any(|one| one.contains(word)) {
            wrong.push(format!("осталось «{word}»"));
        }
    }
    for (place, look) in &expect.looks {
        let one = shape(s, deck, place)?;
        let font = s.path(&one, &["TextFrame", "TextRange", "Font"])?;
        for (path, wanted) in look {
            let got = match path.split_once('.') {
                Some((of, name)) => s.number(&s.obj(&font, of, &[])?, name)?,
                None => s.number(&font, path)?,
            };
            if (got - wanted).abs() > 0.5 {
                wrong.push(format!("{place} {path}: ждали {wanted}, вышло {got}"));
            }
        }
    }
    let (mut charts, mut tables) = (0, 0);
    for slide in &slides {
        for one in items(s, slide, "Shapes")? {
            charts += u32::from(is(s, &one, "HasChart"));
            tables += u32::from(is(s, &one, "HasTable"));
        }
    }
    for (what, wanted, got) in [
        ("диаграмм", expect.charts, charts),
        ("таблиц", expect.tables, tables),
    ] {
        if let Some(wanted) = wanted
            && wanted != got
        {
            wrong.push(format!("{what}: ждали {wanted}, вышло {got}"));
        }
    }
    Ok(wrong)
}

/// Копии, снятые за запись, должны быть настоящим `.pptx`: при форматах `OpenDocument` по умолчанию
/// под этим именем ложится другое, и вставить из него слайд нельзя.
fn copies_are_pptx(needed: bool) -> Option<String> {
    let copies = crate::drive::excel_backup::own_keepsakes("pptx");
    if needed && copies.is_empty() {
        return Some("копия презентации перед удалением не снята".to_owned());
    }
    copies
        .into_iter()
        .filter_map(|path| std::fs::read(path).ok())
        .any(|bytes| !is_pptx(&bytes))
        .then(|| "копия презентации записана не в формате PPTX".to_owned())
}

/// Имя части презентации в оглавлении архива.
fn is_pptx(bytes: &[u8]) -> bool {
    const PART: &[u8] = b"ppt/presentation.xml";
    bytes.windows(PART.len()).any(|at| at == PART)
}

/// Расхождения с записью и чем она отличилась.
pub(super) fn work<C: Com>(
    own: &Own<'_, C>,
    deck: &C::Obj,
    record: &Record,
) -> Res<(Vec<String>, String)> {
    let s = &Session { com: own };
    let gone = || Ok((vec![own.why().to_owned()], String::new()));
    if !own.alone() {
        return gone();
    }
    prepare(s, deck, record)?;
    let before = snapshot(s, deck)?;
    let Some(map) = deck_map(s.com, false)? else {
        return Ok((vec!["карты презентации нет".to_owned()], String::new()));
    };
    let reply = aimed(s, deck, &record.reply)?.to_string();
    let spec = match parse_reply(App::PowerPoint, &reply) {
        Ok(spec) => spec,
        Err(e) => return Ok((vec![format!("запись не разобрана: {e}")], String::new())),
    };
    // Что осталось от прошлой записи, за эту не считается.
    let _ = take_fresh();
    let options = Options {
        pause: std::time::Duration::ZERO,
        may_delete: record.may_delete,
        deck: Some(map.pin),
        ..Options::default()
    };
    let stop = || own.expired() || !own.alone();
    let report = run_job(s.com, App::PowerPoint, &spec, options, &stop, &|| {})?;
    if !own.alone() {
        return gone();
    }
    if report.stopped {
        return Ok((vec![LATE.to_owned()], String::new()));
    }
    let mut wrong = Vec::new();
    let mut note = String::new();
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
    wrong.extend(compare(s, deck, &record.expect).unwrap_or_else(|e| vec![e.to_string()]));
    let id = take_fresh();
    if report.done == 0 {
        if snapshot(s, deck)? != before {
            wrong.push("после отказа презентация изменилась".to_owned());
        }
        return Ok((wrong, note));
    }
    let Some(id) = id else {
        wrong.push("«верни как было» не обещано".to_owned());
        return Ok((wrong, note));
    };
    if record.owner_after {
        let slides = items(s, deck, "Slides")?;
        let count = slides.len();
        let last = nth(s, deck, "Slides", count)?;
        say(s, &nth(s, &last, "Shapes", 1)?, "Это уже моё")?;
        let undone = restore(s.com, id);
        let kept = items(s, deck, "Slides")?;
        let mine = kept
            .iter()
            .any(|slide| written(s, slide).is_ok_and(|t| t.contains("Это уже моё")));
        if !mine || undone.is_ok() {
            wrong.push(format!("«верни» поверх правки хозяина: {undone:?}"));
        }
        return Ok((wrong, note));
    }
    match restore(s.com, id) {
        Ok(_) => {}
        // Слайд из копии программа честно называет возвращённым «частично»: сверит снимок.
        Err(RestoreError::Partly) => "«верни» ответил «частично»".clone_into(&mut note),
        Err(e) => {
            let why = crate::restore_trace().unwrap_or_default();
            wrong.push(format!("«верни»: {e} [{why}]"));
        }
    }
    wrong.extend(copies_are_pptx(record.may_delete));
    if !own.alone() {
        return gone();
    }
    let after = snapshot(s, deck)?;
    if after != before {
        let was = before.iter().find(|line| !after.contains(line));
        let now = after.iter().find(|line| !before.contains(line));
        wrong.push(format!(
            "после «верни» не как было: было {was:?}, стало {now:?}"
        ));
    }
    Ok((wrong, note))
}

#[cfg(test)]
impl Record {
    /// Ответ разбирается, если вместо мест фигур подставить числа.
    fn valid(&self) -> bool {
        let mut reply = self.reply.to_string();
        for slide in 1..10 {
            for shape in 1..10 {
                reply = reply.replace(&format!("\"@{slide}.{shape}\""), "2");
            }
        }
        parse_reply(App::PowerPoint, &reply).is_ok()
    }
}

#[cfg(test)]
mod tests {
    /// Файл проверки читается, каждый ответ настоящий, а `OpenDocument` не сходит за `.pptx`.
    #[test]
    fn the_shipped_records_are_valid_replies() {
        let file = include_str!("../../../../../checks/powerpoint.json");
        let super::super::Suite::PowerPoint(records) = super::super::load(file).unwrap() else {
            panic!("не PowerPoint");
        };
        assert!(records.len() >= 15);
        for record in &records {
            assert!(record.valid(), "{}", record.name);
        }
        assert!(super::is_pptx(b"PK..ppt/presentation.xml"));
        assert!(!super::is_pptx(
            b"PK..mimetypeapplication/vnd.oasis.opendocument.presentation"
        ));
    }
}
