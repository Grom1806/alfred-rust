//! Доказательства, которые мозг назвал вместе с делом (`need …`): код сам читает окно или файл и
//! говорит, сошлось ли. Исполненные шаги и слово «готово» доказательством не считаются.
//!
//! Сверяется поле с полем, а не кусок строки: «завтра 16:00» не находится в «послезавтра 16:00», а
//! «120» в «1200». Чего прочитать нельзя, о том ничего не известно, и решает взгляд на снимок.
//! Прочитанное живёт только внутри сравнения; мозгу уходит лишь значение поля, которое он сам назвал.

use std::time::Duration;

use alfred_desktop::{ContentKind, ContentLimits, Desktop, UiElement, UiHands, UiQuery, UiRole};
use alfred_domain::{PdfOp, Target, WindowRef};
use alfred_lessons::tasks::{Check, exact};

use crate::mastery::is_sheet;
use crate::resolve::same_value;
use crate::ui_ops::Cell;
use crate::{CancelToken, Clock, Executor, FileFound, FileHands, HandsError, IntentLog, PdfDone};

/// Программа показывает сделанное не сразу: столько ждём, пока несошедшееся сойдётся. Круг мозга
/// дольше.
const PROOF_WAIT: Duration = Duration::from_secs(2);
const PROOF_PAUSE: Duration = Duration::from_millis(150);
/// Дольше этого одно чтение не ждём.
const READ_WAIT: Duration = Duration::from_secs(1);
/// Знаков документа и объектов листа за одно чтение.
const TEXT_CHARS: usize = 100_000;
const ITEMS: usize = 2_000;
/// Столько слов подряд это уже фраза, а не подпись.
const PHRASE: usize = 4;
/// Сколько полей окна читаем ради одного доказательства.
const FIELDS: usize = 12;

/// Одно доказательство: что должно найтись, когда дело сделано.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Need {
    /// Как его написал мозг.
    line: Box<str>,
    what: What,
    /// `need not …`: этого быть не должно.
    not: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum What {
    /// Эти слова есть в окне.
    Text(Box<str>),
    /// Поле или клетка с этим именем показывает это значение.
    Field(Box<str>, Box<str>),
    /// Флажок или кнопка с этим именем включены или выключены.
    Switch(Box<str>, bool),
    /// Файл с этим именем лежит на диске, а если названы слова, то они в нём.
    File(Box<str>, Option<Box<str>>),
    /// Последнее большое дело сделано с каждым файлом.
    Each,
}

/// Что вышло с доказательством.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Proven {
    /// Сошлось.
    Yes,
    /// Не сошлось; внутри то, что стоит в названном поле сейчас. Чужой текст.
    No(Option<String>),
    /// Прочитать нельзя: ничего не известно.
    Blind,
}

/// Без пробелов по краям и одной пары кавычек.
fn bare(text: &str) -> Option<Box<str>> {
    const QUOTES: [(char, char); 4] = [('«', '»'), ('"', '"'), ('“', '”'), ('`', '`')];
    let text = text.trim();
    let inner = QUOTES.iter().find_map(|&(open, close)| {
        let inner = text.strip_prefix(open)?.strip_suffix(close)?;
        (!inner.contains([open, close])).then_some(inner)
    });
    let text = inner.unwrap_or(text).trim();
    (!text.is_empty()).then(|| text.into())
}

