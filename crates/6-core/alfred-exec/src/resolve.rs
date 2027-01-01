//! Одноимённые элементы окна: выбор по контексту, а не вопрос хозяину.
//!
//! «Rectangle» в галерее фигур встречается пятнадцать раз, «New Slide» — дважды. Контекст даёт
//! последний использованный элемент (вкладка ленты, кнопка, раскрывшая список): нужный элемент
//! лежит рядом с ним, а элементы чужих вкладок не видны вовсе.

use std::sync::{Mutex, PoisonError};

use alfred_desktop::{UiElement, UiQuery, UiRect, UiRole, normalize};

/// Место последнего использованного элемента: опора для выбора среди одноимённых.
#[derive(Debug, Default)]
pub(crate) struct Anchor(Mutex<Option<UiRect>>);

impl Anchor {
    /// Запомнить место (без места опора остаётся прежней).
    pub(crate) fn set(&self, rect: Option<UiRect>) {
        if let Some(r) = rect.filter(|r| !r.is_empty()) {
            *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(r);
        }
    }

    pub(crate) fn get(&self) -> Option<UiRect> {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Забыть опору (конец плана).
    pub(crate) fn clear(&self) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }
}

/// Элемент виден на экране: есть непустое место не за левым или верхним краем.
fn visible(e: &UiElement) -> bool {
    e.rect
        .is_some_and(|r| !r.is_empty() && r.right > 0 && r.bottom > 0)
}

/// Квадрат расстояния между прямоугольниками: внутри или рядом — ноль или мало.
pub(crate) fn gap2(a: UiRect, b: UiRect) -> i64 {
    let dx = i64::from((a.left - b.right).max(b.left - a.right).max(0));
    let dy = i64::from((a.top - b.bottom).max(b.top - a.bottom).max(0));
    dx * dx + dy * dy
}

/// Очевидность одноимённого: точное имя раньше части, видимый раньше скрытого, кнопка, вкладка
/// и поле раньше пункта меню, а он раньше пункта списка. Меньше - очевиднее.
fn rank(query: &UiQuery, e: &UiElement) -> (bool, bool, u8) {
    let role = match e.role {
        UiRole::Button | UiRole::Tab | UiRole::CheckBox | UiRole::Edit | UiRole::ComboBox => 0u8,
        UiRole::MenuItem => 1,
        _ => 2,
    };
    (*normalize(&e.name) != *query.name, !visible(e), role)
}

/// Лучший из одноимённых посреди пути: по очевидности, затем ближе к опоре, затем верхний левый.
pub(crate) fn best_in_context(
    query: &UiQuery,
    found: Vec<UiElement>,
    fits: impl Fn(&UiElement) -> bool,
    anchor: UiRect,
) -> Option<UiElement> {
    found
        .into_iter()
        .filter(|e| fits(e) && e.enabled)
        .min_by_key(|e| {
            let r = e.rect.filter(|r| !r.is_empty());
            let near = r.map_or(0, |r| gap2(anchor, r));
            (rank(query, e), near, r.map(|r| (r.top, r.left)))
        })
}

/// Без опоры (первый шаг) выбирается только явный победитель по месту и состоянию: один
/// очевиднее всех остальных (точный, видимый, не пункт списка), либо равные ему лежат на том же месте (один элемент, отданный
/// деревом дважды). Две равные кнопки в разных местах - вопрос хозяину, в любой программе.
pub(crate) fn clear_winner(
    query: &UiQuery,
    found: Vec<UiElement>,
    fits: impl Fn(&UiElement) -> bool,
) -> Option<UiElement> {
    let mut left: Vec<UiElement> = found.into_iter().filter(|e| fits(e) && e.enabled).collect();
    // Кнопка и пункт меню с одним именем для первого шага равны: уступает им только список.
    let class = |e: &UiElement| {
        let (part, hidden, role) = rank(query, e);
        (part, hidden, role == 2)
    };
    let top = left.iter().map(class).min()?;
    left.retain(|e| class(e) == top);
    let first = left.first()?.rect;
    let same_place = |e: &UiElement| {
        matches!((first, e.rect), (Some(a), Some(b)) if !a.is_empty() && !b.is_empty() && gap2(a, b) == 0
            && a.left.max(b.left) < a.right.min(b.right)
            && a.top.max(b.top) < a.bottom.min(b.bottom))
    };
    (left.len() == 1 || left.iter().all(same_place)).then(|| left.swap_remove(0))
}

