//! Окно впереди в живой фразе: «сверни окно», «разверни», «закрой это окно», «окно влево»,
//! «перенеси окно на второй экран». Программа не названа: речь о том окне, что сейчас впереди.
//!
//! Разбор по смыслу слов: глагол (точный, свернуть и развернуть ещё и по звучанию) и слова
//! вокруг него. Любое незнакомое слово («сверни хром», «закрой все окна», «закрой вкладку»)
//! отказывает разбору целиком: это другая просьба, её разбирают другие части.
//!
//! Теми же словами называют место окна, которое только открывают: «открой телеграм на втором экране».

use alfred_domain::{ActionKind, FrontOp};
use alfred_fuzzy::VerbId;

use super::Parser;
use super::several::BETWEEN;
use crate::Parsed;
use crate::command::strip_ka;
use crate::compound;
use crate::normalize::{eq_fold, trim_edges};

/// Больше слов после глагола окну не нужно.
const MAX_WORDS: usize = 8;
/// Слова про окно: без них «закрой» и «верни» ничего не значат.
const WINDOW: &[&str] = &[
    "окно",
    "окну",
    "окошко",
    "окошка",
    "программу",
    "приложение",
];
/// Слова, которые ничего не меняют: «сверни мне это окно пожалуйста», «разверни на весь экран».
const NEUTRAL: &[&str] = &[
    "мне",
    "пожалуйста",
    "это",
    "эту",
    "его",
    "текущее",
    "текущую",
    "активное",
    "активную",
    "переднее",
    "переднюю",
    "окно",
    "окошко",
    "программу",
    "приложение",
    "на",
    "в",
    "во",
    "весь",
    "экран",
    "обратно",
    "сейчас",
    "пока",
    "краю",
    "край",
    "стороне",
    "сторону",
    "половину",
    "половине",
    "к",
];
const LEFT: &[&str] = &[
    "влево",
    "налево",
    "слева",
    "левому",
    "левой",
    "левую",
    "левый",
    "левое",
];
const RIGHT: &[&str] = &[
    "вправо",
    "направо",
    "справа",
    "правому",
    "правой",
    "правую",
    "правый",
    "правое",
];
/// Какой экран назван прямо; вместе с «экран/монитор/дисплей».
const SECOND: &[&str] = &[
    "второй",
    "второе",
    "втором",
    "дополнительный",
    "дополнительном",
];
const MAIN: &[&str] = &[
    "первый",
    "первое",
    "первом",
    "основной",
    "основном",
    "главный",
    "главном",
];
/// Экран назван от того, где окно стоит.
const OTHER: &[&str] = &[
    "другой",
    "другое",
    "другом",
    "соседний",
    "соседнем",
    "следующий",
    "следующем",
];
const SCREEN: &[&str] = &[
    "экран",
    "экрана",
    "экране",
    "монитор",
    "монитора",
    "мониторе",
    "дисплей",
    "дисплея",
    "дисплее",
];
/// «Правая половина экрана»: сторона этого экрана, а не другой экран.
const OF_SCREEN: &[&str] = &["экрана", "монитора", "дисплея"];
const SMALLER: &[&str] = &["поменьше", "меньше"];
const LARGER: &[&str] = &["побольше", "больше"];
const BESIDE: &[&str] = &["рядом"];
/// Рядом стоят два окна, а размер меняют одному.
const BOTH: &[&str] = &["окна", "два", "оба", "эти", "друг", "с", "другом"];
const LITTLE: &[&str] = &["чуть", "немного", "чуток", "еще"];
/// Глаголы «поставь окно …».
const PLACE_VERBS: &[&str] = &[
    "прижми",
    "прижать",
    "поставь",
    "поставьте",
    "перенеси",
    "перенесите",
    "перемести",
    "переместить",
    "сдвинь",
    "отодвинь",
    "закрепи",
    "кинь",
    "отправь",
    "сделай",
    "поменяй",
];
/// «Раскрой хром на весь экран»: без места это другое слово.
const UNFOLD: &[&str] = &["раскрой", "раскройте", "растяни", "растянуть"];
const MINIMIZE: &[&str] = &["сверни", "свернуть", "спрячь", "спрятать"];
const MAXIMIZE: &[&str] = &["разверни", "развернуть", "увеличь", "увеличить"];
const CLOSE: &[&str] = &["закрой", "закрыть", "закрывай"];
const SHRINK: &[&str] = &["уменьши", "уменьшить"];
const RESTORE: &[&str] = &["верни", "верните", "вернуть", "восстанови", "восстановить"];