impl Need {
    /// `text = X`, `field ИМЯ = X`, `on ИМЯ`, `off ИМЯ`, `file ИМЯ [= X]`, `each`, каждое и с `not` впереди.
    /// Знак `::` тот же, что `=`; без слова впереди это поле.
    #[must_use]
    pub fn parse(line: &str) -> Option<Self> {
        let whole = line.trim();
        // «each» и «each file», «each done»: считает код, слова мозга ничего не меняют.
        if whole.split(' ').next()?.eq_ignore_ascii_case("each") && !whole.contains(['=', ':']) {
            return Some(Self {
                line: whole.into(),
                what: What::Each,
                not: false,
            });
        }
        let (first, tail) = whole.split_once(' ')?;
        let not = first.eq_ignore_ascii_case("not") || first.eq_ignore_ascii_case("no");
        let rest = if not { tail.trim() } else { whole };
        let rest = match (rest.find(" :: "), rest.find(" = ")) {
            (Some(a), b) if b.is_none_or(|b| a < b) => rest.replacen(" :: ", " = ", 1),
            _ => rest.to_owned(),
        };
        let (word, tail) = rest.split_once(' ')?;
        let pair = |text: &str| {
            let (name, value) = text.split_once(" = ")?;
            Some((bare(name)?, bare(value)?))
        };
        let what = match word.to_ascii_lowercase().as_str() {
            "text" | "shown" if tail.trim_start().starts_with('=') => {
                What::Text(bare(tail.trim_start().trim_start_matches('='))?)
            }
            "field" | "cell" => {
                let (name, value) = pair(tail)?;
                What::Field(name, value)
            }
            "on" => What::Switch(bare(tail)?, true),
            "off" => What::Switch(bare(tail)?, false),
            "file" => match pair(tail) {
                Some((name, text)) => What::File(name, Some(text)),
                None => What::File(bare(tail)?, None),
            },
            _ => {
                let (name, value) = pair(&rest)?;
                What::Field(name, value)
            }
        };
        Some(Self {
            line: whole.into(),
            what,
            not,
        })
    }

    /// Как его написал мозг.
    #[must_use]
    pub fn line(&self) -> &str {
        &self.line
    }

    /// О том же ли месте говорит `other`: тогда верно более позднее.
    #[must_use]
    pub fn same_place(&self, other: &Self) -> bool {
        let same = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();
        match (&self.what, &other.what) {
            (What::Text(a), What::Text(b)) => a == b,
            (What::Each, What::Each) => true,
            (What::Field(a, _), What::Field(b, _)) | (What::Switch(a, _), What::Switch(b, _)) => {
                same(a, b)
            }
            (What::File(a, x), What::File(b, y)) => {
                same(a, b) && (x == y || x.is_none() || y.is_none())
            }
            _ => false,
        }
    }

    /// Стояли ли эти слова уже на первом экране дела, `screen`: тогда их вид ничего не доказывает.
    #[must_use]
    pub fn was_there(&self, screen: &str) -> bool {
        matches!(&self.what, What::Text(want) if !self.not && lacks(screen, want).is_empty())
    }
}

/// Текст для сверки: переносы, пробелы, тире и кавычки одного вида. Программы сами меняют «--» на
/// тире, а прямые кавычки на ёлочки, «ё» пишут через раз. Перенос строки остаётся переносом:
/// «каждую с новой строки».
fn even(text: &str) -> String {
    let text = text
        .replace("\\n", "\n")
        .replace(['\r', '\u{b}', '\u{c}', '\u{7}'], "\n");
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        let words = line.split_whitespace();
        let fresh = out.len();
        for word in words {
            if out.len() > fresh {
                out.push(' ');
            } else if fresh > 0 {
                out.push('\n');
            }
            for c in word.chars() {
                match c {
                    '–' | '—' | '−' => out.push('-'),
                    '«' | '»' | '“' | '”' | '„' => out.push('"'),
                    '’' | '‘' => out.push('\''),
                    '…' => out.push_str("..."),
                    'ё' => out.push('е'),
                    'Ё' => out.push('Е'),
                    c => out.push(c),
                }
            }
        }
    }
    out.replace("--", "-")
}

