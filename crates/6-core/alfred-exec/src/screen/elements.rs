//! Отбор элементов окна для мозга: виды, пределы, имена и что влезает в бюджет.

use std::collections::HashMap;
use std::fmt::Write as _;

use alfred_desktop::{Focused, UiElement, UiRect, UiRole, normalize};
use alfred_domain::{Reversibility, command_risk};

use super::error::veiled;
use super::props::secret_like;
use super::{NAME_MAX, clean};

/// Во столько раз `look` берёт больше элементов каждого вида.
const LOOK_CAP: usize = 4;
/// Столько общих начальных букв делают слово просьбы и имя элемента похожими.
const STEM: usize = 4;

/// Кандидат в список: имя и вид.
pub(super) struct Cand {
    pub(super) name: String,
    pub(super) id: Box<[i32]>,
    pub(super) role: UiRole,
    /// Названо в просьбе хозяина.
    pub(super) wished: bool,
    /// Где он в окне: только у одноимённых, которых по имени не различить.
    pub(super) place: Option<String>,
}

/// Вид элемента словами.
pub(crate) const fn role_word(r: UiRole) -> &'static str {
    match r {
        UiRole::Button => "кнопка",
        UiRole::Edit => "поле",
        UiRole::MenuItem => "пункт меню",
        UiRole::ListItem => "элемент списка",
        UiRole::Tab => "вкладка",
        UiRole::CheckBox => "флажок",
        UiRole::Hyperlink => "ссылка",
        UiRole::ComboBox => "выпадающий список",
        UiRole::RadioButton => "переключатель",
        UiRole::TreeItem => "ветка",
        UiRole::Text => "текст",
        UiRole::Document => "документ",
        UiRole::Number => "число",
        UiRole::Other => "элемент",
    }
}

/// Важность вида: чем меньше, тем раньше берётся, когда места мало.
const fn rank(r: UiRole) -> u8 {
    match r {
        UiRole::Edit | UiRole::ComboBox => 0,
        UiRole::Button => 1,
        UiRole::Tab => 2,
        UiRole::CheckBox | UiRole::RadioButton | UiRole::Number => 3,
        UiRole::MenuItem => 4,
        UiRole::Hyperlink => 5,
        UiRole::ListItem => 6,
        _ => 7,
    }
}

/// Сколько элементов одного вида берём: список из двухсот пунктов не вытесняет кнопки.
pub(super) const fn cap(r: UiRole) -> usize {
    match r {
        UiRole::Edit
        | UiRole::ComboBox
        | UiRole::Tab
        | UiRole::CheckBox
        | UiRole::RadioButton
        | UiRole::Hyperlink => 10,
        UiRole::Button => 20,
        UiRole::MenuItem => 12,
        UiRole::ListItem | UiRole::Number => 8,
        UiRole::TreeItem => 6,
        _ => 0,
    }
}

/// Имя элемента одной строкой. `None`: в строку плана оно не встанет без искажений.
fn plain(name: &str) -> Option<String> {
    let gap = |c: char| c.is_whitespace() || c.is_control();
    let words = name.split(gap).filter(|w| !w.is_empty());
    let n = words.collect::<Vec<_>>().join(" ");
    let bad = n.is_empty()
        || n.starts_with(['#', '@'])
        || [" @ ", " = ", " > "].iter().any(|s| n.contains(s));
    (!bad).then_some(n)
}

/// Столько знаков имени видно вне страниц и переписки, где в имени лежит чужой текст. Файлы часто
/// расходятся только в конце («… черновик», «… итоговый»), а руки файлов знают лишь целое имя.
pub(super) const SHOWN_MAX: usize = 120;

/// Имя, каким его видит мозг. Длиннее `most` обрезано: по началу элемент находится так же, а номер подставляет
/// имя целиком. Раньше такого файла для мозга не было вовсе.
pub(super) fn as_shown(name: &str, most: usize) -> String {
    let name = name.replace(['«', '»'], "\"");
    // Чужое имя не закрывает блок данных экрана.
    let name = name.replace("<<<", "\"").replace(">>>", "\"");
    match name.char_indices().nth(most) {
        Some((end, _)) => format!("{}…", name[..end].trim_end()),
        None => name,
    }
}

