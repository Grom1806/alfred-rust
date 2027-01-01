//! Сам возврат: «верни как было» по копии.

use super::super::{Com, ComError, Res, Session, Val, deck_undo};
use super::{
    Added, Area, Pending, RestoreError, Step, Undo, area, cell, forget, formulas, mark, print,
    put_aside, referenced, state,
};
use crate::ops::{App, address};
use std::sync::Mutex;

/// Ячеек при возврате: больше хозяин дописал сам, это уже не тот лист.
pub(super) const MAX_PRINTED: u32 = 20_000;

/// Вернуть лист или презентацию, какими они были до дела номер `id`.
///
/// # Errors
/// [`RestoreError`]: копии или книги нет, лист меняли после Альфреда, программа не ответила.
pub fn restore<C: Com>(com: &C, id: u64) -> Result<bool, RestoreError> {
    let backup = state()
        .1
        .clone()
        .filter(|b| b.id == id)
        .ok_or(RestoreError::Gone)?;
    if let Undo::Deck(built) = &backup.undo {
        let mut built = built.clone();
        // До возврата: разобранные записи из построенного уходят.
        let lossy = built.partial();
        let kept = deck_undo::restore(com, &mut built);
        if kept.is_err() {
            // Что уже вернулось, запоминается: второй раз не вставится.
            if let Some(last) = state().1.as_mut().filter(|b| b.id == id) {
                last.undo = Undo::Deck(built.clone());
            }
        }
        let kept = kept?;
        let partial = lossy || built.partial();
        forget();
        return if partial {
            Err(RestoreError::Partly)
        } else {
            Ok(kept)
        };
    }
    let s = Session { com };
    let fail = |e: ComError| failed_at("возврат", &e);
    let app = com
        .attach(App::Excel.prog_id())
        .map_err(|_| RestoreError::NoBook)?;
    let books = s.obj(&app, "Workbooks", &[]).map_err(fail)?;
    let (name, tab) = backup.undo.place().ok_or(RestoreError::Failed)?;
    // Сохранённую хозяином новую книгу по прежнему имени не найти, и она останется.
    let book = find_book(&s, &books, name).ok_or(RestoreError::NoBook)?;
    let sheet = named_sheet(&s, &book, tab).map_err(|_| RestoreError::NoBook)?;
    if print(&s, &sheet).map_err(fail)? != backup.after {
        return Err(RestoreError::Changed);
    }
    let (taken, added) = match &backup.undo {
        Undo::Table { taken, added } => (taken, added),
        Undo::NewBook { sheets, .. } => {
            let now = s
                .obj(&book, "Worksheets", &[])
                .and_then(|w| s.number(&w, "Count"))
                .map_err(fail)?;
            if now.to_bits() != sheets.to_bits() {
                return Err(RestoreError::Changed);
            }
            // Цвет, ширина и диаграммы хозяина в отпечаток не входят: сначала копия.
            put_aside(&s, &book).map_err(fail)?;
            s.close_copy(&book);
            forget();
            return Ok(true);
        }
        Undo::Deck(_) => return Err(RestoreError::Failed),
    };
    // Менял ли хозяин листы, сделанные делом, видно только до возврата: после него сдвигаются
    // ссылки в их формулах. Метку большого листа не взять: он остаётся хозяину.
    let untouched: Vec<bool> = added
        .copies
        .iter()
        .map(|(name, made)| {
            named_sheet(&s, &book, name)
                .and_then(|own| mark(&s, &own))
                .is_ok_and(|now| now == *made)
        })
        .collect();
    // Копия открывается без событий и макросов.
    let events = s.call(&app, "EnableEvents", &[]).ok();
    let security = s.call(&app, "AutomationSecurity", &[]).ok();
    let _ = s.put(&app, "EnableEvents", Val::Bool(false));
    let _ = s.put(&app, "AutomationSecurity", Val::Int(3));
    // Открытая копия выходит вперёд: после неё возвращается книга хозяина.
    let done = s
        .open_copy(&books, &taken.path.to_string_lossy())
        .map_err(|e| {
            // Есть ли сама копия и не пуста ли: без имён и данных.
            let size = std::fs::metadata(&taken.path).map(|m| m.len());
            let there = size.map_or_else(|_| "файла нет".to_owned(), |n| format!("{n} байт"));
            ("открытие копии", ComError::Failed(format!("{e}; {there}")))
        })
        .and_then(|copy| {
            let done = copy_back(&s, &copy, &sheet, taken, added);
            s.close_copy(&copy);
            done.map_err(|e| ("перенос из копии", e))
        });
    if let Some(v) = events {
        let _ = s.put(&app, "EnableEvents", v);
    }
    if let Some(v) = security {
        let _ = s.put(&app, "AutomationSecurity", v);
    }
    let _ = s.call(&book, "Activate", &[]);
    done.map_err(|(stage, e)| failed_at(stage, &e))?;
    let unfiltered = added.unfiltered;
    let mut kept = false;
    let mut aside = false;
    // Поздние первыми: их формулы читают листы, сделанные раньше.
    for ((name, _), same) in added.copies.iter().zip(untouched).rev() {
        // Уже удалённую хозяином не ищем; изменённую не трогаем.
        let Ok(copy) = named_sheet(&s, &book, name) else {
            continue;
        };
        if same && !referenced(&s, &book, name).map_err(fail)? {
            // Листы удаляются насовсем: книга с ними всеми один раз остаётся в стороне.
            if !std::mem::replace(&mut aside, true) {
                put_aside(&s, &book).map_err(fail)?;
            }
            s.delete_own_sheet(&app, &copy).map_err(fail)?;
        } else {
            kept = true;
        }
    }
    forget();
    if kept {
        return Err(RestoreError::CopyKept);
    }
    if unfiltered {
        return Err(RestoreError::Unfiltered);
    }
    Ok(false)
}

