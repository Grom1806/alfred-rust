//! Форма на странице: какие поля её, что просит каждое и что в нём уже стоит. Здесь только разбор, пишет
//! `fill_mine.rs`.

use std::fmt;

use alfred_desktop::{ElementState, UiElement, UiRect, UiRole, normalize};
use alfred_pocket::{Mine, Part, form_asks};

use crate::screen::clean;

/// Поле меньше этого, в пикселях, человек не видит.
const SIDE: i32 = 8;
/// Столько высот поля бывает между соседями одной формы: там стоит заголовок раздела.
const GAP: i32 = 10;
/// Знаков в подписи поля, оставленного хозяину, и сколько таких полей называем.
pub(super) const LABEL_CHARS: usize = 40;
const LEFT: usize = 6;

/// Что стало с формой.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct FormDone {
    /// Вписано, в порядке полей.
    pub put: Vec<Mine>,
    /// Вписано, но поле показывает другое или не читается: хозяину посмотреть.
    pub doubt: Vec<Mine>,
    /// Печать оборвалась: в поле могла остаться часть.
    pub half: Option<Mine>,
    /// Этого хозяин о себе ещё не вписал.
    pub unknown: Vec<Part>,
    /// Сколько полей с его данными уже было заполнено.
    pub kept: usize,
    /// Подписи пустых полей, которые остались хозяину. Их писал сайт.
    pub left: Vec<Box<str>>,
    /// Почему не дошло до конца.
    pub stopped: Option<Halt>,
}

/// Что остановило вписывание на полпути.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Halt {
    /// Хозяин взял мышь или печатает сам.
    Owner,
    /// Хозяин сказал «стоп».
    Said,
    /// Печать оборвалась без него: окно ушло или ввод не прошёл.
    Broken,
}

impl fmt::Debug for FormDone {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FormDone")
            .field("put", &self.put)
            .field("doubt", &self.doubt)
            .field("half", &self.half)
            .field("unknown", &self.unknown)
            .field("kept", &self.kept)
            .field("left", &self.left.len())
            .field("stopped", &self.stopped)
            .finish()
    }
}

/// Как легло одно данное.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Laid {
    /// Поле его и показывает.
    Shown,
    /// Поле показывает другое или не читается.
    Doubt,
    /// Печать оборвалась.
    Half,
}

/// Дописать, если ещё нет.
fn note(list: &mut Vec<Mine>, mine: Mine) {
    if !list.contains(&mine) {
        list.push(mine);
    }
}

impl FormDone {
    pub(super) fn add(&mut self, mine: Mine, laid: Laid) {
        match laid {
            Laid::Shown => note(&mut self.put, mine),
            Laid::Doubt => {
                note(&mut self.put, mine);
                note(&mut self.doubt, mine);
            }
            Laid::Half => {
                self.half.get_or_insert(mine);
                self.stopped = Some(Halt::Broken);
            }
        }
    }

    /// Что узнаёт мозг: метки и подписи полей, ни одного значения. Хозяину о вписанном уже сказал код.
    pub(crate) fn lines(&self) -> String {
        let mines =
            |all: &[Mine]| -> Vec<String> { all.iter().map(|m| label(m.title())).collect() };
        let parts: Vec<String> = self.unknown.iter().map(|p| label(p.title())).collect();
        let left: Vec<String> = self.left.iter().map(|l| format!("«{l}»")).collect();
        let kept = (self.kept > 0).then(|| self.kept.to_string());
        let said = [
            ("вписано", mines(&self.put)),
            ("пусть хозяин проверит", mines(&self.doubt)),
            (
                "печать оборвалась, пусть хозяин проверит",
                mines(self.half.as_slice()),
            ),
            ("хозяин о себе не вписал, window show mine", parts),
            ("уже было заполнено полей", kept.into_iter().collect()),
            ("пустые остались", left),
        ];
        let mut lines: Vec<String> = said
            .into_iter()
            .filter(|(_, all)| !all.is_empty())
            .map(|(what, all)| format!("{what}: {}", all.join(", ")))
            .collect();
        match self.stopped {
            Some(Halt::Owner) => lines.push("дальше хозяин сам".to_owned()),
            Some(Halt::Said) => lines.push("хозяин остановил".to_owned()),
            // О поле сказано выше.
            Some(Halt::Broken) | None => {}
        }
        lines.push("хозяин это уже слышал, не повторяй".to_owned());
        lines.join("; ")
    }
}

