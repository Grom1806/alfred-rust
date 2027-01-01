//! Слова просьбы о самом окне: побольше, сверни, вправо, на второй экран, поверх остальных. И об
//! отсчёте в нём: останови, продолжи, сбрось.
//!
//! Это не готовые фразы, а то, что значит каждое слово. Встретилось незнакомое: просьба о чём-то
//! ещё, и её целиком понимает мозг.

use alfred_domain::Target;

use super::{NamedWindow, words};
use crate::normalize::eq_fold;

/// Что значит слово в просьбе о самом окне.
#[derive(Clone, Copy)]
enum Sense {
    /// Само ничего не просит: «сделай», «чуть», «в».
    Beside,
    Size(&'static str),
    /// Сторона экрана: поперёк, вверх-вниз или середина.
    Side(usize, &'static str),
    /// Который экран: без слова «экран» это о чём-то другом.
    Which(&'static str),
    Screen,
    /// «Обычный» говорит о размере только рядом с этим словом, а так и о виде.
    Sized,
    /// Дело без подробностей, уже так, как его ждёт окно.
    Whole(&'static str),
}

const LOW: &str = r#""low":true"#;
/// С таких слов просьбу начинают. Без них «вправо» и «больше» могут быть о чём угодно.
const LEADS: &[(Sense, &str)] = &[
    (
        Sense::Beside,
        "сделай сделайте подвинь подвиньте передвинь передвиньте сдвинь сдвиньте отодвинь перенеси \
         перенесите перемести переместите перекинь кинь переставь поставь поставьте помести \
         размести расположи прижми держи держите выведи выведите убери уберите верни верните пусть",
    ),
    (Sense::Size("more"), "увеличь увеличьте увеличить побольше"),
    (Sense::Size("less"), "уменьши уменьшите уменьшить поменьше"),
    (
        Sense::Size("full"),
        "разверни разверните развернуть растяни",
    ),
    (Sense::Whole(LOW), "сверни сверните свернуть"),
    (Sense::Whole(r#""pin":true"#), "закрепи закрепите закрепить"),
    (
        Sense::Whole(r#""pin":false"#),
        "открепи открепите открепить",
    ),
];
const DETAILS: &[(Sense, &str)] = &[
    (
        Sense::Beside,
        "в во на к ко по с со из и мне пожалуйста чуть немного чуток слегка еще сейчас теперь будет \
         стоит угол углу край краю часть части сторону стороне половину половине экрана монитора \
         дисплея остальных других всех всего окон программ",
    ),
    (Sense::Size("more"), "больше крупнее покрупнее"),
    (Sense::Size("less"), "меньше мельче помельче"),
    (
        Sense::Size("usual"),
        "обычный обычного обычным прежний прежнего прежним",
    ),
    (Sense::Sized, "размер размера размером"),
    (
        Sense::Side(0, "left"),
        "влево налево слева левый левом левую левой левому",
    ),
    (
        Sense::Side(0, "right"),
        "вправо направо справа правый правом правую правой правому",
    ),
    (
        Sense::Side(1, "top"),
        "вверх наверх наверху вверху сверху верхний верхнем верхнюю верхней верхнему",
    ),
    (
        Sense::Side(1, "bottom"),
        "вниз внизу снизу нижний нижнем нижнюю нижней нижнему",
    ),
    (
        Sense::Side(2, "center"),
        "центр центру центре середину середине посередине посреди",
    ),
    (Sense::Which("second"), "второй втором"),
    (
        Sense::Which("main"),
        "первый первом главный главном основной основном",
    ),
    (
        Sense::Which("other"),
        "другой другом соседний соседнем следующий следующем",
    ),
    (Sense::Which("full"), "весь полный"),
    (
        Sense::Screen,
        "экран экране монитор мониторе дисплей дисплее",
    ),
    (Sense::Whole(r#""pin":true"#), "поверх"),
    (Sense::Whole(r#""front":true"#), "вперед"),
];

pub(super) fn has(list: &str, word: &str) -> bool {
    list.split(' ').any(|known| eq_fold(word, known))
}

fn sense_of(word: &str, list: &[(Sense, &str)]) -> Option<Sense> {
    let known = list.iter().find(|(_, forms)| has(forms, word));
    known.map(|(sense, _)| *sense)
}

/// Начинают ли этим словом просьбу об окне.
pub(super) fn begins(word: &str) -> bool {
    sense_of(word, LEADS).is_some()
}

/// Дела с самим окном, как их ждёт оно само (`alfred-panes/src/deed.rs`). `None`: в просьбе есть хоть
/// одно слово не об этом или она противоречит себе.
pub(super) fn deeds_of(words: &[&str], is_window: impl Fn(&str) -> bool) -> Option<Target> {
    let (mut size, mut which, mut whole) = (None, None, None);
    let mut sides = [None; 3];
    let (mut on_screen, mut is_sized) = (false, false);
    for word in words.iter().filter(|word| !is_window(word)) {
        let (slot, value) = match sense_of(word, LEADS).or_else(|| sense_of(word, DETAILS))? {
            Sense::Beside => continue,
            Sense::Screen => {
                on_screen = true;
                continue;
            }
            Sense::Sized => {
                is_sized = true;
                continue;
            }
            Sense::Size(value) => (&mut size, value),
            Sense::Side(at, value) => (sides.get_mut(at)?, value),
            Sense::Which(value) => (&mut which, value),
            Sense::Whole(value) => (&mut whole, value),
        };
        if slot.replace(value).is_some_and(|was| was != value) {
            return None;
        }
    }
    let edges: Vec<&str> = sides.into_iter().flatten().collect();
    let place = match (which, on_screen, edges.is_empty()) {
        (None, false, _) => edges.join(" "),
        // «Разверни на весь экран».
        (Some("full"), true, true) if matches!(size, None | Some("full")) => {
            size = Some("full");
            String::new()
        }
        (Some(which), true, true) if which != "full" => format!("{which} screen"),
        // «На правый экран», «второе слева»: которое это, видно только глазами.
        _ => return None,
    };
    if size == Some("usual") && !is_sized {
        return None;
    }
    let mut deeds: Vec<String> = Vec::new();
    deeds.extend(size.map(|size| format!(r#""size":"{size}""#)));
    deeds.extend((!place.is_empty()).then(|| format!(r#""move":"{place}""#)));
    if whole == Some(LOW) && !deeds.is_empty() {
        return None;
    }
    deeds.extend(whole.map(str::to_owned));
    (!deeds.is_empty()).then(|| Target::new(&format!("{{{}}}", deeds.join(","))))
}

/// Что сделать с отсчётом, который идёт в окне: «останови таймер», «поставь на паузу».
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CountAsk {
    /// Назван ли сам отсчёт и который: `timer`, `watch`.
    pub kind: Option<&'static str>,
    /// Дело, как его ждёт окно.
    pub deeds: &'static str,
}

impl NamedWindow {
    /// Просьба об отсчёте. Таймеры есть и у самого Альфреда, поэтому и здесь решает вызывающий.
    #[must_use]
    pub fn count(phrase: &str) -> Option<CountAsk> {
        const STOP: &str = "останови остановите остановить приостанови пауза паузу";
        const GO: &str = "запусти запустите запустить продолжи продолжай продолжить возобнови";
        const RESET: &str = "сбрось сбросьте сбросить обнули обнулить заново сначала";
        const NAMED: &str = "выключи отключи отмени включи пусти";
        const NEAR: &str =
            "на с поставь поставьте начни его это отсчет время мне пожалуйста и мой свой";
        let low = phrase.to_lowercase().replace('ё', "е");
        let mut kind = None;
        let (mut goes, mut resets, mut must_name) = (None, false, false);
        for word in words(&low) {
            let go = match word {
                _ if word.starts_with("таймер") => {
                    kind = Some("timer");
                    continue;
                }
                _ if word.starts_with("секундомер") => {
                    kind = Some("watch");
                    continue;
                }
                _ if has(NEAR, word) => continue,
                _ if has(RESET, word) => {
                    resets = true;
                    continue;
                }
                _ if has(STOP, word) => false,
                _ if has(GO, word) => true,
                _ if has(NAMED, word) => {
                    must_name = true;
                    matches!(word, "включи" | "пусти")
                }
                _ => return None,
            };
            if goes.replace(go).is_some_and(|was| was != go) {
                return None;
            }
        }
        let deeds = match (resets, goes) {
            (true, None) => r#""reset":true"#,
            (true, Some(true)) => r#""reset":true,"go":true"#,
            (true, Some(false)) => r#""reset":true,"go":false"#,
            (false, Some(true)) => r#""go":true"#,
            (false, Some(false)) => r#""go":false"#,
            (false, None) => return None,
        };
        (kind.is_some() || !must_name).then_some(CountAsk { kind, deeds })
    }
}
