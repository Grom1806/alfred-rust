//! Верен ли итог задания: читается то, что показывает сама программа. Исполненные шаги и
//! изменившаяся картинка успехом не считаются.
//!
//! Правило одно для всех программ: искомого не было до задания, и оно есть после. «Не прочитано»
//! отдельно от «неверно». Чужой текст живёт только внутри сравнения и наружу не выходит.

use std::fmt;
use std::time::Duration;

use alfred_desktop::{
    ContentKind, ContentLimits, Focused, ToggleState, UiElement, UiHands, UiQuery, UiRole,
    normalize,
};
use alfred_domain::WindowRef;

use super::away;
use crate::skill::leading_number;

/// Дольше этого одно чтение не ждём.
const READ_WAIT: Duration = Duration::from_secs(2);
/// Больше знаков листа не читаем: на учебном листе столько не бывает.
const SHEET_CHARS: usize = 20_000;
/// Объектов листа за одно чтение.
const SHEET_ITEMS: usize = 2_000;
/// Надписей окна для мозга и знаков в каждой.
const CAPTIONS: usize = 12;
const CAPTION: usize = 80;
/// Числа ближе этого равны: программы округляют показ.
const CLOSE: f64 = 0.005;

/// Что прочитать в окне, чтобы убедиться в итоге.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Check {
    /// На листе есть этот текст.
    Text(String),
    /// Окно показывает эту надпись (строка состояния, табло, список).
    Shown(String),
    /// Поле или ячейка с этим именем показывает это значение.
    Field(String, String),
    /// Кнопка или флажок с этим именем включены.
    On(String),
    /// То же, но выключены.
    Off(String),
}

impl fmt::Display for Check {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Text(v) => write!(f, "text = {v}"),
            Self::Shown(v) => write!(f, "shown = {v}"),
            Self::Field(name, v) => write!(f, "field {name} = {v}"),
            Self::On(name) => write!(f, "on {name}"),
            Self::Off(name) => write!(f, "off {name}"),
        }
    }
}

impl Check {
    /// Проверка из строки: `text = X`, `shown = X`, `field ИМЯ = X`, `on ИМЯ`, `off ИМЯ`.
    #[must_use]
    pub fn parse(line: &str) -> Option<Self> {
        let (word, rest) = line.trim().split_once(' ')?;
        let rest = rest.trim();
        let value = |v: &str| (!normalize(v).is_empty()).then(|| v.trim().to_owned());
        match word {
            "text" => value(rest.strip_prefix('=')?).map(Self::Text),
            "shown" => value(rest.strip_prefix('=')?).map(Self::Shown),
            "field" => {
                let (name, v) = rest.split_once(" = ")?;
                Some(Self::Field(value(name)?, value(v)?))
            }
            "on" => value(rest).map(Self::On),
            "off" => value(rest).map(Self::Off),
            _ => None,
        }
    }

    /// Имя кнопки или поля, которое должно быть в программе.
    #[must_use]
    pub fn label(&self) -> Option<&str> {
        match self {
            Self::Field(name, _) | Self::On(name) | Self::Off(name) => Some(name),
            Self::Text(_) | Self::Shown(_) => None,
        }
    }

    /// Держится ли это в окне сейчас. `None`: не прочитать, выводов нет. `sheet` — где стоял
    /// ввод на чистом листе: набранное в поле поиска текстом листа не считается. `own` — лист свой,
    /// до задания пустой: прочитанный целиком, он обязан совпасть с искомым целиком. В работе
    /// хозяина на листе есть и другое, там хватает части.
    ///
    /// Условие то же, что у [`UiHands::content`]: программа окна уже проверена как неличная.
    pub fn holds<H: UiHands + ?Sized>(
        &self,
        hands: &H,
        window: WindowRef,
        sheet: Option<&Sheet>,
        own: bool,
    ) -> Option<bool> {
        match self {
            Self::Text(want) => on_sheet(hands, window, want, sheet, own),
            Self::Shown(want) => {
                let all = hands.find(window, &UiQuery::new("", None)).ok()?;
                // Имя поля это подпись, а имя документа часто имя файла.
                let label = |r| matches!(r, UiRole::Edit | UiRole::ComboBox | UiRole::Document);
                if all.iter().any(|e| !label(e.role) && whole(&e.name, want)) {
                    return Some(true);
                }
                (!hands.partial(window)).then_some(false)
            }
            Self::Field(name, want) => named(hands, window, name, Some(false), |e| {
                let state = hands.read(window, e, READ_WAIT).ok()?;
                Some(state.value.map(|v| equal(&v, want)))
            }),
            Self::On(name) => switched(hands, window, name, Some(false)),
            // Пропавший флажок не выключен: о нём просто ничего не известно.
            Self::Off(name) => switched(hands, window, name, None).map(|on| !on),
        }
    }
}