/// Есть ли в имени элемента слово из просьбы (окончания могут отличаться).
fn wished(name: &str, wish: &str) -> bool {
    let stem = |w: &str| -> Option<String> {
        (w.chars().count() >= STEM).then(|| w.chars().take(STEM).collect())
    };
    let name = normalize(name);
    normalize(wish)
        .split_whitespace()
        .filter_map(stem)
        .any(|s| name.split_whitespace().any(|w| w.starts_with(&s)))
}

/// Место элемента в долях всего окна. `None`: рамки нет.
fn place(rect: Option<UiRect>, whole: UiRect) -> Option<String> {
    let r = rect.filter(|r| !r.is_empty())?;
    let share = |v: i32, from: i32, to: i32| (v - from) * 100 / (to - from).max(1);
    Some(format!(
        "{} % слева, {} % сверху",
        share(r.left.midpoint(r.right), whole.left, whole.right),
        share(r.top.midpoint(r.bottom), whole.top, whole.bottom)
    ))
}

/// Рамка, в которой лежат все элементы.
fn whole(all: &[UiElement]) -> UiRect {
    let rects = all.iter().filter_map(|e| e.rect).filter(|r| !r.is_empty());
    rects
        .reduce(|a, b| UiRect {
            left: a.left.min(b.left),
            top: a.top.min(b.top),
            right: a.right.max(b.right),
            bottom: a.bottom.max(b.bottom),
        })
        .unwrap_or(UiRect {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        })
}

/// Элементы без известного вида и надписи (`texts`), о которых спросили словом: заголовок столбца,
/// строка таблицы, своя кнопка программы, «Итого: 25». Без слова они только шумели бы, а раньше
/// мозг не видел их вовсе и говорил «такой кнопки нет».
fn named_by_word<'a>(
    all: &'a [UiElement],
    frame: UiRect,
    word: &str,
    texts: bool,
) -> Vec<&'a UiElement> {
    /// Больше такой доли окна занимает не кнопка, а область с этим именем.
    const SHARE: i64 = 8;
    /// Столько хватает, чтобы выбрать.
    const MOST: usize = 6;
    let area = |r: UiRect| i64::from(r.right - r.left) * i64::from(r.bottom - r.top);
    let small = |e: &UiElement| {
        e.rect
            .is_some_and(|r| !r.is_empty() && area(r) * SHARE <= area(frame))
    };
    let known = |name: &str| {
        all.iter()
            .any(|e| cap(e.role) > 0 && e.enabled && normalize(&e.name) == name)
    };
    let kind = |e: &UiElement| match e.role {
        UiRole::Other => e.enabled,
        UiRole::Text => texts && !secret_like(&e.name) && veiled(&e.name) == *e.name,
        _ => false,
    };
    all.iter()
        .filter(|e| kind(e) && small(e))
        .filter(|e| {
            let name = normalize(&e.name);
            (name.contains(word) || wished(&name, word)) && !known(&name)
        })
        .take(MOST)
        .collect()
}