/// «1 000 000» одним числом, как его пишут без пробелов.
fn whole_numbers(text: &str) -> String {
    let digits = |word: &str| word.chars().take_while(char::is_ascii_digit).count();
    let mut out = String::with_capacity(text.len());
    let mut open = false;
    for (n, word) in text.split(' ').enumerate() {
        let three = digits(word) == 3;
        if n > 0 && !(open && three) {
            out.push(' ');
        }
        open = word.len() == digits(word) && (1..=3).contains(&word.len());
        out.push_str(word);
    }
    out
}

/// С большой буквы: так программа сама пишет начало предложения.
fn capital(text: &str) -> String {
    let mut letters = text.chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => String::new(),
    }
}

/// Поля одной строки таблицы.
fn fields(line: &str) -> impl Iterator<Item = &str> {
    line.split(['|', ';', '\t']).map(str::trim)
}

/// Строка таблицы без своего номера впереди: «2: Хлеб | 120».
fn unnumbered(line: &str) -> &str {
    match line.split_once(": ") {
        Some((n, rest)) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => rest,
        _ => line,
    }
}

/// Чего из названного мозгом в тексте нет. «Мадина; Тимур; 120» это и строка таблицы, и список: в
/// таблице такие слова стоят на разных строках, и каждое ищется отдельно (большие дела, 25.12: дело
/// из-за этого шло на лишние круги). `|` соединяет поля одной строки, и порознь их не ищут.
fn lacks<'a>(text: &str, want: &'a str) -> Vec<&'a str> {
    if says(text, want) {
        return Vec::new();
    }
    let list: Vec<&str> = want.split(';').map(str::trim).collect();
    let is_list = list.len() > 1 && !want.contains('|') && !list.contains(&"");
    if !is_list {
        return vec![want];
    }
    list.into_iter().filter(|one| !says(text, one)).collect()
}

/// Есть ли в тексте эти слова: целыми словами, числом в отдельном поле или строкой таблицы
/// («Хлеб | 120»), поле за полем. Строки экрана мозг видит склеенными через « · »: тогда нужна каждая.
fn says(text: &str, want: &str) -> bool {
    let smooth = even(text);
    let holds = |part: &str| {
        let row: Vec<&str> = fields(part).filter(|f| !f.is_empty()).collect();
        let line = |line: &str| {
            let mut left = fields(unnumbered(line));
            row.iter()
                .all(|want| left.any(|f| same_value(f, want) || even(f) == even(want)))
        };
        let part = even(part);
        // Длинную фразу программа переносит сама, короткие слова на разных строках это разное.
        let wrapped = !part.contains('\n') && part.split(' ').count() >= PHRASE;
        exact(&smooth, &part)
            || exact(&smooth, &capital(&part))
            || exact(&whole_numbers(&smooth), &whole_numbers(&part))
            || wrapped && exact(&smooth.replace('\n', " "), &part)
            || !row.is_empty() && text.split(['\n', '\r']).any(line)
    };
    let mut parts = want
        .split(" · ")
        .filter(|p| !p.trim().is_empty())
        .peekable();
    parts.peek().is_some() && parts.all(holds)
}

/// Папка и файл в ней, если названы оба.
fn folder_and_file(name: &str) -> Option<(&str, &str)> {
    name.rsplit_once(['/', '\\'])
}

/// Тот ли это файл: по имени целиком, регистр не важен, вид можно не называть.
fn same_name(found: &str, asked: &str) -> bool {
    let last = |s: &str| {
        let name = s.rsplit(['/', '\\']).next().unwrap_or(s);
        name.trim().to_lowercase().replace('ё', "е")
    };
    let (found, asked) = (last(found), last(asked));
    let stem = found.rsplit_once('.').map(|(stem, _)| stem);
    found == asked || stem == Some(&*asked)
}