fn label(title: &str) -> String {
    format!("[{title}]")
}

/// Поле, в которое пишут, и человек его видит. Спрятанное поле «Телефон» за краем страницы собрало бы
/// данные мимо хозяина.
pub(super) fn writable(e: &UiElement, page: Option<UiRect>) -> bool {
    let seen = |r: UiRect, p: UiRect| {
        r.right - r.left >= SIDE && r.bottom - r.top >= SIDE && r.left < p.right && r.right > p.left
    };
    matches!(e.role, UiRole::Edit | UiRole::ComboBox | UiRole::Number)
        && e.enabled
        && e.rect.zip(page).is_some_and(|(r, p)| seen(r, p))
}

/// Сколько разных данных хозяина просят эти элементы страницы.
pub(super) fn wants(all: &[UiElement]) -> usize {
    let input = |e: &&UiElement| e.enabled && matches!(e.role, UiRole::Edit | UiRole::ComboBox);
    let labels: Vec<&str> = all.iter().filter(input).map(|e| &*e.name).collect();
    let mut kinds: Vec<Mine> = Vec::new();
    for mine in form_asks(&labels).into_iter().flatten() {
        note(&mut kinds, mine);
    }
    kinds.len()
}

/// Поля, которые стоят рядом, это одна форма: подписка внизу страницы к форме заказа не относится.
fn forms(fields: &[UiElement], page: Option<UiRect>) -> Vec<Vec<&UiElement>> {
    let mut fields: Vec<(UiRect, &UiElement)> = fields
        .iter()
        .filter(|e| writable(e, page))
        .filter_map(|e| Some((e.rect?, e)))
        .collect();
    fields.sort_by_key(|(r, _)| (r.top, r.left));
    let line = fields.iter().map(|(r, _)| r.bottom - r.top).min();
    let gap = line.unwrap_or(SIDE).saturating_mul(GAP);
    let mut all: Vec<Vec<&UiElement>> = Vec::new();
    let mut end = i32::MIN;
    for (r, field) in fields {
        match all.last_mut() {
            Some(form) if r.top.saturating_sub(end) <= gap => form.push(field),
            _ => all.push(vec![field]),
        }
        end = end.max(r.bottom);
    }
    all
}

/// Поле и что оно просит; `None`: не о хозяине или непонятно.
pub(super) type Asked<'a> = (&'a UiElement, Option<Mine>);

/// Поля, которые заполняем: формы, где узнано хотя бы два разных данных. Одиночное поле почты берём,
/// только если больше ничего нет, сначала то, где стоит курсор.
pub(super) fn chosen<'a>(
    fields: &'a [UiElement],
    page: Option<UiRect>,
    focus: Option<&[i32]>,
) -> Vec<Asked<'a>> {
    let ask = |form: Vec<&'a UiElement>| -> Vec<Asked<'a>> {
        let labels: Vec<&str> = form.iter().map(|e| &*e.name).collect();
        let asks = form_asks(&labels);
        form.into_iter().zip(asks).collect()
    };
    let kinds = |form: &Vec<Asked<'a>>| {
        let mut all: Vec<Mine> = Vec::new();
        form.iter()
            .filter_map(|(_, m)| *m)
            .for_each(|m| note(&mut all, m));
        all.len()
    };
    let here = |form: &Vec<Asked<'a>>| form.iter().any(|(e, _)| Some(&*e.runtime_id) == focus);
    let mut all: Vec<_> = forms(fields, page).into_iter().map(ask).collect();
    all.retain(|form| kinds(form) > 0);
    if all.iter().any(|form| kinds(form) > 1) {
        all.retain(|form| kinds(form) > 1 || here(form));
        return all.into_iter().flatten().collect();
    }
    let at = all.iter().position(here).unwrap_or(0);
    all.into_iter().nth(at).unwrap_or_default()
}

