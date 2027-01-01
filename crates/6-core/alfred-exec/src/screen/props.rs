//! Свойства выделенного объекта в контексте мозга: размер, место и цвет числами, чтобы ставить
//! их точно, а не по картинке.
//!
//! Читается только при сборке контекста для просьбы хозяина, только если окно разрешено снимать
//! ([`Executor::capture_allowed`]) и в нём выделен объект. Дальше идут одни измерения с
//! единицами, цвета кодом и голые числа кегля и масштаба (единица названа подписью): всё прочее
//! поле окна может оказаться личным текстом. У выделенной ячейки или текста измерение само может
//! быть содержимым («50 %» в строке формул), поэтому там берутся только кегль и масштаб. Подписи —
//! чужой текст и уходят только в полный вид, помеченный как данные; в журнал и историю не
//! попадают.

use std::fmt::Write as _;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use alfred_desktop::{
    ContentItem, ContentKind, ContentLimits, Desktop, Property, PropertyLimits, UiHands,
};
use alfred_domain::WindowRef;
use alfred_sight::Label;

use super::{NAME_MAX, clean};
use crate::canvas::labels;
use crate::{Clock, Executor, IntentLog};

/// Весь предел на выделение и поля вместе: не успели — контекст идёт без свойств.
const WAIT: Duration = Duration::from_millis(200);
/// Объектов окна хватает, чтобы найти выделенный.
const MAX_OBJECTS: usize = 500;
/// Полей окна читаем не больше.
const MAX_FIELDS: usize = 60;
/// Свойств мозгу не больше.
const MAX_SHOWN: usize = 16;
/// Столько цифр подряд — уже номер счёта, карты или телефона.
const DIGIT_RUN: usize = 7;
/// Единицы измерения, без которых число не берётся.
const UNITS: &[&str] = &[
    "см",
    "мм",
    "пт",
    "пкс",
    "пикс.",
    "дюйм.",
    "дюйма",
    "дюймов",
    "cm",
    "mm",
    "pt",
    "px",
    "in",
    "inch",
    "\"",
    "″",
    "%",
    "°",
];

/// Подписи полей, где единица ясна из самой подписи и число в них идёт без неё.
const BARE_LABELS: &[&str] = &[
    "кегль",
    "размер шрифта",
    "масштаб",
    "font size",
    "zoom",
    "scale",
    "schriftgrad",
    "schriftgröße",
    "schriftgrösse",
];
/// Кегль и масштаб длиннее не бывают («1638», «10,5»).
const BARE_CHARS: usize = 5;

/// Голое число в поле, единица которого названа подписью.
fn bare(label: &str, value: &str) -> bool {
    let v = value.trim();
    let number = v.chars().count() <= BARE_CHARS
        && v.starts_with(|c: char| c.is_ascii_digit())
        && v.ends_with(|c: char| c.is_ascii_digit())
        && v.chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '.' | ','));
    number && {
        let low = label.to_lowercase();
        BARE_LABELS.iter().any(|word| low.contains(word))
    }
}

/// Похоже на номер или адрес почты: такое не берётся ни подписью, ни значением.
pub(super) fn secret_like(text: &str) -> bool {
    let mut run = 0;
    text.contains('@')
        || text.chars().any(|c| {
            // Номер карты пишут с пробелами: они счёт не прерывают.
            if c.is_numeric() {
                run += 1;
            } else if !c.is_whitespace() {
                run = 0;
            }
            run >= DIGIT_RUN
        })
}

/// Измерение с единицей («12,5 см», «-90°», «100 %») или цвет кодом `#RRGGBB`.
fn measure(value: &str) -> bool {
    let v = value.trim();
    if let Some(hex) = v.strip_prefix('#') {
        return hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit());
    }
    let low = v.to_lowercase();
    UNITS.iter().any(|unit| {
        low.strip_suffix(unit).is_some_and(|number| {
            let number = number.trim();
            let digits = number.strip_prefix(['-', '−', '+']).unwrap_or(number);
            digits.starts_with(|c: char| c.is_ascii_digit())
                && digits.ends_with(|c: char| c.is_ascii_digit())
                && digits
                    .chars()
                    .all(|c| c.is_ascii_digit() || matches!(c, '.' | ',' | ' ' | '\u{a0}'))
        })
    })
}

/// Объекты с размерами. Ячейка и текст — содержимое.
const SIZED: &[ContentKind] = &[ContentKind::Shape, ContentKind::Picture, ContentKind::Table];

/// Из листа ли это поле: оно лежит внутри выделенного объекта, или подписью стала ячейка
/// (программа поле не подписала, и подошла ближайшая надпись).
fn from_sheet(p: &Property, sheet: &[ContentItem]) -> bool {
    let x = p.rect.left.midpoint(p.rect.right);
    let y = p.rect.top.midpoint(p.rect.bottom);
    sheet.iter().any(|i| {
        let r = i.rect;
        let inside = (r.left..r.right).contains(&x) && (r.top..r.bottom).contains(&y);
        (i.selected && SIZED.contains(&i.kind) && inside)
            || (i.kind == ContentKind::Cell && i.name.trim().trim_end_matches(':') == &*p.label)
    })
}

