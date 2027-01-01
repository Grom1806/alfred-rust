//! «Верни как было» для Word: всё дело лежит в отмене программы одной записью, и возврат это
//! один шаг отмены. Если документ с тех пор меняли, шаг был бы чужой: возврата нет.

use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use super::excel_backup::RestoreError;
use super::word_map::{open_named, print};
use super::word_markup::markup_print;
use super::{Com, ComError, Res, Session, Val};
use crate::ops::App;

/// Номера копий Excel и `PowerPoint` считаются с единицы: с этого места идут свои.
const FROM: u64 = 1 << 62;
/// Вес файла неизвестен: с таким числом картинок разметка, скорее всего, невелика.
const FEW_PICTURES: f64 = 3.0;
/// У файла меньше этого разметка читается быстро, сколько бы картинок в нём ни было.
const SMALL_FILE: u64 = 5_000_000;
/// Столько читается вид документа до и после дела; не успели - возврата не обещаем.
const READING: Duration = Duration::from_secs(3);
/// При возврате ждать можно дольше: иначе он сорвётся у документа, который раньше успевал.
const RETURNING: Duration = Duration::from_secs(9);
/// Всё, что умеет менять правка вида ([`crate::ops::ParaLook`]), кроме названия стиля.
const LOOKS: [(&str, &str); 14] = [
    ("Font", "Name"),
    ("Font", "Size"),
    ("Font", "Bold"),
    ("Font", "Italic"),
    ("Font", "Underline"),
    ("Font", "Color"),
    ("ParagraphFormat", "Alignment"),
    ("ParagraphFormat", "LineSpacingRule"),
    ("ParagraphFormat", "LineSpacing"),
    ("ParagraphFormat", "FirstLineIndent"),
    ("ParagraphFormat", "LeftIndent"),
    ("ParagraphFormat", "SpaceBefore"),
    ("ParagraphFormat", "SpaceAfter"),
    ("ParagraphFormat", "OutlineLevel"),
];
/// Стиль читается по абзацам: у куска с разными программа называет только первый. Дальше стиль
/// виден по шрифту, отступам и уровню.
const STYLED: i32 = 300;
/// Так программа отвечает на вопрос о куске, где свойство разное.
const MIXED: f64 = 9_999_999.0;

#[derive(Debug, Clone)]
struct Kept {
    id: u64,
    offered: bool,
    name: String,
    way: Way,
    /// Отпечатки текста и вида до дела и после него.
    before: u64,
    after: u64,
}

static STATE: Mutex<(u64, Option<Kept>)> = Mutex::new((FROM, None));

fn state() -> MutexGuard<'static, (u64, Option<Kept>)> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

fn in_time(end: Instant) -> Res<()> {
    if Instant::now() < end {
        Ok(())
    } else {
        Err(ComError::Failed("документ слишком велик".to_owned()))
    }
}

/// Свойство куска одним числом; `None` - в куске оно разное.
fn look_of<C: Com>(s: &Session<'_, C>, range: &C::Obj, of: &str, name: &str) -> Res<Option<u64>> {
    let target = s.obj(range, of, &[])?;
    Ok(match s.call(&target, name, &[])? {
        Val::Str(text) if text.is_empty() => None,
        Val::Str(text) => Some(print(&text)),
        Val::Int(n) => Some(f64::from(n)).filter(|n| *n < MIXED).map(f64::to_bits),
        Val::Num(n) => Some(n).filter(|n| *n < MIXED).map(f64::to_bits),
        _ => None,
    })
}

/// Вид знаков с `from` по `to`: одинаковое по куску читается одним обращением, а где разное,
/// кусок делится пополам, до одного знака.
fn looks<C: Com>(
    s: &Session<'_, C>,
    document: &C::Obj,
    (from, to): (i32, i32),
    mut asked: Vec<usize>,
    end: Instant,
    hash: &mut DefaultHasher,
) -> Res<()> {
    in_time(end)?;
    let range = s.obj(document, "Range", &[Val::Int(from), Val::Int(to)])?;
    let mut failed = None;
    asked.retain(|&i| {
        let (of, name) = LOOKS[i];
        match look_of(s, &range, of, name) {
            Ok(Some(value)) => {
                (i, from, to, value).hash(hash);
                false
            }
            Ok(None) => true,
            Err(e) => {
                failed = Some(e);
                false
            }
        }
    });
    if let Some(e) = failed {
        return Err(e);
    }
    if asked.is_empty() || to - from <= 1 {
        asked.hash(hash);
        return Ok(());
    }
    let middle = from + (to - from) / 2;
    looks(s, document, (from, middle), asked.clone(), end, hash)?;
    looks(s, document, (middle, to), asked, end, hash)
}

/// Названия стилей первых абзацев.
fn styles<C: Com>(
    s: &Session<'_, C>,
    document: &C::Obj,
    end: Instant,
    hash: &mut DefaultHasher,
) -> Res<()> {
    let all = s.obj(document, "Paragraphs", &[])?;
    #[allow(clippy::cast_possible_truncation)]
    let count = s.number(&all, "Count")? as i32;
    count.hash(hash);
    for i in 1..=count.min(STYLED) {
        in_time(end)?;
        let one = s.obj(&all, "Item", &[Val::Int(i)])?;
        s.text(&s.obj(&one, "Style", &[])?, "NameLocal")?.hash(hash);
    }
    Ok(())
}