static WHY_FAILED: Mutex<Option<String>> = Mutex::new(None);

/// Какой вызов сорвал последний возврат: этап, имя члена и код, без данных.
fn failed_at(stage: &str, error: &ComError) -> RestoreError {
    let why = format!("{stage}: {error}");
    eprintln!("«верни»: {why}");
    *WHY_FAILED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(why);
    RestoreError::Failed
}

/// Причина последней неудачи возврата; читается один раз.
#[must_use]
pub fn restore_trace() -> Option<String> {
    WHY_FAILED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take()
}

pub(crate) fn find_book<C: Com>(s: &Session<'_, C>, books: &C::Obj, full: &str) -> Option<C::Obj> {
    #[allow(clippy::cast_possible_truncation)]
    let count = s.number(books, "Count").ok()? as i32;
    (1..=count.min(100)).find_map(|i| {
        let book = s.obj(books, "Item", &[Val::Int(i)]).ok()?;
        (s.text(&book, "FullName").ok()? == full).then_some(book)
    })
}

pub(in crate::drive) fn named_sheet<C: Com>(
    s: &Session<'_, C>,
    book: &C::Obj,
    name: &str,
) -> Res<C::Obj> {
    let sheets = s.obj(book, "Worksheets", &[])?;
    s.obj(&sheets, "Item", &[Val::Str(name.to_owned())])
}