fn is_in(w: &str, list: &[&str]) -> bool {
    list.iter().any(|l| eq_fold(w, l))
}

/// Какой глагол: операция, которую он задаёт сам, и уверенность слуха.
enum Lead {
    Op(FrontOp, f32),
    Place,
}

impl Parser {
    /// Разбирает просьбу об окне впереди. `None` — фраза не про него.
    pub(super) fn front_window<'a>(&mut self, text: &'a str) -> Option<Parsed<'a>> {
        self.spans.clear();
        for raw in text.split_whitespace() {
            let w = trim_edges(raw);
            if !w.is_empty() {
                let start = w.as_ptr() as usize - text.as_ptr() as usize;
                self.spans.push((start, start + w.len()));
            }
        }
        let mut i = 0;
        while i < self.spans.len().min(2) && self.is_noise(super::word(text, &self.spans[i])) {
            i += 1;
        }
        let verb = strip_ka(super::word(text, self.spans.get(i)?));
        let lead = self.lead(verb)?;
        let from = self.spans.get(i + 1).map_or(text.len(), |s| s.0);
        let (head, tail) = compound::split(&text[from..]);
        let words = words_of(crate::command::strip_polite(head));
        if words.len() > MAX_WORDS {
            return None;
        }
        let (op, confidence) = decide(&lead, verb, &words)?;
        let kind = ActionKind::FrontWindow { op };
        (confidence >= super::required_confidence(&kind)).then_some(Parsed {
            kind,
            tail: tail.filter(|t| !t.is_empty()),
            confidence,
        })
    }

    /// «Открой телеграм на втором экране», «открой ютуб слева»: сначала открыть, а место окна
    /// остаётся продолжением, его понимает [`window_place`]. Без места это должна быть целая
    /// просьба открыть, иначе `None`.
    pub(super) fn opened_at<'a>(&mut self, text: &'a str) -> Option<Parsed<'a>> {
        let (said, _) = compound::split(text);
        let words = words_of(said);
        // Первые два слова: глагол и то, что открыть.
        let at = (2..words.len()).find(|&i| place_at(text, &words[i..]).is_some())?;
        let from = words[at].as_ptr() as usize - text.as_ptr() as usize;
        let opening = self.parse_clause(trim_edges(&text[..from]))?;
        (opens_window(&opening.kind) && opening.tail.is_none()).then(|| Parsed {
            tail: Some(trim_edges(&text[from..])),
            ..opening
        })
    }

    /// «Перенеси хром на второй экран», «раскрой телеграм на весь экран», «хром справа»: место окна
    /// названной программы. Сначала программа показывается, а место остаётся продолжением, как в
    /// [`Self::opened_at`].
    pub(super) fn placed_app<'a>(&mut self, text: &'a str) -> Option<Parsed<'a>> {
        let (said, _) = compound::split(text);
        let words = words_of(said);
        let mut from = 0;
        while from < words.len().min(2)
            && (is_in(words[from], BETWEEN) || self.is_noise(words[from]))
        {
            from += 1;
        }
        let verb = strip_ka(words.get(from)?);
        let widens = is_in(verb, MAXIMIZE);
        if widens || is_in(verb, PLACE_VERBS) || is_in(verb, UNFOLD) {
            from += 1;
        }
        let (at, op) = (from + 1..words.len())
            .find_map(|i| place_at(text, &words[i..]).map(|(op, _)| (i, op)))?;
        // «Разверни хром на весь экран»: это одно действие, открывать ради него ничего не нужно.
        if widens && op == FrontOp::Maximize {
            return None;
        }
        // «Сделай курсор побольше», «сделай звук поменьше»: настройка, а не программа с таким именем.
        if matches!(op, FrontOp::Smaller | FrontOp::Larger) && self.setting(text).is_some() {
            return None;
        }
        let name = &words[from..at];
        // «Хром и калькулятор рядом»: сначала показать первую, а «калькулятор рядом» дальше.
        if op == FrontOp::Beside
            && let Some(and) = name.iter().position(|w| is_in(w, BETWEEN))
            && and > 0
            && and + 1 < name.len()
        {
            self.app_named(&name[and + 1..], super::MIN_CONFIDENCE_CLOSE)?;
            let app = self.app_named(&name[..and], super::MIN_CONFIDENCE_CLOSE)?;
            return Some(Parsed {
                kind: ActionKind::OpenApp { app },
                tail: Some(super::row::from_here(text, name[and + 1])),
                confidence: 1.0,
            });
        }
        let app = self.app_named(name, super::MIN_CONFIDENCE_CLOSE)?;
        Some(Parsed {
            kind: ActionKind::OpenApp { app },
            tail: Some(super::row::from_here(text, words[at])),
            confidence: 1.0,
        })
    }

    fn lead(&mut self, verb: &str) -> Option<Lead> {
        let exact = |op| Some(Lead::Op(op, 1.0));
        // «Окно влево», «окно на второй экран»: глагола нет, первое слово - само окно.
        if is_in(verb, WINDOW) || is_in(verb, BOTH) {
            return Some(Lead::Place);
        }
        if is_in(verb, MINIMIZE) {
            return exact(FrontOp::Minimize);
        }
        if is_in(verb, MAXIMIZE) {
            return exact(FrontOp::Maximize);
        }
        if is_in(verb, SHRINK) {
            return exact(FrontOp::Smaller);
        }
        if is_in(verb, CLOSE) {
            return exact(FrontOp::Close);
        }
        if is_in(verb, RESTORE) {
            return exact(FrontOp::Restore);
        }
        if is_in(verb, PLACE_VERBS) {
            return Some(Lead::Place);
        }
        // «Свирни», «р) развери»: свернуть и развернуть по звучанию; закрытие только точное.
        let (v, c) = self.verbs.verb(verb)?;
        match v {
            VerbId::MINIMIZE => Some(Lead::Op(FrontOp::Minimize, c)),
            VerbId::MAXIMIZE => Some(Lead::Op(FrontOp::Maximize, c)),
            _ => None,
        }
    }
}