impl<D: Desktop, C: Clock, L: IntentLog> Executor<D, C, L> {
    /// Сошлось ли каждое из доказательств. Несошедшееся перечитывается, пока программа не покажет
    /// его или не выйдет время.
    pub fn prove(&self, needs: &[Need], cancel: &CancelToken) -> Vec<Proven> {
        let until = self.clock.now().saturating_add(PROOF_WAIT);
        let mut told: Vec<Proven> = needs.iter().map(|n| self.proof(n, cancel)).collect();
        while told.iter().any(|p| matches!(p, Proven::No(_)))
            && self.clock.now() < until
            && !cancel.is_cancelled()
        {
            self.clock.sleep(PROOF_PAUSE);
            for (need, was) in needs.iter().zip(&mut told) {
                if matches!(was, Proven::No(_)) {
                    *was = self.proof(need, cancel);
                }
            }
        }
        told
    }

    fn proof(&self, need: &Need, cancel: &CancelToken) -> Proven {
        let mut now = None;
        let holds = match &need.what {
            What::Text(want) => self.window_says(want),
            What::Field(name, want) => self.field_shows(name, want, &mut now),
            What::Switch(name, on) => self.switch_is(name, *on),
            What::File(name, text) => self.file_holds(name, text.as_deref(), cancel, &mut now),
            What::Each => {
                let missing = self.files.as_deref().and_then(FileHands::each_missing);
                now = missing.clone().filter(|m| !m.is_empty());
                missing.map(|m| m.is_empty())
            }
        };
        match holds {
            // Нашёлся тёзка в другой папке: «ещё не удалено» повело бы мозг удалять и его.
            Some(true) if need.not && matches!(need.what, What::File(..)) => Proven::Blind,
            Some(holds) if holds != need.not => Proven::Yes,
            Some(_) => Proven::No(now),
            None => Proven::Blind,
        }
    }

    /// Окно впереди, которое можно читать.
    fn proof_window(&self) -> Option<(&dyn UiHands, WindowRef)> {
        let window = self.desktop.foreground().ok().flatten()?;
        let hands = self.hands.as_deref()?;
        self.capture_allowed(window).then_some((hands, window))
    }

    /// Есть ли эти слова в тексте окна, на его листе или среди надписей. «Нет» только там, где
    /// текст прочитан целиком: рисованный лист среди элементов не виден.
    fn window_says(&self, want: &str) -> Option<bool> {
        let (hands, window) = self.proof_window()?;
        let mut whole = false;
        if let Ok(Some(open)) = hands.open_text(window, None, TEXT_CHARS, READ_WAIT) {
            if lacks(&open.text, want).is_empty() {
                return Some(true);
            }
            whole |= !open.selected && !open.cut;
        }
        let all = hands
            .find(window, &UiQuery::new("", None))
            .unwrap_or_default();
        let value = |e: &UiElement| hands.read(window, e, READ_WAIT).ok()?.value;
        for sheet in all.iter().filter(|e| is_sheet(e)).take(FIELDS) {
            if let Some(text) = value(sheet) {
                if lacks(&text, want).is_empty() {
                    return Some(true);
                }
                whole = true;
            }
        }
        // Имя кнопки или поля было на окне и до дела, имя документа часто имя файла.
        // Строка списка стоит там и невыбранной.
        let lies = |r| matches!(r, UiRole::Other | UiRole::Text);
        let named = |lying: bool| {
            let mut those = all.iter().filter(|e| lies(e.role) == lying);
            those.any(|e| says(&e.name, want))
        };
        if named(true) {
            return Some(true);
        }
        let limits = ContentLimits { max_items: ITEMS };
        if let Ok(content) = hands.content(window, limits, READ_WAIT) {
            let lying = |k| !matches!(k, ContentKind::Field | ContentKind::Item);
            let mut items = content.items.iter().filter(|i| lying(i.kind));
            if items.any(|i| says(&i.name, want)) {
                return Some(true);
            }
        }
        // Новая вкладка с этим именем или слова, набранные в строку поиска вместо листа: ни да, ни
        // нет.
        let line = |e: &&UiElement| matches!(e.role, UiRole::Edit | UiRole::ComboBox);
        let fields = all.iter().filter(line).filter(|e| !is_sheet(e));
        let unsure = named(false)
            || fields
                .take(FIELDS)
                .filter_map(value)
                .any(|v| says(&v, want));
        (whole && !unsure).then_some(false)
    }