/// Поле с курсором, если оно просит `mine` или непонятно что. Поиск и поле о другом хозяин в виду не
/// имел: курсор туда поставил сайт.
pub(super) fn under_cursor<'a>(
    fields: &'a [UiElement],
    page: Option<UiRect>,
    focus: Option<&[i32]>,
    mine: Mine,
) -> Option<&'a UiElement> {
    let here = |e: &&UiElement| Some(&*e.runtime_id) == focus && writable(e, page);
    let field = fields.iter().find(here).filter(|e| !searches(&e.name))?;
    let asked = chosen(fields, page, focus);
    let asks = asked
        .iter()
        .find(|(e, _)| e.runtime_id == field.runtime_id)
        .and_then(|(_, asks)| *asks);
    asks.is_none_or(|a| a == mine).then_some(field)
}

pub(super) fn searches(name: &str) -> bool {
    const SEARCH: &[&str] = &["поиск", "найти", "search", "find", "such"];
    let low = name.to_lowercase();
    SEARCH.iter().any(|w| low.contains(w))
}

/// Пусто ли поле: в нём ничего, одна маска («(___) ___», «ДД.ММ.ГГГГ»), код страны, подпись вместо
/// значения или «Выберите…».
pub(super) fn blank(field: &UiElement, value: &str) -> bool {
    const CODE_DIGITS: usize = 3;
    const CHOOSE: &[&str] = &[
        "выбер",
        "не выбран",
        "bitte",
        "wähl",
        "auswähl",
        "select",
        "choose",
        "please",
    ];
    let low = value.trim().to_lowercase();
    let digits = low.chars().filter(char::is_ascii_digit).count();
    let letters = low.chars().any(char::is_alphabetic);
    let date = ["дд", "dd", "tt"].iter().any(|d| low.contains(d))
        && ["гг", "yy", "jj"].iter().any(|y| low.contains(y));
    if digits == 0 && (!letters || date) {
        return true;
    }
    !letters && low.starts_with('+') && digits <= CODE_DIGITS
        || normalize(&low) == normalize(&field.name)
        || field.role == UiRole::ComboBox && CHOOSE.iter().any(|w| low.starts_with(w))
}

/// Нужно ли пустое поле хозяину: в форме, где обязательные помечены, только помеченное.
fn needed(field: &UiElement, marked: bool) -> bool {
    const FREE: &[&str] = &["необязат", "optional", "freiwillig", "по желанию"];
    let low = field.name.to_lowercase();
    let free = FREE.iter().any(|m| low.contains(m));
    !low.trim().is_empty() && (!marked || low.contains('*')) && !free && !searches(&low)
}

/// То ли теперь в поле: сайт сам расставляет пробелы и скобки, меняет регистр, код страны и вид даты.
pub(super) fn shows(read: &str, wrote: &str) -> bool {
    /// Номер без кода страны: по последним цифрам.
    const TAIL: usize = 7;
    let plain = |s: &str| -> String {
        let kept = s.chars().filter(|c| c.is_alphanumeric());
        kept.flat_map(char::to_lowercase).collect()
    };
    let (read_plain, wrote_plain) = (plain(read), plain(wrote));
    if read_plain == wrote_plain {
        return true;
    }
    if wrote.chars().any(char::is_alphabetic) || read.chars().any(char::is_alphabetic) {
        return false;
    }
    let tail = |s: &str| {
        s.len()
            .checked_sub(TAIL)
            .and_then(|at| s.get(at..))
            .map(str::to_owned)
    };
    let numbers = |s: &str| -> Vec<u32> {
        let mut all: Vec<u32> = s
            .split(|c: char| !c.is_ascii_digit())
            .filter_map(|n| n.parse().ok())
            .collect();
        all.sort_unstable();
        all
    };
    let same_tail = tail(&read_plain).is_some_and(|t| tail(&wrote_plain) == Some(t));
    same_tail || numbers(read) == numbers(wrote)
}

/// Что взгляд на форму велит сделать.
#[derive(Default)]
pub(super) struct Look<'a> {
    /// Пустые поля, которые мы понимаем и ещё не трогали.
    pub(super) fill: Vec<(&'a UiElement, Mine)>,
    pub(super) kept: usize,
    pub(super) left: Vec<Box<str>>,
}