pub(super) fn words_of(text: &str) -> Vec<&str> {
    text.split_whitespace()
        .map(trim_edges)
        .filter(|w| !w.is_empty())
        .collect()
}

/// Открывает ли действие окно, которому тут же можно назвать место. «Переключись на телеграм слева»
/// сюда не относится: там сказано, где окно стоит, а не куда его деть.
const fn opens_window(kind: &ActionKind) -> bool {
    matches!(
        kind,
        ActionKind::OpenApp { .. } | ActionKind::OpenSite { .. } | ActionKind::OpenFile { .. }
    )
}

/// Место окна, которое только что открыло действие `after`: «на втором экране», «слева», «перенеси
/// на второй экран», «на весь экран»; дальше может идти следующая просьба. Сказанное отдельно это не
/// команда: так отвечают и на вопрос, а «перенеси» бывает и о файле.
#[must_use]
pub fn window_place<'a>(after: &ActionKind, text: &'a str) -> Option<Parsed<'a>> {
    let (said, tail) = compound::split(text);
    let (place, next) = super::row::split_place(said);
    // «Слева, напиши привет и сохрани»: вторая просьба начинается раньше связки.
    let tail = next.map_or(tail, |n| Some(super::row::from_here(text, n)));
    let words = words_of(place);
    let moves = |w: &&&str| is_in(strip_ka(w), PLACE_VERBS) || is_in(strip_ka(w), MAXIMIZE);
    let from = usize::from(words.first().as_ref().is_some_and(moves));
    let (op, used) = place_at(text, &words[from..]).filter(|_| opens_window(after))?;
    // «Слева, а хром справа»: дальше о другом окне.
    let tail = words
        .get(from + used)
        .map_or(tail, |w| Some(super::row::from_here(text, w)));
    Some(Parsed {
        kind: ActionKind::FrontWindow { op },
        tail,
        confidence: 1.0,
    })
}

