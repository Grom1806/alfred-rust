//! Последний путь нажатия: у кнопки нет ни имени, ни подсказки, и карта её не знает — тогда
//! надпись ищется на самом окне распознаванием текста.
//!
//! Жмётся только обратимое, только в окне впереди, только если надпись совпала целиком и такая
//! одна и стоит не на листе и не в тексте. Личные программы и окна не снимаются. «Сделано» — лишь
//! когда окно после нажатия изменилось в стороне от самой надписи. Распознанный текст никуда не пишется.

use alfred_desktop::{
    Desktop, TextLine, UiElement, UiHands, UiQuery, UiRect, UiRole, WindowEyes, WindowFrame,
    normalize,
};
use alfred_domain::{
    ActionOutcome, ActionRequest, Origin, Proof, Reversibility, WindowRef, command_risk,
    found_risk, kept_out, starts_word,
};

use crate::hands::{asks, asks_in, done, vet_game};
use crate::look_press::vet_under;
use crate::numbered::{MOST, confirmed, label, near};
use crate::question::{AGREE, DENY, LOST, ONWARD, UNSAVED, only_words, taken};
use crate::{CancelToken, Clock, Executor, IntentLog, controls};

/// Зазор между словами больше стольких десятых высоты слова — это уже соседняя кнопка.
const GAP_TENTHS: i32 = 9;
/// Изменившихся точек вдали от надписи меньше — окно не отозвалось.
const CHANGED_MIN: usize = 400;
/// Нажимаемых элементов меньше: своих кнопок программа не называет, видна одна рамка окна с её
/// «Свернуть» и «Закрыть».
pub const FEW_CONTROLS: usize = 6;

/// Надпись, найденная на снимке окна: до нажатия.
pub(crate) struct Found {
    before: WindowFrame,
    spot: UiRect,
    /// Центр надписи на экране.
    pub(crate) point: (i32, i32),
    /// Элементы окна на момент поиска.
    pub(crate) elements: Vec<UiElement>,
}

impl Found {
    /// Точка, названная мозгом по снимку: вокруг неё окно должно отозваться.
    pub(crate) fn at(before: WindowFrame, point: (i32, i32), elements: Vec<UiElement>) -> Self {
        const NEAR: i32 = 12;
        Self {
            before,
            spot: UiRect {
                left: point.0 - NEAR,
                top: point.1 - NEAR,
                right: point.0 + NEAR,
                bottom: point.1 + NEAR,
            },
            point,
            elements,
        }
    }

    /// Есть ли у места имя: прочитанная на нём надпись или элемент размером с него. Отказ: надпись
    /// опаснее просьбы.
    pub(crate) fn read<D: Desktop, C: Clock, L: IntentLog>(
        &self,
        ex: &Executor<D, C, L>,
        req: &ActionRequest,
        hands: &dyn UiHands,
        window: WindowRef,
    ) -> Result<bool, ActionOutcome> {
        let Some(eyes) = ex.eyes.as_deref() else {
            return Ok(false);
        };
        let (text, has_name) = label(eyes, &self.before, self.spot, false);
        if found_risk(&text, false) > req.kind.reversibility() {
            return Err(crate::ui_ops::risky());
        }
        let under = vet_under(req, &self.elements, self.point)?;
        let names = under
            .iter()
            .filter(|e| !e.name.trim().is_empty() && e.rect.is_some_and(|r| near(r, self.spot)))
            .fold(String::new(), |all, e| all + &e.name + " ");
        let said = text + &names;
        crate::hands::seen_not_wider(req, &said)?;
        // «ОК» под «Удалить файл?» само по себе безобидно: на что оно соглашается, говорит вопрос.
        crate::question::vet(ex, req, hands, window, &said)?;
        if own_question(eyes, &self.before, &self.elements, &said) {
            return Err(crate::ui_ops::risky());
        }
        Ok(has_name || !names.is_empty())
    }
}