impl<'a> Look<'a> {
    /// `written`: что в полях сейчас, по порядку; `tried`: поля, в которые уже писали; `anew`: хозяин
    /// назвал это данное сам, и прежнее в поле заменяется.
    pub(super) fn of(
        asked: &[Asked<'a>],
        written: &[Option<ElementState>],
        tried: &[Box<[i32]>],
        anew: bool,
    ) -> Self {
        let mut look = Self::default();
        let marked = asked.iter().any(|(e, _)| e.name.contains('*'));
        for ((field, asks), state) in asked.iter().zip(written) {
            let value = state.as_ref().and_then(|s| s.value.as_deref());
            let ours = tried.contains(&field.runtime_id);
            let empty = value.map(|v| blank(field, v));
            match (asks, empty) {
                (Some(mine), Some(clear)) if !ours && (clear || anew) => {
                    look.fill.push((field, *mine));
                }
                (Some(_), Some(false)) if !ours => look.kept += 1,
                (_, Some(true) | None) if needed(field, marked) => {
                    look.left.push(clean(field.name.trim(), LABEL_CHARS).into());
                }
                _ => {}
            }
        }
        look.left.truncate(LEFT);
        look
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: Option<UiRect> = Some(UiRect {
        left: 100,
        top: 100,
        right: 1100,
        bottom: 900,
    });

    fn field(id: i32, name: &str, (left, top): (i32, i32)) -> UiElement {
        let mut el = UiElement::new([id].into(), name, UiRole::Edit, true);
        el.rect = Some(UiRect {
            left,
            top,
            right: left + 300,
            bottom: top + 40,
        });
        el
    }

    #[test]
    fn a_newsletter_box_and_a_hidden_trap_are_not_the_form() {
        let mut fields = vec![
            field(1, "Vorname", (200, 200)),
            field(2, "Name", (600, 200)),
            field(3, "Lieferhinweis", (200, 300)),
            field(4, "E-Mail", (200, 2400)),
            field(5, "Telefon", (-9000, 260)),
        ];
        let ids = |all: Vec<Asked<'_>>| -> Vec<(i32, bool)> {
            all.iter()
                .map(|(e, m)| (e.runtime_id[0], m.is_some()))
                .collect()
        };
        let form = [(1, true), (2, true), (3, false)];
        assert_eq!(ids(chosen(&fields, PAGE, None)), form);
        // Курсор стоит в подписке: просят и о ней.
        let both = [form.as_slice(), &[(4, true)]].concat();
        assert_eq!(ids(chosen(&fields, PAGE, Some(&[4]))), both);
        fields.drain(..3);
        assert_eq!(ids(chosen(&fields, PAGE, None)), [(4, true)]);
    }

    #[test]
    fn a_mask_and_a_country_code_are_an_empty_field() {
        let one = |role, name: &str, value: &str| {
            blank(&UiElement::new([1].into(), name, role, true), value)
        };
        for value in [
            "",
            "  ",
            "+49",
            "+7 (___) ___-__-__",
            "ДД.ММ.ГГГГ",
            "Телефон",
        ] {
            assert!(one(UiRole::Edit, "Телефон", value), "{value}");
        }
        for value in ["+49 170 1234567", "Dymov", "10115", "Please Street 4"] {
            assert!(!one(UiRole::Edit, "Телефон", value), "{value}");
        }
        assert!(one(UiRole::ComboBox, "Land", "Bitte wählen"));
        assert!(!one(UiRole::ComboBox, "Land", "Deutschland"));
    }

    #[test]
    fn what_the_site_did_to_the_value_is_forgiven() {
        for (read, wrote) in [
            ("+49 (170) 123-45-67", "+49 170 1234567"),
            ("170 1234567", "+49 170 1234567"),
            ("1990-03-14", "14.03.1990"),
            ("BERLIN", "Berlin"),
        ] {
            assert!(shows(read, wrote), "{read}");
        }
        for (read, wrote) in [
            ("", "Berlin"),
            ("+7 (491) 701-23-45", "+49 170 1234567"),
            ("1990-04-13", "14.03.1990"),
            ("Bern", "Berlin"),
        ] {
            assert!(!shows(read, wrote), "{read}");
        }
    }
}