/// Место в начале `words` (это срезы `text`) и сколько слов оно заняло. Дальше конец фразы или
/// место другого окна: «слева, а хром справа», «слева хром справа».
fn place_at(text: &str, words: &[&str]) -> Option<(FrontOp, usize)> {
    let at = |w: &str| w.as_ptr() as usize - text.as_ptr() as usize;
    (1..=words.len().min(MAX_WORDS)).rev().find_map(|n| {
        let last = words[n - 1];
        let ends = words.get(n).is_none_or(|next| {
            is_in(next, BETWEEN)
                || text[at(last) + last.len()..at(next)].contains(',')
                || !is_in(next, &["на", "в", "во", "к"])
                    && (n + 1..words.len()).any(|k| place_of(&words[k..]).is_some())
        });
        let place = ends.then(|| place_of(&words[..n])).flatten()?;
        Some((place, n))
    })
}

/// Место одними словами о нём. `None`: есть незнакомое слово или названы два места сразу («слева на
/// втором экране»), одной командой такое не сделать.
fn place_of(words: &[&str]) -> Option<FrontOp> {
    if let Some(op) = size_of(words) {
        return Some(op);
    }
    let has = |list: &[&str]| words.iter().any(|w| is_in(w, list));
    let whole = has(&["весь"]) && has(SCREEN);
    let screen = words
        .windows(2)
        .any(|p| is_in(p[1], SCREEN) && screen_op(p[0]).is_some());
    let side = has(LEFT) || has(RIGHT);
    let lead = match (whole, screen, side) {
        (true, false, false) => Lead::Op(FrontOp::Maximize, 1.0),
        (false, true, false) | (false, false, true) => Lead::Place,
        _ => return None,
    };
    decide(&lead, "окно", words).map(|(op, _)| op)
}

/// «Поменьше», «чуть побольше», «рядом»: размер окна или сосед ему.
fn size_of(words: &[&str]) -> Option<FrontOp> {
    let has = |list: &[&str]| words.iter().any(|w| is_in(w, list));
    let known = [SMALLER, LARGER, BESIDE, LITTLE, NEUTRAL, BOTH];
    if !words.iter().all(|w| known.iter().any(|l| is_in(w, l))) {
        return None;
    }
    // «Сделай окна поменьше»: которое из них, не сказано.
    let one = !has(BOTH);
    match (has(SMALLER), has(LARGER), has(BESIDE)) {
        (true, false, false) if one => Some(FrontOp::Smaller),
        (false, true, false) if one => Some(FrontOp::Larger),
        (false, false, true) => Some(FrontOp::Beside),
        _ => None,
    }
}

/// Экран по его слову: «второй», «основной», «другой».
fn screen_op(w: &str) -> Option<FrontOp> {
    [
        (SECOND, FrontOp::SecondScreen),
        (MAIN, FrontOp::MainScreen),
        (OTHER, FrontOp::OtherScreen),
    ]
    .into_iter()
    .find_map(|(list, op)| is_in(w, list).then_some(op))
}