fn copy_back<C: Com>(
    s: &Session<'_, C>,
    copy: &C::Obj,
    sheet: &C::Obj,
    taken: &Pending,
    added: &Added,
) -> Res<()> {
    let before = taken.before;
    let source = named_sheet(s, copy, &taken.sheet)?;
    let from = cell(s, &source, &before.span())?;
    if added.filtered {
        s.show_all(sheet)?;
    }
    // Свою таблицу, которой уже нет (хозяин разобрал сам), пропускаем.
    for name in &added.lists {
        let list = s
            .obj(sheet, "ListObjects", &[])
            .and_then(|all| s.obj(&all, "Item", &[Val::Str(name.clone())]));
        if let Ok(list) = list {
            s.call(&list, "Unlist", &[])?;
        }
    }
    // Свои проверки ввода: правил хозяина на этих ячейках не было.
    for range in &added.ruled {
        let rule = cell(s, sheet, range).and_then(|cells| s.obj(&cells, "Validation", &[]));
        if let Ok(rule) = rule {
            let _ = s.delete_validation(&rule);
        }
    }
    // Диаграммы задания; уже удалённую хозяином не ищем.
    for name in &added.charts {
        s.delete_own_chart(sheet, name);
    }
    // Свои вставки убираются с конца: лист и ссылки на него встают на прежние места.
    for step in added.steps.iter().rev() {
        match step {
            Step::Inserted(collection, span) => s.delete_own_lines(sheet, collection, span)?,
            // Пустые на прежнее место: ячейки в них вернёт копия ниже.
            Step::Deleted(collection, span) => {
                let lines = s.obj(sheet, collection, &[Val::Str(span.clone())])?;
                s.call(&lines, "Insert", &[])?;
            }
            Step::Hidden(span, was) => {
                let lines = s.obj(sheet, "Columns", &[Val::Str(span.clone())])?;
                s.put(&lines, "Hidden", Val::Bool(*was))?;
            }
            Step::Moved {
                top,
                bottom,
                from,
                to,
            } => {
                let now = if from < to { to - 1 } else { *to };
                let back = if now < *from { from + 1 } else { *from };
                s.shift_column(sheet, (*top, *bottom), now, back)?;
            }
        }
    }
    // Сначала прежние ячейки поверх, и только потом чистится лишнее: сбой посередине не
    // оставляет лист пустым.
    let now = area(s, sheet)?;
    let to = cell(s, sheet, &address(before.left, before.top))?;
    // Свои правила цвета перенос ячеек не снимает; правил хозяина на листе не было.
    if added.own_rules {
        s.delete_own_conditions(&cell(s, sheet, &before.span())?)?;
    }
    s.call(&from, "Copy", &[Val::Obj(to)])?;
    // Ссылки на другие листы при переносе между книгами уехали бы в копию: формулы пишутся
    // теми же строками, что были, подряд идущие в столбце — одним обращением. Остальные перенос
    // вернул сам, их не трогаем: новая запись урезала бы массивы хозяина знаком `@`.
    let (property, was) = match formulas(s, &source, before, "Formula2") {
        Ok(was) => ("Formula2", was),
        Err(_) => ("Formula", formulas(s, &source, before, "Formula")?),
    };
    let now_there = formulas(s, sheet, before, property)?;
    write_formulas(s, sheet, before, property, &was, &now_there)?;
    for (block, format) in &taken.formats {
        let cells = cell(s, sheet, &block.span())?;
        s.put(&cells, "NumberFormat", Val::Str(format.clone()))?;
    }
    for excess in before.beyond(now) {
        let rest = cell(s, sheet, &excess.span())?;
        if added.polished {
            // Лист был пуст: проверки ввода на нём только наши.
            let _ = s
                .obj(&rest, "Validation", &[])
                .and_then(|v| s.delete_validation(&v));
        }
        s.call(&rest, "Clear", &[])?;
    }
    let widest = if added.polished {
        (now.left + now.cols).max(before.left + before.cols)
    } else {
        before.left + before.cols
    };
    for c in before.left..widest {
        let at = address(c, before.top);
        let width = s.call(&cell(s, &source, &at)?, "ColumnWidth", &[])?;
        s.put(&cell(s, sheet, &at)?, "ColumnWidth", width)?;
    }
    let lost_rows = added
        .steps
        .iter()
        .any(|step| matches!(step, Step::Deleted("Rows", _)));
    if lost_rows {
        for row in before.top..before.top + before.rows {
            let at = address(before.left, row);
            let height = s.call(&cell(s, &source, &at)?, "RowHeight", &[])?;
            s.put(&cell(s, sheet, &at)?, "RowHeight", height)?;
        }
    }
    if added.frozen {
        s.call(sheet, "Activate", &[])?;
        let app = s.obj(sheet, "Application", &[])?;
        let window = s.obj(&app, "ActiveWindow", &[])?;
        s.put(&window, "FreezePanes", Val::Bool(false))?;
    }
    if let Some(shown) = added.gridlines {
        // Впереди сейчас открытая копия: сетку меняет окно книги хозяина.
        let book = s.obj(sheet, "Parent", &[])?;
        s.call(&book, "Activate", &[])?;
        s.call(sheet, "Activate", &[])?;
        let app = s.obj(sheet, "Application", &[])?;
        let window = s.obj(&app, "ActiveWindow", &[])?;
        s.put(&window, "DisplayGridlines", Val::Bool(shown))?;
    }
    if !added.page.is_empty() {
        let setup = s.obj(sheet, "PageSetup", &[])?;
        // Масштаб после «вписать в страницы»: число в нём отменяет вписывание само.
        let order = ["FitToPagesWide", "FitToPagesTall", "Zoom"];
        let mut page = added.page.clone();
        page.sort_by_key(|(name, _)| order.iter().position(|o| o == name));
        for (name, was) in &page {
            s.put(&setup, name, was.val())?;
        }
    }
    // Имя последним: сорвись возврат раньше, повторный найдёт лист по новому имени.
    if added.renamed.is_some() {
        s.put(sheet, "Name", Val::Str(taken.sheet.clone()))?;
    }
    Ok(())
}

fn write_formulas<C: Com>(
    s: &Session<'_, C>,
    sheet: &C::Obj,
    area: Area,
    property: &str,
    was: &[Vec<Val<C::Obj>>],
    now: &[Vec<Val<C::Obj>>],
) -> Res<()> {
    let lost = |was: &Val<C::Obj>, now: &Val<C::Obj>| {
        matches!(was, Val::Str(f) if f.starts_with('=')
            && !matches!(now, Val::Str(there) if there == f))
    };
    let rows: Vec<_> = was.iter().zip(now).collect();
    for (i, left) in (area.left..area.left + area.cols).enumerate() {
        let mut top = area.top;
        for run in rows.chunk_by(|a, b| lost(&a.0[i], &a.1[i]) == lost(&b.0[i], &b.1[i])) {
            let block = Area {
                top,
                left,
                rows: u32::try_from(run.len()).unwrap_or(0),
                cols: 1,
            };
            top += block.rows;
            if !lost(&run[0].0[i], &run[0].1[i]) {
                continue;
            }
            let values = match run {
                [one] => one.0[i].clone(),
                _ => Val::Grid(run.iter().map(|r| vec![r.0[i].clone()]).collect()),
            };
            s.put(&cell(s, sheet, &block.span())?, property, values)?;
        }
    }
    Ok(())
}
