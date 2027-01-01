//! Разбор текста абзаца и номера списков.

use super::super::{Com, Res, Session, Val};
use super::Piece;

/// Новый нумерованный список считает с единицы, хотя выше уже есть другой. Сразу под списком
/// номера продолжаются: это его новые пункты. Ложь: пункты на месте, но номера прежнего списка.
pub(in crate::drive) fn restart_numbers<C: Com>(
    s: &Session<'_, C>,
    document: &C::Obj,
    before: Option<&C::Obj>,
    items: &C::Obj,
) -> bool {
    own_list(s, document, before, items).unwrap_or(false)
}

fn own_list<C: Com>(
    s: &Session<'_, C>,
    document: &C::Obj,
    before: Option<&C::Obj>,
    items: &C::Obj,
) -> Res<bool> {
    let list = |range: &C::Obj| s.obj(range, "ListFormat", &[]);
    if let Some(before) = before {
        // wdListNoNumbering = 0.
        if s.number(&list(before)?, "ListType")? > 0.5 {
            return Ok(true);
        }
    }
    let first = s.obj(&s.item(items, "Paragraphs", 1)?, "Range", &[])?;
    let starts = || Ok(s.number(&list(&first)?, "ListValue")? < 1.5);
    if starts()? {
        return Ok(true);
    }
    // Просьбу «не продолжать» с шаблоном, привязанным к стилю, Word пропускает мимо ушей. Свой
    // шаблон с тем же видом - это другой список, и пункты хозяина он не трогает.
    let level = |template: &C::Obj| s.item(template, "ListLevels", 1);
    let old = level(&s.obj(&list(&first)?, "ListTemplate", &[])?)?;
    let templates = s.obj(document, "ListTemplates", &[])?;
    let template = s.obj(&templates, "Add", &[])?;
    let new = level(&template)?;
    s.put(&new, "NumberFormat", s.call(&old, "NumberFormat", &[])?)?;
    for name in [
        "NumberStyle",
        "TrailingCharacter",
        "Alignment",
        "NumberPosition",
        "TextPosition",
        "TabPosition",
    ] {
        // Отступ, который не перенялся, счёту не мешает.
        let _ = s.call(&old, name, &[]).and_then(|v| s.put(&new, name, v));
    }
    // wdListApplyToSelection = 2, wdWord10ListBehavior = 2.
    let how = [
        Val::Obj(template),
        Val::Bool(false),
        Val::Int(2),
        Val::Int(2),
    ];
    s.call(&list(items)?, "ApplyListTemplate", &how)?;
    starts()
}

/// Чем отличаются тексты: середина между общими началом и концом. Она и меняется, поэтому
/// жирное слово рядом остаётся жирным.
pub(super) fn difference(old: &str, new: &str) -> Piece {
    let (a, b): (Vec<char>, Vec<char>) = (old.chars().collect(), new.chars().collect());
    let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let tail = a[head..]
        .iter()
        .rev()
        .zip(b[head..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let size = |part: &[char]| part.iter().map(|c| c.len_utf16()).sum::<usize>();
    (
        size(&a[..head]),
        size(&a[..a.len() - tail]),
        b[head..b.len() - tail].iter().collect(),
    )
}

/// Где в тексте стоит `find` целым словом: от, до (в знаках Word) и с большой ли буквы, когда
/// искали с маленькой.
pub(super) fn occurrences<'a>(
    body: &'a str,
    find: &str,
) -> impl Iterator<Item = (usize, usize, bool)> + use<'a> {
    let text: Vec<char> = body.chars().collect();
    let word: Vec<char> = find.chars().collect();
    let (mut i, mut unit) = (0, 0);
    let mut found = Vec::new();
    while !word.is_empty() && i + word.len() <= text.len() {
        let here = &text[i..i + word.len()];
        let capital = word[0].is_lowercase() && here[0].to_lowercase().eq([word[0]]);
        let edge = |inside: char, outside: Option<&char>| {
            !inside.is_alphanumeric() || outside.is_none_or(|c| !c.is_alphanumeric())
        };
        let fits = (here[0] == word[0] || capital)
            && here[1..] == word[1..]
            && edge(word[0], i.checked_sub(1).map(|p| &text[p]))
            && edge(word[word.len() - 1], text.get(i + word.len()));
        let step = if fits { word.len() } else { 1 };
        let size: usize = text[i..i + step].iter().map(|c| c.len_utf16()).sum();
        if fits {
            found.push((unit, unit + size, here[0] != word[0]));
        }
        unit += size;
        i += step;
    }
    found.into_iter()
}

/// Слово убирают вместе с одним пробелом: иначе остались бы два подряд.
pub(super) fn with_space(body: &str, from: usize, to: usize) -> (usize, usize) {
    let text: Vec<u16> = body.encode_utf16().collect();
    let space = |at: Option<usize>| at.and_then(|at| text.get(at)) == Some(&0x20);
    if space(from.checked_sub(1)) {
        (from - 1, to)
    } else if from == 0 && space(Some(to)) {
        (from, to + 1)
    } else {
        (from, to)
    }
}

pub(super) fn raised(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

pub(super) fn spliced(body: &str, parts: &[Piece]) -> String {
    let text: Vec<u16> = body.encode_utf16().collect();
    let mut out = Vec::new();
    let mut at = 0;
    for (from, to, with) in parts {
        out.extend_from_slice(&text[at..*from]);
        out.extend(with.encode_utf16());
        at = *to;
    }
    out.extend_from_slice(&text[at..]);
    String::from_utf16_lossy(&out)
}