    /// Показывает ли поле или клетка это значение; `now`: что там сейчас. Поля с таким именем нет
    /// или их несколько разных: неизвестно.
    fn field_shows(&self, name: &str, want: &str, now: &mut Option<String>) -> Option<bool> {
        let (hands, window) = self.proof_window()?;
        let cell = Cell::named(name);
        let query = UiQuery::new(name, None);
        let named = |e: &&UiElement| match cell {
            Some(cell) => Cell::named(&e.name) == Some(cell),
            None => alfred_desktop::normalize(&e.name) == alfred_desktop::normalize(name),
        };
        let found = hands.find(window, &query).ok()?;
        let values: Vec<String> = found
            .iter()
            .filter(named)
            .take(FIELDS)
            .filter_map(|e| hands.read(window, e, READ_WAIT).ok()?.value)
            .map(Into::into)
            .collect();
        let same = |v: &&String| same_value(v, want) || even(v) == even(want);
        let right = values.iter().filter(same).count();
        if values.is_empty() || right > 0 && right < values.len() {
            return None;
        }
        *now = values.first().cloned();
        Some(right > 0)
    }

    /// Включён ли флажок или кнопка. Пропавший не выключен: о нём ничего не известно.
    fn switch_is(&self, name: &str, on: bool) -> Option<bool> {
        let (hands, window) = self.proof_window()?;
        let off = Check::Off(name.to_owned()).holds(hands, window, None, false)?;
        Some(off != on)
    }

    /// Лежит ли на диске этот файл и есть ли в нём эти слова. Старый файл с тем же именем не
    /// доказывает ничего: новое могло не записаться. `now`: чего в файле не нашлось.
    fn file_holds(
        &self,
        name: &str,
        text: Option<&str>,
        cancel: &CancelToken,
        now: &mut Option<String>,
    ) -> Option<bool> {
        let files = self.files.as_deref()?;
        let found = match files.find(name) {
            Err(HandsError::NotFound) => FileFound::default(),
            found => found.ok()?,
        };
        let (found, known) = match folder_and_file(name) {
            // «География/реки.txt»: где эта папка, не сказано, поэтому ищем файл и сверяем папку.
            Some((folder, file)) if found.files.is_empty() && !found.indexing => {
                match files.find(file) {
                    Err(HandsError::NotFound) => return Some(false),
                    found => (found.ok()?, Some(folder)),
                }
            }
            _ => (found, None),
        };
        let mut those = found.files.iter().filter(|f| {
            let at = folder_and_file(&f.place).map(|(folder, _)| folder);
            same_name(&f.place, name) && known.is_none_or(|k| at.is_some_and(|at| same_name(at, k)))
        });
        let Some(first) = those.next() else {
            *now = Some("no such file".to_owned());
            return (!found.indexing).then_some(false);
        };
        let fresh = if first.fresh {
            first
        } else {
            those.find(|f| f.fresh)?
        };
        let Some(text) = text else {
            return Some(true);
        };
        let read = PdfOp::Read {
            // Файл уже нашёлся: с его местом чтение не ищет имя второй раз.
            file: Target::new(folder_and_file(&fresh.place).map_or(name, |_| &*fresh.place)),
        };
        match files.pdf(&read, None, cancel) {
            Ok(PdfDone::Text(paper)) => {
                let mut whole = String::new();
                for part in &paper.parts {
                    whole.push_str(part.expose());
                    whole.push('\n');
                }
                let left = lacks(&whole, text);
                if left.is_empty() {
                    return Some(true);
                }
                *now = Some(format!("the file without «{}»", left.join("», «")));
                (!paper.cut).then_some(false)
            }
            Err(HandsError::NotFound) => Some(false),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests;