/// Найти надпись `target` на окне. `None`: этот путь не годится, ничего не тронуто.
pub(crate) fn locate<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    hands: &dyn UiHands,
    window: WindowRef,
    target: &str,
    cancel: &CancelToken,
) -> Option<Found> {
    let eyes = ex.eyes.as_ref()?;
    // «Нажми Очистить» от самого хозяина: кнопку назвал он, а где нужно «да», защита уже спросила.
    let named = matches!(req.origin, Origin::Owner { .. });
    if (command_risk(target) != Reversibility::Reversible && !named) || cancel.is_cancelled() {
        return None;
    }
    if !ex.capture_allowed(window) || ex.desktop.foreground().ok().flatten() != Some(window) {
        return None;
    }
    let before = eyes.frame(window)?;
    let words = eyes.words(&before, before.rect);
    // «Да» под «Удалить файл?» само по себе безобидно: в вопросе смотрим на все слова.
    if asks(&ex.desktop, hands)
        && words
            .iter()
            .any(|w| command_risk(&w.text) != Reversibility::Reversible)
    {
        return None;
    }
    let spot = only_label(words, target)?;
    let point = (
        i32::midpoint(spot.left, spot.right),
        i32::midpoint(spot.top, spot.bottom),
    );
    let elements = hands.find(window, &UiQuery::new("", None)).ok()?;
    if own_question(eyes.as_ref(), &before, &elements, target) {
        return None;
    }
    if on_sheet(point, &before, &elements) || cancel.is_cancelled() {
        return None;
    }
    Some(Found {
        before,
        spot,
        point,
        elements,
    })
}

/// Нажать найденное место без кнопки UIA: сначала сообщением окну, курсор хозяина стоит. Окно не
/// изменилось ни одной точкой: настоящей мышью, самой последней ступенью (слово хозяина 22.12).
/// Изменилось хоть что-то: второго нажатия нет. `None`: не вышло начать, ничего не тронуто.
pub(crate) fn mouse<D: Desktop, C: Clock, L: IntentLog>(
    ex: &Executor<D, C, L>,
    req: &ActionRequest,
    hands: &dyn UiHands,
    window: WindowRef,
    found: &Found,
    cancel: &CancelToken,
) -> Option<ActionOutcome> {
    let eyes = ex.eyes.as_ref()?;
    if cancel.is_cancelled() {
        return None;
    }
    // Координаты сняты давно (картинка и мозг шли секунды): окно, вопрос программы и кадр
    // проверяются заново, иначе щелчок попал бы в другое окно.
    if !ex.picture_allowed(window)
        || !ex.aimed().is_ok_and(|w| w == window)
        || asks_in(&ex.desktop, hands, window)
    {
        return None;
    }
    if let Err(refusal) = vet_game(ex, window) {
        return Some(refusal);
    }
    let now = eyes.frame(window)?;
    if !crate::look_press::same_picture(&found.before, &now) || ex.log.begin(req).is_err() {
        return None;
    }
    let sent = || done(&ex.desktop, window, Proof::Dispatched);
    let check = |outcome| confirmed(ex, eyes, window, &now, found.spot, outcome);
    let mut outcome = ActionOutcome::Unknown;
    let mut untouched = true;
    if hands.tap(window, found.point).is_ok() {
        outcome = check(sent());
        untouched = !outcome.is_success()
            && ex.picture_allowed(window)
            && ex.aimed().is_ok_and(|w| w == window)
            && !asks_in(&ex.desktop, hands, window)
            && eyes.frame(window).is_some_and(|after| after == now);
    }
    if untouched && !cancel.is_cancelled() {
        outcome = match hands.drag(window, &[found.point], &|| cancel.is_cancelled()) {
            Ok(()) => check(sent()),
            Err(_) => ActionOutcome::Unknown,
        };
    }
    ex.log.finish(req.id, &outcome);
    Some(outcome)
}

/// Точка на листе или в тексте: щелчок там сдвинул бы курсор или снял выделение.
pub(crate) fn on_sheet(point: (i32, i32), frame: &WindowFrame, elements: &[UiElement]) -> bool {
    sheets(frame, elements)
        .into_iter()
        .any(|r| point.0 >= r.left && point.0 < r.right && point.1 >= r.top && point.1 < r.bottom)
}

/// Лист, документ и поля окна. Программа, почти не называющая кнопок, не говорит, где лист: тогда
/// он там, где и на картинке ничего нет.
pub(crate) fn sheets(frame: &WindowFrame, elements: &[UiElement]) -> Vec<UiRect> {
    let mut busy = controls(elements);
    if silent(elements) {
        busy.extend(alfred_sight::spots(frame, &[], MOST));
    }
    elements
        .iter()
        .filter(|e| matches!(e.role, UiRole::Document | UiRole::Edit))
        .filter_map(|e| e.rect)
        .chain(alfred_sight::canvas_area(frame.rect, &busy))
        .collect()
}