/// Надписи окна для мозга: строка состояния, табло. С конца окна, где они обычно и стоят. Только
/// для своего учебного листа: в чужом окне надписью бывает и чужой текст.
pub fn captions<H: UiHands + ?Sized>(hands: &H, window: WindowRef) -> Vec<String> {
    let texts = UiQuery::new("", Some(UiRole::Text));
    let all = hands.find(window, &texts).unwrap_or_default();
    let mut out: Vec<String> = Vec::new();
    for e in all.iter().rev() {
        let name = e.name.split_whitespace().collect::<Vec<_>>().join(" ");
        if out.len() < CAPTIONS
            && !name.is_empty()
            && name.chars().count() <= CAPTION
            && !away(&name)
            && !out.contains(&name)
        {
            out.push(name);
        }
    }
    out
}

/// Место ввода, которое потом можно узнать.
#[derive(Debug, Clone)]
pub struct Sheet {
    focused: Focused,
    /// Имя поля меняется вместе с набранным: многие редакторы без своего описания отдают именем
    /// сам текст. Поэтому место узнаётся по номеру элемента.
    id: Option<Box<[i32]>>,
}

impl Sheet {
    /// Элемент, где стоит ввод.
    #[must_use]
    pub const fn focused(&self) -> &Focused {
        &self.focused
    }

    fn now<H: UiHands + ?Sized>(hands: &H) -> Option<Self> {
        let focused = hands.focused_element().ok().flatten()?;
        let id = hands.focused_runtime_id().ok().flatten();
        Some(Self { focused, id })
    }

    /// То же ли это место.
    #[must_use]
    pub fn is(&self, other: &Self) -> bool {
        match (&self.id, &other.id) {
            (Some(a), Some(b)) => a == b,
            _ => self.focused == other.focused,
        }
    }

    /// Поле для текста, а не кнопка или список.
    #[must_use]
    pub const fn writes(&self) -> bool {
        matches!(self.focused.role, UiRole::Document | UiRole::Edit)
    }
}

/// Где стоит ввод: лист, если спросить до задания. Вид поля программы называют по-разному, поэтому
/// на своём листе годится любое.
pub fn sheet_of<H: UiHands + ?Sized>(hands: &H) -> Option<Sheet> {
    Sheet::now(hands)
}

/// Есть ли `want` в `text` целыми словами: «84» не находится в «184», «11» в «11,5» и «-11».
fn whole(text: &str, want: &str) -> bool {
    let (text, want) = (normalize(text), normalize(want));
    text.match_indices(&*want)
        .any(|(at, _)| apart(&text[..at], &want, &text[at + want.len()..]))
}

/// Стоит ли найденное отдельно: соседние буквы, цифры, знак и дробная часть его продолжают.
fn apart(before: &str, want: &str, after: &str) -> bool {
    let digit = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
    let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    let mut left = before.chars().rev();
    let mut right = after.chars();
    let (near, far) = (left.next(), left.next());
    let (next, beyond) = (right.next(), right.next());
    let point = |c: Option<char>| matches!(c, Some('.' | ','));
    let fraction = digit(want.chars().next_back()) && point(next) && digit(beyond);
    let signed = digit(want.chars().next())
        // «7-11» это промежуток, а «-11» другое число.
        && (point(near) && digit(far) || matches!(near, Some('-' | '−')) && !word(far));
    !word(near) && !word(next) && !fraction && !signed
}

/// Текст листа для сравнения: переносы строк одного вида, `\\n` из задания это перенос. Регистр и
/// переносы остаются: иначе «привет» сошёл бы за «ПРИВЕТ», и дело засчиталось бы без команды.
fn plain(text: &str) -> String {
    text.replace("\\n", "\n")
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('\u{a0}', " ")
}

/// Тот же ли это текст весь, без крайних пробелов.
fn same(text: &str, want: &str) -> bool {
    plain(text).trim() == plain(want).trim()
}

/// Есть ли на листе ровно этот текст, целыми словами.
#[must_use]
pub fn exact(text: &str, want: &str) -> bool {
    let (text, want) = (plain(text), plain(want));
    let want = want.trim();
    !want.is_empty()
        && text
            .match_indices(want)
            .any(|(at, _)| apart(&text[..at], want, &text[at + want.len()..]))
}