/// Запись из одного числа с единицей рядом: сами числа и единица. «3 x 4» и «12 из 40» не число.
fn measure(s: &str) -> Option<(Vec<f64>, String)> {
    let s = &s.replace('\u{2212}', "-");
    let figure = |c: char| c.is_ascii_digit() || matches!(c, '.' | ',' | '-');
    let body = s.trim_matches(|c| !figure(c));
    if body.contains(|c: char| !figure(c) && !c.is_whitespace()) {
        return None;
    }
    // Пробел внутри числа делит тысячи: «5 000,00», а «1 2» это два числа.
    let groups = body.split_whitespace().skip(1);
    if !groups
        .into_iter()
        .all(|g| g.split(['.', ',']).next().is_some_and(|d| d.len() == 3))
    {
        return None;
    }
    let unit = s.chars().filter(|c| !figure(*c) && !c.is_whitespace());
    let found = readings(body);
    (!found.is_empty()).then(|| (found, unit.collect::<String>().to_lowercase()))
}

/// Прочитанное значение поля точно совпало с записанным: дословно или как число (программа сама
/// приводит «3 cm» к «3,00 cm»). «1,000» и «1» могут быть разным: это не доказательство.
pub(crate) fn same_value(read: &str, wrote: &str) -> bool {
    if read == wrote {
        return true;
    }
    let (Some((a, ua)), Some((b, ub))) = (measure(read), measure(wrote)) else {
        return false;
    };
    // Единицы измерения те же (или не названы): иначе это другой текст с теми же цифрами.
    (ub.is_empty() || ua == ub) && a.iter().all(|x| b.iter().all(|y| (x - y).abs() < 0.005))
}

/// Все числа, которыми может быть запись: «1,000» это и единица, и тысяча. Пусто: не число.
fn readings(s: &str) -> Vec<f64> {
    let s: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    let mut out: Vec<f64> = Vec::new();
    // Последний знак десятичный, прежние делят тысячи и потому другие.
    if let Some(at) = s.rfind(['.', ',']) {
        let (whole, part) = (&s[..at], &s[at + 1..]);
        if !whole.contains(&s[at..=at]) {
            out.extend(format!("{}.{part}", whole.replace(['.', ','], "")).parse::<f64>());
        }
    }
    // Все знаки делят тысячи: после каждого ровно три цифры.
    if s.split(['.', ',']).skip(1).all(|g| g.len() == 3) {
        out.extend(s.replace(['.', ','], "").parse::<f64>());
    }
    out
}