/// Программа назвала почти одну рамку окна.
pub(crate) fn silent(elements: &[UiElement]) -> bool {
    let named = |e: &&UiElement| {
        e.enabled && e.rect.is_some() && e.patterns.intersects(crate::look_press::pressable())
    };
    elements.iter().filter(named).count() < FEW_CONTROLS
}

/// Отказ от вопроса без последствий: единственное, что под вопросом можно нажать.
const CANCEL: &[&str] = &["отмена", "cancel", "abbrechen"];
/// Начала слов, которыми работу выбрасывают, вдобавок к общему списку опасных команд.
const DROP: &[&str] = &["отброс", "отбрас", "выброс", "выбрас"];

/// Есть ли в подписи слово из `list`.
fn has_word(text: &str, list: &[&str]) -> bool {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .any(|w| list.contains(&w))
}

/// Отвечает ли подпись `label` на вопрос, который программа нарисовала сама. Такого вопроса не
/// видит ни Windows, ни UI Automation, поэтому в окне без названных кнопок читаются все надписи.
pub(crate) fn own_question(
    eyes: &dyn WindowEyes,
    frame: &WindowFrame,
    elements: &[UiElement],
    label: &str,
) -> bool {
    silent(elements) && answers(&labels(eyes.words(frame, frame.rect)), label)
}

/// Закрыта ли `label` надписями окна `lines`:
/// - видна «Отмена» или «Нет»: это вопрос, нажать можно только «Отмена»;
/// - «Нет» и «Не сохранять» закрыты всегда;
/// - согласие закрыто при опасной надписи, словах о потере, любом «?» и среди одних ответов;
/// - опасная команда («Заменить», «Очистить») закрыта при вопросе, словах о потере и среди одних
///   ответов: рядом с другими командами это обычная кнопка программы.
fn answers(lines: &[(UiRect, String)], label: &str) -> bool {
    if only_words(label, &[CANCEL]) {
        return false;
    }
    let choice = |text: &str| {
        has_word(text, CANCEL) || (has_word(text, DENY) && only_words(text, &[AGREE, DENY]))
    };
    let low = label.to_lowercase().replace('’', "'");
    if choice(label)
        || UNSAVED.iter().any(|w| low.contains(w))
        || lines.iter().any(|(_, text)| choice(text))
    {
        return true;
    }
    let risky = |text: &str| command_risk(text) != Reversibility::Reversible;
    let onward = only_words(label, &[ONWARD])
        && lines
            .iter()
            .any(|(_, text)| risky(text) || starts_word(text, LOST));
    let agrees = has_word(label, AGREE) || onward;
    let loses = |text: &str| kept_out(text) || starts_word(text, DROP);
    let drops = loses(label);
    if !(agrees || drops) {
        return false;
    }
    // Одинокий «?» в окне это кнопка справки; согласию мешает и он, команде программы нет.
    let asked = |text: &str| {
        text.contains('?') && (agrees || text.contains(char::is_alphabetic)) || taken(text)
    };
    let danger = |text: &str| agrees && risky(text);
    let answer =
        |text: &str| text.trim().is_empty() || has_word(text, AGREE) || (drops && loses(text));
    lines
        .iter()
        .any(|(_, text)| asked(text) || danger(text) || starts_word(text, LOST))
        || lines.iter().all(|(_, text)| answer(text))
}

/// Место единственной подписи, равной `target`. Ноль или несколько — `None`.
fn only_label(words: Vec<TextLine>, target: &str) -> Option<UiRect> {
    let want = normalize(target);
    if want.is_empty() {
        return None;
    }
    let mut hits = labels(words)
        .into_iter()
        .filter(|(_, text)| normalize(text) == want);
    let first = hits.next()?;
    hits.next().is_none().then_some(first.0)
}