/// Операция по глаголу и словам после него. Незнакомое слово — отказ.
fn decide(lead: &Lead, verb: &str, words: &[&str]) -> Option<(FrontOp, f32)> {
    let window = words.iter().any(|w| is_in(w, WINDOW)) || is_in(verb, WINDOW);
    if matches!(lead, Lead::Place)
        && let Some(op) = size_of(words)
    {
        let both = is_in(verb, BOTH) || words.iter().any(|w| is_in(w, &BOTH[..1]));
        return (window || both && op == FrontOp::Beside).then_some((op, 1.0));
    }
    let left = words.iter().any(|w| is_in(w, LEFT));
    let right = words.iter().any(|w| is_in(w, RIGHT));
    // «Второй» считается экраном, только если стоит прямо перед словом «экран».
    let screen = words
        .windows(2)
        .filter(|p| is_in(p[1], SCREEN))
        .find_map(|p| screen_op(p[0]));
    let known = |w: &&str| {
        is_in(w, NEUTRAL)
            || is_in(w, LEFT)
            || is_in(w, RIGHT)
            || screen_op(w).is_some()
            || is_in(w, SCREEN)
    };
    if !words.iter().all(known) {
        return None;
    }
    // «Закрой другое окно», «сверни второе»: речь не об окне впереди. Слова о другом (второй,
    // другой...) годятся только вместе с экраном.
    let stray = words.iter().enumerate().any(|(i, w)| {
        screen_op(w).is_some() && !words.get(i + 1).is_some_and(|n| is_in(n, SCREEN))
    });
    if stray {
        return None;
    }
    // «Окно на второй экран»: экран назван, а не просто «на весь экран».
    if let Some(op) = screen
        && window
        && matches!(lead, Lead::Place)
    {
        return Some((op, 1.0));
    }
    // «На правый экран», «на экране справа»: сторона сказана об экране, это другой монитор, а не
    // половина этого.
    let is_side = |w: &str| is_in(w, LEFT) || is_in(w, RIGHT);
    let is_screen = |w: &str| is_in(w, SCREEN) && !is_in(w, OF_SCREEN);
    let monitor = words
        .windows(2)
        .any(|p| (is_side(p[0]) && is_screen(p[1])) || (is_screen(p[0]) && is_side(p[1])));
    if window && matches!(lead, Lead::Place) && left != right && !monitor {
        return Some((if left { FrontOp::Left } else { FrontOp::Right }, 1.0));
    }
    // Стороны и экраны остальным глаголам не нужны: «сверни влево» непонятно.
    if left || right || screen.is_some() {
        return None;
    }
    let Lead::Op(op, c) = *lead else {
        return None;
    };
    match op {
        // Голое «сверни» понятно: окно впереди.
        FrontOp::Minimize | FrontOp::Maximize => Some((op, c)),
        // «Закрой» и «верни» без слов об окне — не про окно («верни звук»).
        // Слова об окне нужны обоим: «закрой это» может быть вкладкой, «верни это» отменой.
        FrontOp::Close | FrontOp::Restore | FrontOp::Smaller => window.then_some((op, c)),
        _ => None,
    }
}

/// «Переключись на предыдущее окно», «вернись к прошлому окну», «альт таб»: окно, что стояло впереди
/// до нынешнего. Какое это окно, знает тот, кто видит экран.
#[must_use]
pub fn asks_previous_window(text: &str) -> bool {
    const SWAP: &[&str] = &["переключи", "переключить", "смени", "поменяй"];
    const GO: &[&str] = &[
        "переключись",
        "вернись",
        "перейди",
        "верни",
        "покажи",
        "открой",
        "давай",
    ];
    const WHICH: &[&str] = &[
        "предыдущее",
        "предыдущему",
        "предыдущую",
        "предыдущей",
        "прошлое",
        "прошлому",
        "прошлую",
        "прошлой",
        "другое",
        "другому",
        "следующее",
        "следующему",
        "соседнее",
        "соседнему",
    ];
    const WHAT: &[&str] = &[
        "окно",
        "окну",
        "программу",
        "программе",
        "приложение",
        "приложению",
    ];
    const SMALL: &[&str] = &["на", "к", "в", "обратно", "назад", "мне", "пожалуйста"];
    let words = words_of(text);
    if let [alt, tab] | [_, alt, tab] = words[..]
        && is_in(alt, &["альт", "alt"])
        && is_in(tab, &["таб", "tab"])
    {
        return true;
    }
    let has = |list: &[&str]| words.iter().any(|w| is_in(w, list));
    has(WHAT)
        && (has(WHICH) || has(SWAP))
        && words
            .iter()
            .all(|w| [SWAP, GO, WHICH, WHAT, SMALL].iter().any(|l| is_in(w, l)))
}

/// «Сверни игру»: имени нет, речь о том, что занимает весь экран.
#[must_use]
pub fn hides_game(text: &str) -> bool {
    const HIDE: &[&str] = &["сверни", "спрячь", "свернуть", "убери", "минимизируй"];
    matches!(words_of(text)[..], [hide, game] | [hide, game, _]
        if is_in(hide, HIDE) && is_in(game, &["игру", "игра"]))
}