/// Годные интерактивные элементы окна по порядку обхода: доступные, с простым уникальным именем.
/// Названное в просьбе `wish` не отсекается пределом вида; `query` оставляет только похожие.
/// Одноимённые показываются, только когда о них речь: у каждого своё место и свой номер.
/// `texts`: надписи окна тоже можно показать, это не страница хозяина.
pub(super) fn candidates(
    all: &[UiElement],
    wish: &str,
    wide: bool,
    query: Option<&str>,
    texts: bool,
) -> Vec<Cand> {
    /// Столько одноимённых с местами: дальше мозг в них не разберётся.
    const TWINS: usize = 4;
    let frame = whole(all);
    let rare = match query {
        Some(q) if !q.is_empty() => named_by_word(all, frame, q, texts),
        _ => Vec::new(),
    };
    let usable = |e: &UiElement| {
        cap(e.role) > 0 && e.enabled || rare.iter().any(|r| r.runtime_id == e.runtime_id)
    };
    let mut twins: Vec<String> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    let mut dup: Vec<String> = Vec::new();
    for e in all.iter().filter(|e| usable(e)) {
        let n = normalize(&e.name);
        if seen.contains(&n) {
            if !dup.contains(&n) {
                dup.push(n);
            }
        } else {
            seen.push(n);
        }
    }
    // Длинные имена не вытесняют коротких: им достаётся оставшееся место.
    let (mut order, long): (Vec<_>, Vec<_>) = all
        .iter()
        .enumerate()
        .filter(|(_, e)| usable(e))
        .filter_map(|(i, e)| Some((i, e, plain(&e.name)?)))
        .partition(|(_, _, name)| name.chars().count() <= NAME_MAX);
    order.extend(long);
    let mut per_role: Vec<(UiRole, usize)> = Vec::new();
    let mut out = Vec::new();
    for (i, e, name) in order {
        if let Some(q) = query
            && !normalize(role_word(e.role)).contains(q)
            && !is_about(&name, q)
        {
            continue;
        }
        let wished = wished(&name, wish);
        let key = normalize(&name);
        let mut at = None;
        // Два элемента с одним именем назвать нельзя: «нажми Закрыть» была бы неоднозначной. Номер
        // называет один из них, но «Удалить» у чужой строки не показываем и так.
        if dup.contains(&key) {
            let shown = twins.iter().filter(|t| **t == key).count();
            at = place(e.rect, frame);
            let named = wished || query.is_some_and(|q| !q.is_empty());
            if at.is_none()
                || !named
                || shown >= TWINS
                || command_risk(&name) != Reversibility::Reversible
            {
                continue;
            }
            twins.push(key);
        }
        let limit = cap(e.role) * if wide { LOOK_CAP } else { 1 };
        let role = per_role
            .iter()
            .position(|(r, _)| *r == e.role)
            .unwrap_or_else(|| {
                per_role.push((e.role, 0));
                per_role.len() - 1
            });
        let used = &mut per_role[role];
        if !wished && cap(e.role) > 0 {
            if used.1 >= limit {
                continue;
            }
            used.1 += 1;
        }
        let cand = Cand {
            name,
            id: e.runtime_id.clone(),
            role: e.role,
            wished,
            place: at,
        };
        out.push((i, cand));
    }
    out.sort_unstable_by_key(|(i, _)| *i);
    out.into_iter().map(|(_, cand)| cand).collect()
}

/// Подходит ли имя под слова `look`.
fn is_about(name: &str, query: &str) -> bool {
    normalize(name).contains(query) || wished(name, query)
}

/// Имена остальных строк списка, без номеров: файл открывают и по имени. Без них мозг делал просьбу с
/// первыми восемью файлами папки (большие дела 25.12). Второе: сколько строк здесь названо.
pub(super) fn rest_of_list(
    all: &[UiElement],
    kept: &[&Cand],
    query: Option<&str>,
    room: usize,
) -> (String, usize) {
    let mut names: Vec<(String, usize)> = Vec::new();
    let mut known: HashMap<String, usize> = HashMap::new();
    let rows = all
        .iter()
        .filter(|e| e.enabled && e.role == UiRole::ListItem)
        .filter(|e| !kept.iter().any(|c| c.id == e.runtime_id));
    for name in rows.filter_map(|e| plain(&e.name)) {
        if query.is_some_and(|q| !is_about(&name, q)) {
            continue;
        }
        // Windows прячет расширения: «отчёт» и «отчёт» это два разных файла.
        let at = *known.entry(normalize(&name)).or_insert_with(|| {
            names.push((as_shown(&name, SHOWN_MAX), 0));
            names.len() - 1
        });
        names[at].1 += 1;
    }
    let (mut text, mut told) = (String::new(), 0);
    for (name, times) in &names {
        let twice = if *times > 1 {
            format!(" ×{times}")
        } else {
            String::new()
        };
        if text.chars().count() + name.chars().count() > room {
            break;
        }
        let part = if text.is_empty() { "" } else { "; " };
        let _ = write!(text, "{part}{name}{twice}");
        told += times;
    }
    if told > 0 {
        text = format!("в списке ещё, по имени: {text}\n");
    }
    (text, told)
}