/// Слова в подписи: соседние по строке склеиваются, далёкие остаются разными кнопками.
pub(crate) fn labels(mut words: Vec<TextLine>) -> Vec<(UiRect, String)> {
    words.sort_by_key(|w| w.rect.left);
    let mut out: Vec<(UiRect, String)> = Vec::new();
    for w in words {
        let r = w.rect;
        let gap = (r.bottom - r.top) * GAP_TENTHS / 10;
        let near = out.iter_mut().find(|(a, _)| {
            let mid = i32::midpoint(r.top, r.bottom);
            a.top <= mid && mid <= a.bottom && r.left - a.right <= gap
        });
        match near {
            Some((a, text)) => {
                a.right = a.right.max(r.right);
                a.top = a.top.min(r.top);
                a.bottom = a.bottom.max(r.bottom);
                text.push(' ');
                text.push_str(&w.text);
            }
            None => out.push((r, w.text.into())),
        }
    }
    out
}

/// Изменилось ли окно в стороне от надписи (подсветка под курсором не в счёт).
pub(crate) fn changed(before: &WindowFrame, after: &WindowFrame, spot: UiRect) -> bool {
    if before.rect != after.rect || before.width != after.width {
        return true;
    }
    if before.bgrx.len() != after.bgrx.len() || before.width == 0 {
        return true;
    }
    let pad = (spot.bottom - spot.top).max(8) * 2;
    let skip = |x: i32, y: i32| {
        x >= spot.left - pad && x < spot.right + pad && y >= spot.top - pad && y < spot.bottom + pad
    };
    let pixels = before.bgrx.as_chunks::<4>().0.iter();
    let differs = pixels
        .zip(after.bgrx.as_chunks::<4>().0)
        .enumerate()
        .filter(|(_, (a, b))| a[..3] != b[..3])
        .filter(|(i, _)| {
            let x = before.rect.left + i32::try_from(i % before.width).unwrap_or(0);
            let y = before.rect.top + i32::try_from(i / before.width).unwrap_or(0);
            !skip(x, y)
        });
    differs.take(CHANGED_MIN).count() == CHANGED_MIN
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(text: &str, left: i32, top: i32) -> TextLine {
        TextLine {
            rect: UiRect {
                left,
                top,
                right: left + 30,
                bottom: top + 10,
            },
            text: text.into(),
        }
    }

    #[test]
    fn only_a_whole_single_label_is_pressed() {
        let toolbar = vec![
            word("Сохранить", 0, 0),
            word("как", 35, 0),
            word("Вырезать", 200, 0),
        ];
        assert!(only_label(toolbar.clone(), "Сохранить").is_none());
        let hit = only_label(toolbar.clone(), "сохранить как").map(|r| (r.left, r.right));
        assert_eq!(hit, Some((0, 65)));
        assert!(only_label(toolbar, "Вырезать").is_some());
        let twice = vec![word("Открыть", 0, 0), word("Открыть", 0, 100)];
        assert!(only_label(twice, "Открыть").is_none());
    }

    #[test]
    fn a_word_on_the_sheet_or_in_a_field_is_not_a_button() {
        let rect = |left, top, right, bottom| UiRect {
            left,
            top,
            right,
            bottom,
        };
        let element = |role, at| {
            let mut e = UiElement::new(Box::new([1]), "", role, true);
            e.rect = Some(at);
            e
        };
        let window = rect(0, 0, 1000, 800);
        let ribbon = element(UiRole::Button, rect(0, 0, 1000, 200));
        let field = element(UiRole::Edit, rect(800, 40, 900, 60));
        let elements = [ribbon, field];
        let window = WindowFrame {
            rect: window,
            width: 1000,
            bgrx: vec![255; 1000 * 800 * 4],
        };
        assert!(on_sheet((500, 500), &window, &elements));
        assert!(on_sheet((850, 50), &window, &elements));
        assert!(!on_sheet((100, 50), &window, &elements));
    }

    #[test]
    fn hover_near_the_label_is_not_a_reaction() {
        let frame = WindowFrame {
            rect: UiRect {
                left: 0,
                top: 0,
                right: 200,
                bottom: 200,
            },
            width: 200,
            bgrx: vec![0; 200 * 200 * 4],
        };
        let spot = word("x", 10, 10).rect;
        let paint = |x0: usize, y0: usize, side: usize| {
            let mut after = frame.clone();
            for y in y0..y0 + side {
                for x in x0..x0 + side {
                    after.bgrx[(y * 200 + x) * 4] = 255;
                }
            }
            after
        };
        assert!(!changed(&frame, &paint(10, 10, 25), spot));
        assert!(changed(&frame, &paint(120, 120, 25), spot));
    }
}