/// Строки «подпись: значение» из того, что можно показать мозгу. `shape`: выделен объект с
/// размерами, а не ячейка или текст.
fn lines(items: &[Property], sheet: &[ContentItem], shape: bool) -> Option<String> {
    let mut out = String::new();
    let mut shown = 0;
    for p in items {
        if shown == MAX_SHOWN {
            break;
        }
        let number = (shape && measure(&p.value)) || bare(&p.label, &p.value);
        if p.clipped
            || !number
            || secret_like(&p.value)
            || secret_like(&p.label)
            || from_sheet(p, sheet)
        {
            continue;
        }
        let label = clean(&p.label, NAME_MAX);
        if label.is_empty() {
            continue;
        }
        let _ = writeln!(out, "{label}: {}", clean(&p.value, NAME_MAX));
        shown += 1;
    }
    (shown > 0).then(|| out.trim_end().to_owned())
}

/// Прочитать окно один раз: имена объектов отдать холсту сразу, а поля читать, только если
/// они нужны и в окне выделен объект. Выбранные вкладки и пункты списков объектом не считаются:
/// они выбраны почти всегда.
fn read(
    hands: &dyn UiHands,
    window: WindowRef,
    wait: Duration,
    want_fields: bool,
    names: &mpsc::Sender<Vec<Label>>,
) -> Option<String> {
    let began = Instant::now();
    let limits = ContentLimits {
        max_items: MAX_OBJECTS,
    };
    let content = hands.content(window, limits, wait).ok()?;
    // Холсту имена могут быть и не нужны: тогда приёмник уже закрыт.
    let _ = names.send(labels(&content.items));
    if !want_fields {
        return None;
    }
    let chosen = |kinds: &[ContentKind]| content.selected().any(|i| kinds.contains(&i.kind));
    let text = chosen(&[ContentKind::Cell, ContentKind::Text]);
    let shape = !text && chosen(SIZED);
    if !text && !shape {
        return None;
    }
    let left = wait.checked_sub(began.elapsed())?;
    let limits = PropertyLimits {
        max_fields: MAX_FIELDS,
    };
    let fields = hands.properties(window, limits, left).ok()?.items;
    lines(&fields, &content.items, shape)
}

/// То же чтение, что идёт в контекст мозга, для замера на ПК. Вызывающий обязан сначала
/// проверить, что программу окна можно читать.
#[must_use]
pub fn read_selected(hands: &dyn UiHands, window: WindowRef) -> Option<String> {
    read(hands, window, WAIT, true, &mpsc::channel().0)
}

/// Начатое чтение окна: идёт рядом со снимком элементов и холстом.
pub(crate) struct Reading {
    /// Имена объектов для холста.
    pub(crate) names: mpsc::Receiver<Vec<Label>>,
    fields: mpsc::Receiver<Option<String>>,
    /// Общий предел, отсчитанный от начала чтения.
    until: Instant,
}

impl Reading {
    /// Свойства выделенного объекта словами. `None`: выделения нет (ответ приходит сразу) или
    /// не успели. Готовый ответ отдаётся, даже если предел уже прошёл.
    pub(super) fn properties(&self) -> Option<String> {
        let left = self.until.saturating_duration_since(Instant::now());
        self.fields.recv_timeout(left).ok().flatten()
    }
}

impl<D: Desktop, C: Clock, L: IntentLog> Executor<D, C, L> {
    /// Начать чтение окна в отдельном потоке: предел жёсткий, даже если программа зависла.
    /// `None`: окно снимать нельзя, рук нет или читать незачем. Второе чтение рядом не начнётся:
    /// у рук на содержимое один поток, занятый отказывает сразу.
    pub(super) fn start_reading(&self, window: WindowRef, want_fields: bool) -> Option<Reading> {
        if !(want_fields || self.eyes.is_some()) || !self.capture_allowed(window) {
            return None;
        }
        let hands = Arc::clone(self.hands.as_ref()?);
        let wait = self.look_wait.unwrap_or(WAIT);
        let (told, names) = mpsc::channel();
        let (tx, fields) = mpsc::channel();
        let until = Instant::now() + wait;
        std::thread::Builder::new()
            .name("alfred-objects".into())
            .spawn(move || {
                let _ = tx.send(read(hands.as_ref(), window, wait, want_fields, &told));
            })
            .ok()?;
        Some(Reading {
            names,
            fields,
            until,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_measures_with_units_and_colour_codes_pass() {
        for yes in [
            "5 см",
            "12,5 см",
            "-90°",
            "100%",
            "3.5\"",
            "#1A2B3C",
            "1 200 px",
        ] {
            assert!(measure(yes), "{yes}");
        }
        for no in [
            "18",
            "Arial",
            "пароль123 см",
            "см",
            "#12",
            "2026 год",
            "a@b.cm",
        ] {
            assert!(!measure(no), "{no}");
        }
        assert!(secret_like("1234567 см"));
        assert!(secret_like("4111 1111 см"));
        assert!(secret_like("почта@дом"));
        assert!(!secret_like("123456 см"));
        assert!(bare("Размер шрифта", "18") && bare("Кегль:", "10,5"));
        assert!(!bare("Поиск", "18") && !bare("Размер шрифта", "Arial"));
        assert!(!bare("Масштаб", "1234567"));
    }
}