/// Поля, поворот листа и номера страниц: их тоже меняет дело и может поменять хозяин.
fn page<C: Com>(s: &Session<'_, C>, document: &C::Obj, hash: &mut DefaultHasher) {
    let setup = s.obj(document, "PageSetup", &[]);
    for name in [
        "TopMargin",
        "BottomMargin",
        "LeftMargin",
        "RightMargin",
        "Orientation",
    ] {
        let value = setup.as_ref().ok().and_then(|p| s.number(p, name).ok());
        value.map(f64::to_bits).hash(hash);
    }
    // Только чтение того, что есть: вопрос через `Footers` создал бы колонтитулы.
    // wdPrimaryFooterStory = 9, нет его - ошибка.
    let numbers = s
        .item(document, "StoryRanges", 9)
        .and_then(|footer| s.obj(&footer, "Fields", &[]))
        .and_then(|fields| s.number(&fields, "Count"))
        .ok()
        .filter(|n| *n > 0.0);
    numbers.map(f64::to_bits).hash(hash);
}

/// Чем читался документ до дела: тем же он читается и потом.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    /// Разметкой: один вызов.
    Markup,
    /// Вопросами о виде кусков: разметка несёт в себе картинки, и у таких документов она огромна.
    Asking,
}

/// Документ до дела.
#[derive(Debug, Clone, Copy)]
pub(super) struct Before {
    way: Way,
    print: u64,
}

fn way<C: Com>(s: &Session<'_, C>, document: &C::Obj) -> Way {
    let count = |name| {
        s.obj(document, name, &[])
            .and_then(|all| s.number(&all, "Count"))
            .unwrap_or(0.0)
    };
    let file = s
        .text(document, "FullName")
        .ok()
        .and_then(|name| std::fs::metadata(name).ok());
    let small = match file {
        Some(file) => file.len() < SMALL_FILE,
        // Файл в облаке или ещё не сохранён: сколько весят картинки, не узнать.
        None => count("InlineShapes") + count("Shapes") <= FEW_PICTURES,
    };
    if small { Way::Markup } else { Way::Asking }
}

fn full_print<C: Com>(
    s: &Session<'_, C>,
    document: &C::Obj,
    way: Way,
    limit: Duration,
) -> Res<u64> {
    if way == Way::Markup {
        return Ok(markup_print(&s.text(document, "WordOpenXML")?));
    }
    let mut hash = DefaultHasher::new();
    let content = s.obj(document, "Content", &[])?;
    s.text(&content, "Text")?.hash(&mut hash);
    #[allow(clippy::cast_possible_truncation)]
    let to = s.number(&content, "End")? as i32;
    let end = Instant::now() + limit;
    looks(
        s,
        document,
        (0, to),
        (0..LOOKS.len()).collect(),
        end,
        &mut hash,
    )?;
    styles(s, document, end, &mut hash)?;
    page(s, document, &mut hash);
    Ok(hash.finish())
}

/// Документ до дела: по нему видно, что изменилось и что вернулось именно оно. `None`:
/// прочитать не вышло, возврата не будет.
pub(super) fn before<C: Com>(s: &Session<'_, C>, document: &C::Obj) -> Option<Before> {
    // Возврат прошлого дела уже забран или брошен: новое, ничего не изменив, его не отдаст.
    if let Some(kept) = state().1.as_mut() {
        kept.offered = true;
    }
    let way = way(s, document);
    let print = full_print(s, document, way, READING).ok()?;
    Some(Before { way, print })
}

/// Дело кончено, запись отмены закрыта: запомнить, что возвращать. Документ прежний -
/// возвращать нечего, шаг отмены был бы чужим.
pub(super) fn keep<C: Com>(s: &Session<'_, C>, document: &C::Obj, before: Option<Before>) {
    // Не прочитали до дела - возврата не будет, и второй раз ждать незачем.
    let after = before.and_then(|b| full_print(s, document, b.way, READING).ok());
    if after.is_some() && after == before.map(|b| b.print) {
        return;
    }
    let name = s.text(document, "FullName").ok();
    let mut state = state();
    state.1 = None;
    if let (Some(before), Some(after), Some(name)) = (before, after, name) {
        state.0 += 1;
        state.1 = Some(Kept {
            id: state.0,
            offered: false,
            name,
            way: before.way,
            before: before.print,
            after,
        });
    }
}

/// Номер только что сделанного дела для «верни как было». Отдаётся один раз.
#[must_use]
pub fn take_fresh_document() -> Option<u64> {
    let mut state = state();
    let kept = state.1.as_mut().filter(|k| !k.offered)?;
    kept.offered = true;
    Some(kept.id)
}

/// Это номер дела Word, а не копии таблицы или презентации.
#[must_use]
pub const fn is_document(id: u64) -> bool {
    id > FROM
}

/// Вернуть документ, каким он был до дела номер `id`.
///
/// # Errors
/// [`RestoreError`]: дела или документа нет, документ меняли, программа не вернула прежнее.
pub fn restore_document<C: Com>(com: &C, id: u64) -> Result<(), RestoreError> {
    let kept = state()
        .1
        .clone()
        .filter(|k| k.id == id)
        .ok_or(RestoreError::Gone)?;
    let s = Session { com };
    let app = com
        .attach(App::Word.prog_id())
        .map_err(|_| RestoreError::NoBook)?;
    let document = open_named(&s, &app, &kept.name).ok_or(RestoreError::NoBook)?;
    if full_print(&s, &document, kept.way, RETURNING).map_err(|_| RestoreError::Failed)?
        != kept.after
    {
        return Err(RestoreError::Changed);
    }
    s.call(&document, "Undo", &[Val::Int(1)])
        .map_err(|_| RestoreError::Failed)?;
    if full_print(&s, &document, kept.way, RETURNING).ok() != Some(kept.before) {
        // Отменилось не то (последним был шаг хозяина): вернуть на место.
        let _ = s.call(&document, "Redo", &[Val::Int(1)]);
        return Err(RestoreError::Failed);
    }
    state().1 = None;
    Ok(())
}
