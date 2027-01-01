//! Нажатие по тексту: карта сайта, живой поиск, выученный путь и разбор ответа скрипта.

use std::time::Duration;

use alfred_domain::{RISKY_FOUND, Reversibility, command_risk, found_on_site};

use crate::driver::Driver;
use crate::error::WebError;
use crate::scripts;
use crate::sites::Want;

/// Сколько раз и с какой паузой ждём появления шага выученного пути (меню раскрывается).
const REPLAY_TRIES: u32 = 5;

/// Среди стольких подписей страницы ищется названная не точно.
const MAX_LABELS: usize = 400;

const REPLAY_STEP: Duration = Duration::from_millis(40);

/// Нажатие: сначала по карте сайта (один вызов с проверкой на странице), иначе живой поиск.
pub(super) fn click_core<D: Driver + ?Sized>(
    d: &mut D,
    target: &str,
    url: &str,
    text: &str,
    limit: Reversibility,
) -> Result<(), WebError> {
    if let Some(hit) = d.sites().lookup(url, text, Want::Click) {
        if found_on_site(&hit.name, hit.link) > limit {
            return Err(WebError::Refused(RISKY_FOUND));
        }
        match interpret(&d.eval_pressed(target, &scripts::click_mapped(&hit.sel, &hit.name))?) {
            Ok(()) => return Ok(()),
            // Страница изменилась: карта устарела, этот элемент забываем.
            Err(WebError::ElementNotFound) => d.sites().forget(url, &hit.sel),
            Err(e) => return Err(e),
        }
    }
    let answer = d.eval_pressed(target, &scripts::click_text(text))?;
    // Подошла лишь часть подписи: страница ничего не нажала, а вернула подпись целиком.
    let Some((link, label)) = answer
        .strip_prefix("link:")
        .map(|l| (true, l))
        .or_else(|| answer.strip_prefix("button:").map(|l| (false, l)))
    else {
        return interpret(&answer);
    };
    if found_on_site(label, link) > limit {
        return Err(WebError::Refused(RISKY_FOUND));
    }
    interpret(&d.eval_pressed(target, &scripts::click_text(label))?)
}

/// Подписи страницы: подошли ли они к `text`, сколько их всего и первые `most`.
pub(super) fn labels<D: Driver + ?Sized>(
    d: &mut D,
    target: &str,
    text: &str,
    most: usize,
) -> Result<(bool, usize, Vec<String>), WebError> {
    let raw = d.eval(target, &scripts::pressable(text, most))?;
    serde_json::from_str(&raw).map_err(|_| WebError::Protocol("подписи"))
}

/// Подпись названа не точно: в ней стоят все слова просьбы, пусть в другом падеже, другими буквами
/// и в другом порядке. Подпись без лишних слов берётся первой; две разные это вопрос, какая из них.
/// Опасное по похожей подписи не нажимается.
pub(super) fn by_words<D: Driver + ?Sized>(
    d: &mut D,
    target: &str,
    url: &str,
    text: &str,
    limit: Reversibility,
) -> Result<(), WebError> {
    if command_risk(text) != Reversibility::Reversible {
        return Err(WebError::ElementNotFound);
    }
    let Ok((false, _, names)) = labels(d, target, text, MAX_LABELS) else {
        return Err(WebError::ElementNotFound);
    };
    // Ссылка это или кнопка, по подписи не видно, поэтому у подписи с лишними словами должно быть
    // названо первое: «заказы» это не «Отменить заказ».
    let begun = |name: &str| {
        name.split_whitespace()
            .find(|w| w.chars().any(char::is_alphanumeric))
            .is_some_and(|w| alfred_fuzzy::says(w, text).is_some())
    };
    let fit =
        |name: &String| alfred_fuzzy::says(text, name).filter(|extra| *extra == 0 || begun(name));
    let least = names.iter().filter_map(fit).min();
    let hits: Vec<&String> = match least {
        Some(0) => names.iter().filter(|n| fit(n) == Some(0)).collect(),
        _ => names.iter().filter(|n| fit(n).is_some()).collect(),
    };
    match hits.as_slice() {
        [] => Err(WebError::ElementNotFound),
        [one] => click_core(d, target, url, one, limit),
        many => Err(WebError::Ambiguous(many.len())),
    }
}

/// Шаги выученного пути. Меню раскрывается не мгновенно: следующий шаг пробуем несколько раз.
pub(super) fn replay<D: Driver + ?Sized>(
    d: &mut D,
    target: &str,
    url: &str,
    steps: &[Box<str>],
    last: &str,
    limit: Reversibility,
) -> Result<(), WebError> {
    for text in steps.iter().map(|s| &**s).chain(std::iter::once(last)) {
        let mut tries = 0;
        loop {
            match click_core(d, target, url, text, limit) {
                Err(WebError::ElementNotFound) if tries < REPLAY_TRIES => {
                    tries += 1;
                    std::thread::sleep(REPLAY_STEP);
                }
                other => {
                    other?;
                    break;
                }
            }
        }
    }
    Ok(())
}

/// Ответ скриптов нажатия и ввода.
pub(super) fn interpret(answer: &str) -> Result<(), WebError> {
    match answer {
        "ok" => Ok(()),
        "none" => Err(WebError::ElementNotFound),
        "unsafe" => Err(WebError::Refused("небезопасный элемент")),
        "disabled" => Err(WebError::Disabled),
        "unset" => Err(WebError::Refused("поле не приняло такое значение")),
        other => match other
            .strip_prefix("ambiguous:")
            .and_then(|n| n.parse().ok())
        {
            Some(n) => Err(WebError::Ambiguous(n)),
            None => Err(WebError::Protocol("ответ скрипта")),
        },
    }
}