/// Прочитанное точно другое, а не то же в другой записи: `0.79"` и «2 cm», «5 000,00» и «5000»,
/// «50%» и «0,5» могут быть одним и тем же, о них судить нельзя.
pub(crate) fn surely_differs(read: &str, wrote: &str) -> bool {
    // Типографский минус это тот же минус.
    let plain = |s: &str| s.trim().to_lowercase().replace('\u{2212}', "-");
    let (read, wrote) = (plain(read), plain(wrote));
    let digits = |s: &str| s.contains(|c: char| c.is_ascii_digit());
    if !digits(&read) && !digits(&wrote) {
        return read != wrote;
    }
    let figure = |c: &char| c.is_ascii_digit() || matches!(c, '.' | ',' | '-') || c.is_whitespace();
    let split = |s: &str| -> (String, String) { s.chars().partition(figure) };
    let ((a, ua), (b, ub)) = (split(&read), split(&wrote));
    // Единицы названы с обеих сторон и разные: «2 cm» и `0.79"` могут быть одним.
    if ua != ub && !ua.is_empty() && !ub.is_empty() {
        return false;
    }
    let (a, b) = (readings(&a), readings(&b));
    let near = |x: f64, y: f64| (x - y).abs() < 0.005;
    // «50%» и «0,5»: процент против голого числа.
    let share = ua != ub && (ua == "%" || ub == "%");
    let same = |x: f64, y: f64| near(x, y) || share && (near(x, y * 100.0) || near(x * 100.0, y));
    !a.is_empty() && !b.is_empty() && !a.iter().any(|x| b.iter().any(|y| same(*x, *y)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn el(name: &str, role: UiRole, r: Option<(i32, i32, i32, i32)>) -> UiElement {
        let mut e = UiElement::new(Box::new([1]), name, role, true);
        e.rect = r.map(|(left, top, right, bottom)| UiRect {
            left,
            top,
            right,
            bottom,
        });
        e
    }

    #[test]
    fn nearest_to_anchor_wins_among_equal_names() {
        let q = UiQuery::new("Oval", None);
        let far = el("Oval", UiRole::ListItem, Some((10, 10, 34, 34)));
        let near = el("Oval", UiRole::ListItem, Some((1300, 400, 1324, 424)));
        let anchor = UiRect {
            left: 1280,
            top: 290,
            right: 1380,
            bottom: 360,
        };
        let got = best_in_context(&q, vec![far, near], |_| true, anchor);
        assert_eq!(got.and_then(|e| e.rect).map(|r| r.left), Some(1300));
    }

    #[test]
    fn another_notation_is_not_surely_different() {
        for (read, wrote) in [
            ("0.79\"", "2 cm"),
            ("5 000,00", "5000"),
            ("1,000", "1000"),
            ("50%", "0,5"),
            ("01.02.2026", "1.2.2026"),
        ] {
            assert!(!surely_differs(read, wrote), "{read} и {wrote}");
        }
        for (read, wrote) in [
            ("100", "99999"),
            ("3 cm", "4 cm"),
            ("Arial", "Calibri"),
            ("12 pt", "14"),
            ("100%", "150"),
            ("1,5", "15"),
        ] {
            assert!(surely_differs(read, wrote), "{read} и {wrote}");
        }
    }

    #[test]
    fn values_compare_as_numbers() {
        assert!(same_value("3,00 cm", "3 cm"));
        assert!(same_value("1.5\"", "1,5"));
        assert!(!same_value("3 cm", "4 cm"));
        assert!(!same_value("abc", "abd"));
        assert!(!same_value("xyz 3", "abc 3"));
        assert!(same_value("5 000,00", "5000"));
        for (read, wrote) in [
            ("5 000,00", "5"),
            ("1,000", "1"),
            ("2 cm", "2\""),
            ("50 pt", "50%"),
            ("3 x 4", "34"),
            ("\u{2212}5", "5"),
        ] {
            assert!(!same_value(read, wrote), "{read} и {wrote}");
        }
    }

    #[test]
    fn without_anchor_only_a_clear_winner_is_taken() {
        let q = UiQuery::new("New Slide", None);
        let hidden = el("New Slide", UiRole::Button, None);
        let shown = el("New Slide", UiRole::Button, Some((50, 300, 120, 360)));
        let mut off = el("New Slide", UiRole::Button, Some((60, 300, 120, 360)));
        off.enabled = false;
        let got = clear_winner(&q, vec![hidden, off, shown.clone()], |_| true);
        assert_eq!(got.and_then(|e| e.rect).map(|r| r.left), Some(50));
        // Две равные в разных местах: сам не выбирает.
        let other = el("New Slide", UiRole::Button, Some((900, 700, 970, 760)));
        assert!(clear_winner(&q, vec![shown, other], |_| true).is_none());
    }
}