/// Чего в списке нет, хотя в окне оно есть: мозг, не знающий об этом, говорит «такой кнопки нет».
/// `told`: сколько строк названо без номера ([`rest_of_list`]).
pub(super) fn left_out(all: &[UiElement], kept: &[&Cand], told: usize) -> String {
    /// Сколько одинаковых имён называем.
    const TWINS: usize = 4;
    let mut names: Vec<(String, String, usize)> = Vec::new();
    let mut usable: usize = 0;
    for e in all.iter().filter(|e| e.enabled && cap(e.role) > 0) {
        if e.name.trim().is_empty() {
            continue;
        }
        usable += 1;
        let Some(name) = plain(&e.name) else { continue };
        // Одинаковые строки списка обычное дело, важны одинаковые кнопки.
        if rank(e.role) > rank(UiRole::MenuItem) {
            continue;
        }
        let key = normalize(&name);
        match names.iter_mut().find(|(k, ..)| *k == key) {
            Some(n) => n.2 += 1,
            None => names.push((key, name, 1)),
        }
    }
    let mut text = String::new();
    let more = usable.saturating_sub(kept.len() + told);
    if more > 0 {
        let _ = writeln!(
            text,
            "не показано ещё {more}; нужного не видно: `look <слово из имени>`"
        );
    }
    let twins: Vec<String> = names
        .iter()
        .filter(|(.., n)| *n > 1)
        // Показанные нажимаются по номеру.
        .filter(|(k, ..)| !kept.iter().any(|c| normalize(&c.name) == *k))
        .take(TWINS)
        .map(|(_, name, n)| format!("«{}» ×{n}", as_shown(name, NAME_MAX)))
        .collect();
    if !twins.is_empty() {
        let _ = writeln!(text, "одинаковые, по имени не нажать: {}", twins.join(", "));
    }
    text
}

/// Счётчики по видам для краткого вида: в порядке важности.
pub(super) fn counts_of(c: &[Cand]) -> Vec<(UiRole, usize)> {
    let mut v: Vec<(UiRole, usize)> = Vec::new();
    for x in c {
        match v.iter_mut().find(|(r, _)| *r == x.role) {
            Some(s) => s.1 += 1,
            None => v.push((x.role, 1)),
        }
    }
    v.sort_by_key(|(r, _)| rank(*r));
    v
}

/// Выбрать индексы кандидатов (сначала названные в просьбе, дальше по важности), пока влезают в
/// `room` знаков и в `most` штук, а имя показано до `longest`; вернуть их в порядке окна.
pub(super) fn choose(c: &[Cand], room: usize, most: usize, longest: usize) -> Vec<usize> {
    let mut order: Vec<usize> = (0..c.len()).collect();
    order.sort_by_key(|&i| (!c[i].wished, rank(c[i].role), i));
    let mut used = 0;
    let mut picked = Vec::new();
    for i in order {
        // «#NN вид «имя»\n».
        let place = c[i].place.as_ref().map_or(0, |p| p.chars().count() + 3);
        let name = c[i].name.chars().count().min(longest + 1);
        let len = 6 + role_word(c[i].role).chars().count() + name + 4 + place;
        if picked.len() >= most || used + len > room {
            continue;
        }
        used += len;
        picked.push(i);
    }
    picked.sort_unstable();
    picked
}

/// Строка «в фокусе»: с номером, если элемент показан в списке.
pub(super) fn focus_text(f: Option<&Focused>, kept: &[&Cand]) -> Option<String> {
    let f = f?;
    let name = clean(&f.name, NAME_MAX);
    if name.is_empty() {
        return None;
    }
    let num = kept
        .iter()
        .position(|c| c.role == f.role && normalize(&c.name) == normalize(&name))
        .map_or(String::new(), |i| format!("#{} ", i + 1));
    Some(format!("в фокусе: {num}{} «{name}»", role_word(f.role)))
}

/// То же на странице браузера: только показанный элемент и сверка по идентификатору `id`, потому
/// что курсор мог стоять на закладке с таким же именем.
pub(super) fn focus_on(id: &[i32], kept: &[&Cand]) -> Option<String> {
    let i = kept.iter().position(|c| *c.id == *id)?;
    let name = clean(&kept[i].name, NAME_MAX);
    let role = role_word(kept[i].role);
    Some(format!("в фокусе: #{} {role} «{name}»", i + 1))
}