/// Набран ли итог готовым: тогда на листе не итог команды, а ответ самого мозга, и на других
/// данных он неверен. Значение поля или табло, которое назвал хозяин, набирать можно.
#[must_use]
pub fn answer_typed(check: &Check, phrase: &str, lines: &[&str]) -> bool {
    // Куски, набранные подряд; команда между ними начинает новый.
    let mut typed = vec![String::new()];
    for line in lines {
        let (verb, rest) = line.split_once(' ').unwrap_or((line, ""));
        let now = typed.last_mut();
        match (verb, now) {
            ("type", Some(now)) => now.push_str(rest),
            ("key", Some(now)) if rest.trim() == "enter" => now.push('\n'),
            ("set", _) => {
                typed.push(rest.split_once(" = ").map_or("", |(_, v)| v).to_owned());
                typed.push(String::new());
            }
            _ => typed.push(String::new()),
        }
    }
    typed.retain(|t| !t.trim().is_empty());
    match check {
        // Итог целиком, набранный одним куском или по частям.
        Check::Text(want) => (0..typed.len()).any(|from| {
            (from..typed.len()).any(|to| {
                let part = &typed[from..=to];
                same(&part.concat(), want) || same(&part.join(" "), want)
            })
        }),
        Check::Shown(want) | Check::Field(_, want) => {
            !whole(phrase, want) && typed.iter().any(|t| whole(t, want) || equal(t, want))
        }
        Check::On(_) | Check::Off(_) => false,
    }
}

/// То же значение: теми же словами или тем же числом, у которого программа дописала единицу.
fn equal(shown: &str, want: &str) -> bool {
    let number = |s: &str| s.trim().replace(',', ".").parse::<f64>().ok();
    plain(shown).trim() == plain(want).trim()
        || matches!((leading_number(shown), number(want)), (Some(a), Some(b)) if (a - b).abs() < CLOSE)
}

fn on_sheet<H: UiHands + ?Sized>(
    hands: &H,
    window: WindowRef,
    want: &str,
    sheet: Option<&Sheet>,
    own: bool,
) -> Option<bool> {
    let (mut read_whole, mut partly) = (false, false);
    if let Ok(Some(open)) = hands.open_text(window, None, SHEET_CHARS, READ_WAIT) {
        let all = !open.selected && !open.cut;
        if own && all {
            return Some(same(&open.text, want));
        }
        if !own && exact(&open.text, want) {
            return Some(true);
        }
        // Виден только выделенный кусок: он бывает верным при неверном остальном.
        partly = true;
        read_whole |= all;
    }
    if let Some(sheet) = sheet.filter(|s| own || s.writes())
        && Sheet::now(hands).is_some_and(|now| now.is(sheet))
        && let Ok(Some(text)) = hands.focused_value()
    {
        if own {
            return Some(same(&text, want));
        }
        if exact(&text, want) {
            return Some(true);
        }
        read_whole = true;
    }
    if own && partly {
        return None;
    }
    let limits = ContentLimits {
        max_items: SHEET_ITEMS,
    };
    if let Ok(content) = hands.content(window, limits, READ_WAIT) {
        let lying = |k| !matches!(k, ContentKind::Field | ContentKind::Item);
        let items = content.items.iter().filter(|i| lying(i.kind));
        let mut with = items.filter(|i| exact(&i.name, want)).peekable();
        if with.peek().is_some() {
            // Среди объектов окна не видно, весь ли это лист: на своём так ничего не доказать.
            return (!own).then_some(true);
        }
        read_whole |= content.cut.is_none();
    }
    read_whole.then_some(false)
}

/// Общий ответ всех элементов с этим именем: верим только единодушному. `told`: `None` — элемент не
/// прочитался, и тогда неизвестно всё; `Some(None)` — такого состояния у него не бывает (подпись
/// рядом с полем). Нет такого элемента, а окно прочитано целиком — ответ `gone`.
fn named<H: UiHands + ?Sized>(
    hands: &H,
    window: WindowRef,
    name: &str,
    gone: Option<bool>,
    told: impl FnMut(&UiElement) -> Option<Option<bool>>,
) -> Option<bool> {
    let mut found = hands.find(window, &UiQuery::new(name, None)).ok()?;
    let want = normalize(name);
    found.retain(|e| normalize(&e.name) == want);
    if found.is_empty() {
        return gone.filter(|_| !hands.partial(window));
    }
    let said: Option<Vec<_>> = found.iter().map(told).collect();
    let mut said = said?.into_iter().flatten();
    let first = said.next()?;
    said.all(|next| next == first).then_some(first)
}

fn switched<H: UiHands + ?Sized>(
    hands: &H,
    window: WindowRef,
    name: &str,
    gone: Option<bool>,
) -> Option<bool> {
    named(hands, window, name, gone, |e| {
        let state = hands.read(window, e, READ_WAIT).ok()?;
        let on = state.toggle.map(|t| t == ToggleState::On);
        Some(on.or(state.selected))
    })
}

#[cfg(test)]
mod tests {
    use super::whole;

    #[test]
    fn a_number_is_found_only_as_itself() {
        for text in ["11", "итого 11.", "(11)", "11, 12", "7-11", "= 11"] {
            assert!(whole(text, "11"), "{text}");
        }
        for text in ["11,5", "-11", "= -11", "−11", "0.11", "111", "3,11"] {
            assert!(!whole(text, "11"), "{text}");
        }
    }
}
