//! Системные настройки в живой фразе: «включи тёмную тему», «громче», «курсор побольше»,
//! «громкость 30», «верни как было».
//!
//! Фраза разбирается по смыслу слов, а не по шаблону: каждое слово — точное из таблицы или
//! по звучанию близкое к ней («громкасть», «темную»). Лишнее слово («сделай», «пожалуйста»)
//! не мешает, незнакомое слово отказывает разбору целиком: «громче музыку» — не просьба о звуке.
//! Всё обратимо и данных не меняет, поэтому порог такой же, как у открытия программ.

use alfred_domain::{
    ActionKind, CURSOR_STEP, MOUSE_STEP, SettingCmd, TEXT_STEP, Target, VOLUME_STEP, WaitOp,
    WaitPlan, WaitThen, WaitUntil,
};
use alfred_fuzzy::Lexicon;

use super::Parser;
use crate::Parsed;
use crate::command::strip_polite;
use crate::compound;
use crate::normalize::{eq_fold, fold, split_word, trim_edges};

/// Слово с таким сходством по звучанию принимается; ниже — незнакомое.
const MIN_WORD_SIMILARITY: f32 = 0.8;
/// Короче этого слова по звучанию не сравниваются, только точно.
const FUZZY_MIN_CHARS: usize = 5;
/// «Звук на минимум»: еле слышно, но не тишина. Без звука просят словом «выключи», а на нуле хозяин
/// не услышал бы и самого Альфреда.
const LEAST_VOLUME: u8 = 5;
/// Дольше этого число словами не бывает («сто двадцать пять» — три).
const MAX_NUMBER_WORDS: usize = 3;
/// Предел цифр в числе: больше — не настройка.
const MAX_DIGITS: usize = 4;

/// Смысл слова. Номер варианта — бит в маске слов фразы.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(super) enum Word {
    Dark,
    Light,
    Theme,
    Cursor,
    Text,
    Mouse,
    Sound,
    Loud,
    Quiet,
    Big,
    Small,
    Fast,
    Slow,
    On,
    Off,
    Return,
    Back,
    Was,
    As,
    Rollback,
    Speed,
    Size,
    Full,
    Half,
    Raise,
    Lower,
    Much,
    UpTo,
    Least,
    Mic,
    /// Служебное слово: ни на что не влияет.
    Filler,
}

impl Word {
    const fn bit(self) -> u64 {
        1 << (self as u32)
    }
}

/// Слова, свёрнутые (строчные, `ё` → `е`).
const TABLE: &[(Word, &[&str])] = &[
    (
        Word::Dark,
        &[
            "темная",
            "темную",
            "темный",
            "темной",
            "темное",
            "dark",
            "дарк",
        ],
    ),
    (
        Word::Light,
        &[
            "светлая",
            "светлую",
            "светлый",
            "светлой",
            "светлое",
            "light",
            "лайт",
        ],
    ),
    (
        Word::Theme,
        &[
            "тема",
            "тему",
            "темы",
            "темой",
            "режим",
            "режима",
            "оформление",
            "theme",
            "mode",
            "мод",
            "моуд",
        ],
    ),
    (
        Word::Cursor,
        &[
            "курсор",
            "курсора",
            "курсору",
            "курсоры",
            "указатель",
            "указателя",
            "cursor",
        ],
    ),
    (
        Word::Text,
        &[
            "текст",
            "текста",
            "текстом",
            "шрифт",
            "шрифта",
            "шрифты",
            "font",
        ],
    ),
    (
        Word::Mouse,
        &[
            "мышь",
            "мыши",
            "мышку",
            "мышка",
            "мышки",
            "мышью",
            "мышке",
            "mouse",
        ],
    ),
    (
        Word::Sound,
        &[
            "звук",
            "звука",
            "звуку",
            "громкость",
            "громкости",
            "громкостью",
            "volume",
            "sound",
        ],
    ),
    (Word::Loud, &["громче", "погромче", "louder"]),
    (
        Word::Full,
        &[
            "максимум",
            "максимума",
            "максимальную",
            "максимальный",
            "полную",
        ],
    ),
    (
        Word::Least,
        &["минимум", "минимума", "минимальную", "минимальный"],
    ),
    (Word::Mic, &["микрофон", "микрофона", "микро", "mic"]),
    (Word::Half, &["половину", "половины", "половина"]),
    (Word::Quiet, &["тише", "потише", "тихо", "quieter"]),
    // Только о звуке: «добавь текст» просит написать, поэтому «добавь» здесь нет.
    (
        Word::Raise,
        &["прибавь", "прибавить", "прибавьте", "повысь", "подними"],
    ),
    (
        Word::Lower,
        &["убавь", "убавить", "убавьте", "понизь", "снизь", "снизить"],
    ),
    (Word::Much, &["намного", "сильно", "гораздо"]),
    (Word::UpTo, &["до"]),
    (
        Word::Big,
        &[
            "побольше",
            "больше",
            "крупнее",
            "покрупнее",
            "крупно",
            "крупный",
            "увеличь",
            "увеличить",
            "bigger",
            "larger",
        ],
    ),
    (
        Word::Small,
        &[
            "поменьше",
            "меньше",
            "мельче",
            "помельче",
            "мелко",
            "уменьши",
            "уменьшить",
            "smaller",
        ],
    ),
    (
        Word::Fast,
        &["быстрее", "побыстрее", "быстро", "ускорь", "faster"],
    ),
    (
        Word::Slow,
        &["медленнее", "помедленнее", "медленно", "замедли", "slower"],
    ),
    (
        Word::On,
        &["включи", "включить", "включите", "вруби", "unmute", "on"],
    ),
    (
        Word::Off,
        &[
            "выключи",
            "выключить",
            "выключите",
            "выруби",
            "отключи",
            "отключить",
            "убери",
            "заглуши",
            "mute",
            "off",
        ],
    ),
    (Word::Return, &["верни", "вернуть", "верните", "возврати"]),
    (Word::Back, &["назад", "обратно"]),
    (Word::Was, &["было", "раньше"]),
    (Word::As, &["как"]),
    (Word::Rollback, &["откати", "откатить", "откат"]),
    (Word::Speed, &["скорость", "скорости", "speed"]),
    (Word::Size, &["размер", "размера", "масштаб", "масштаба"]),
    (
        Word::Filler,
        &[
            "сделай",
            "сделайте",
            "поставь",
            "поставьте",
            "установи",
            "установите",
            "смени",
            "поменяй",
            "измени",
            "переключи",
            "мне",
            "на",
            "по",
            "чуть",
            "чуток",
            "слегка",
            "немного",
            "еще",
            "процентов",
            "процента",
            "процент",
            "уровень",
            "уровня",
            "значение",
            "настройку",
            "в",
            "экране",
            "везде",
            "windows",
            "виндовс",
            "системе",
        ],
    ),
];

/// Числа словами: единицы, десятки, сотни складываются («сто двадцать пять»).
pub(super) const NUMBER_WORDS: &[(&str, u32)] = &[
    ("ноль", 0),
    ("один", 1),
    ("одну", 1),
    ("два", 2),
    ("две", 2),
    ("три", 3),
    ("четыре", 4),
    ("пять", 5),
    ("шесть", 6),
    ("семь", 7),
    ("восемь", 8),
    ("девять", 9),
    ("десять", 10),
    ("одиннадцать", 11),
    ("двенадцать", 12),
    ("тринадцать", 13),
    ("четырнадцать", 14),
    ("пятнадцать", 15),
    ("шестнадцать", 16),
    ("семнадцать", 17),
    ("восемнадцать", 18),
    ("девятнадцать", 19),
    ("двадцать", 20),
    ("тридцать", 30),
    ("сорок", 40),
    ("пятьдесят", 50),
    ("шестьдесят", 60),
    ("семьдесят", 70),
    ("восемьдесят", 80),
    ("девяносто", 90),
    ("сто", 100),
    ("двести", 200),
];

/// Нечёткий словарь слов настроек. Строится один раз вместе с разборщиком.
pub(super) fn build_lexicon() -> Lexicon<Word> {
    let mut lexicon = Lexicon::new().of_requests();
    for (word, aliases) in TABLE {
        if *word != Word::Filler {
            lexicon.add_all(aliases, *word);
        }
    }
    lexicon
}

/// Число из слова: цифры (с «%» на конце) или число словами.
#[derive(Clone, Copy)]
enum Num {
    Digits(u32),
    Words(u32),
}

fn number_of(w: &str) -> Option<Num> {
    let digits = w.strip_suffix('%').unwrap_or(w);
    if !digits.is_empty()
        && digits.len() <= MAX_DIGITS
        && digits.bytes().all(|b| b.is_ascii_digit())
    {
        return digits.parse().ok().map(Num::Digits);
    }
    NUMBER_WORDS
        .iter()
        .find(|(name, _)| eq_fold(w, name))
        .map(|&(_, v)| v)
        // «До двадцати», «около пятидесяти».
        .or_else(|| crate::sums::spoken(&fold(w)))
        .map(Num::Words)
}

/// Что собрано из слов фразы.
#[derive(Default)]
struct Phrase {
    mask: u64,
    number: Option<u32>,
    words_in_number: usize,
    digits_seen: bool,
    /// Самое слабое сходство среди слов; 1,0, если все слова точные.
    weakest: f32,
}

impl Phrase {
    const fn has(&self, w: Word) -> bool {
        self.mask & w.bit() != 0
    }

    /// Только слова из `allowed` (служебные не в счёт).
    const fn only(&self, allowed: &[Word]) -> bool {
        let mut ok = 0;
        let mut i = 0;
        while i < allowed.len() {
            ok |= allowed[i].bit();
            i += 1;
        }
        self.mask & !ok == 0
    }

    /// Число в фразе есть и подходит под диапазон.
    fn number_in(&self, lo: u32, hi: u32) -> Option<u32> {
        self.number.filter(|n| (lo..=hi).contains(n))
    }

    fn add_number(&mut self, n: Num) -> bool {
        match n {
            Num::Digits(v) => {
                if self.number.is_some() {
                    return false;
                }
                self.digits_seen = true;
                self.number = Some(v);
            }
            Num::Words(v) => {
                if self.digits_seen || self.words_in_number == MAX_NUMBER_WORDS {
                    return false;
                }
                self.words_in_number += 1;
                self.number = Some(self.number.unwrap_or(0) + v);
            }
        }
        true
    }
}

/// «Больше» или «меньше»: ровно одно из двух.
fn sign(p: &Phrase, plus: Word, minus: Word) -> Option<i8> {
    match (p.has(plus), p.has(minus)) {
        (true, false) => Some(1),
        (false, true) => Some(-1),
        _ => None,
    }
}

/// Громкость по собранным словам. «Громче на двадцать» это сдвиг, «громкость до двадцати» и
/// «звук двадцать» само значение.
fn volume(p: &Phrase) -> Option<SettingCmd> {
    use Word::{
        Back, Big, Full, Half, Least, Loud, Lower, Much, Off, On, Quiet, Raise, Return, Small,
        Sound, UpTo,
    };
    let moves = [
        (Loud, 1),
        (Raise, 1),
        (Big, 1),
        (Quiet, -1),
        (Lower, -1),
        (Small, -1),
    ];
    let mut signs = moves.iter().filter(|(w, _)| p.has(*w)).map(|&(_, s)| s);
    let way: Option<i8> = signs.next();
    if way.is_some() && signs.any(|s| Some(s) != way) {
        return None;
    }
    if !p.has(Sound) {
        // Просто «громче», «намного тише», «громче на двадцать», «прибавь», «убавь до десяти».
        if !p.only(&[Loud, Quiet, Raise, Lower, Much, UpTo]) {
            return None;
        }
    } else if !p.only(&[
        Sound, Loud, Quiet, Big, Small, Raise, Lower, Much, UpTo, On, Off, Return, Back, Full,
        Half, Least,
    ]) {
        return None;
    }
    if p.has(Least) {
        let clear = p.number.is_none() && !p.has(Off) && !p.has(Full) && !p.has(Half);
        return (clear && way != Some(1)).then_some(SettingCmd::Volume(LEAST_VOLUME));
    }
    if p.has(Full) || p.has(Half) {
        // «Громкость на максимум», «звук на половину».
        let clear = p.number.is_none() && !p.has(Off) && way != Some(-1);
        return (clear && !(p.has(Full) && p.has(Half)))
            .then_some(SettingCmd::Volume(if p.has(Full) { 100 } else { 50 }));
    }
    if p.number.is_some() {
        let n = u8::try_from(p.number_in(0, 100)?).ok()?;
        return Some(match way {
            Some(sign) if !p.has(UpTo) => SettingCmd::VolumeStep(sign * i8::try_from(n).ok()?),
            _ => SettingCmd::Volume(n),
        });
    }
    if let Some(sign) = way {
        let step = if p.has(Much) {
            2 * VOLUME_STEP
        } else {
            VOLUME_STEP
        };
        return Some(SettingCmd::VolumeStep(sign * step));
    }
    // «Выключи звук» и «включи звук»; одно из двух. «Верни звук» - то же, что «включи звук».
    match (p.has(On) || p.has(Return), p.has(Off)) {
        (false, true) => Some(SettingCmd::Mute(true)),
        (true, false) => Some(SettingCmd::Mute(false)),
        _ => None,
    }
}

/// «Выключи микрофон», «выключи звук микрофона», «верни микрофон». Громкости у него нет.
fn mic(p: &Phrase) -> Option<SettingCmd> {
    use Word::{Back, Mic, Off, On, Return, Sound};
    let on = p.has(On) || p.has(Return);
    (p.only(&[Mic, Sound, On, Off, Return, Back]) && p.number.is_none() && on != p.has(Off))
        .then_some(SettingCmd::Mic(on))
}

/// Действие по собранным словам: настройка или «верни как было». `None` — фраза не про настройки.
fn action(p: &Phrase) -> Option<ActionKind> {
    use Word::{
        As, Back, Big, Cursor, Dark, Fast, Light, Mic, Mouse, Off, On, Return, Rollback, Size,
        Slow, Small, Speed, Text, Theme, Was,
    };
    if p.mask == 0 {
        return None;
    }
    // «Верни как было», «верни назад», «откати».
    if p.only(&[Return, Was, Back, As, Rollback]) {
        let undo = (p.has(Return) && (p.has(Was) || p.has(Back)))
            || p.has(Rollback)
            || (p.has(As) && p.has(Was));
        return (undo && p.number.is_none()).then_some(ActionKind::UndoLast);
    }
    let cmd = if p.has(Theme) {
        // «Включи тёмную тему», «светлая тема», «выключи тёмную тему»: слово «тема» обязательно,
        // иначе «включи свет» стало бы светлой темой.
        if !p.only(&[Dark, Light, Theme, On, Off])
            || p.number.is_some()
            || (p.has(On) && p.has(Off))
        {
            return None;
        }
        let dark = match (p.has(Dark), p.has(Light)) {
            (true, false) => !p.has(Off),
            (false, true) => p.has(Off),
            _ => return None,
        };
        SettingCmd::DarkMode(dark)
    } else if p.has(Cursor) {
        if !p.only(&[Cursor, Size, Big, Small]) {
            return None;
        }
        match p.number {
            Some(_) => SettingCmd::CursorSize(u8::try_from(p.number_in(1, 15)?).ok()?),
            None => SettingCmd::CursorStep(CURSOR_STEP * sign(p, Big, Small)?),
        }
    } else if p.has(Text) {
        if !p.only(&[Text, Size, Big, Small]) {
            return None;
        }
        match p.number {
            Some(_) => SettingCmd::TextScale(u16::try_from(p.number_in(100, 225)?).ok()?),
            None => SettingCmd::TextStep(TEXT_STEP * sign(p, Big, Small)?),
        }
    } else if p.has(Mouse) {
        if !p.only(&[Mouse, Speed, Fast, Slow]) {
            return None;
        }
        match p.number {
            Some(_) => SettingCmd::MouseSpeed(u8::try_from(p.number_in(1, 20)?).ok()?),
            None => SettingCmd::MouseStep(MOUSE_STEP * sign(p, Fast, Slow)?),
        }
    } else if p.has(Mic) {
        mic(p)?
    } else {
        volume(p)?
    };
    Some(ActionKind::SetSetting(cmd))
}

impl Parser {
    /// Смысл слова: точное из таблицы или близкое по звучанию. `None` — слово незнакомое.
    fn setting_word(&mut self, w: &str) -> Option<(Word, f32)> {
        if let Some(&(word, _)) = TABLE
            .iter()
            .find(|(_, aliases)| aliases.iter().any(|a| eq_fold(w, a)))
        {
            return Some((word, 1.0));
        }
        if w.chars().count() < FUZZY_MIN_CHARS {
            return None;
        }
        let m = self.settings.best(&[w])?;
        (m.words_used == 1 && m.score >= MIN_WORD_SIMILARITY).then_some((m.value, m.score))
    }

    /// «Выключи звук на пять минут»: само дело сейчас, а срок остаётся продолжением, его понимает
    /// [`back_after`].
    pub(super) fn for_a_while<'a>(&mut self, text: &'a str) -> Option<Parsed<'a>> {
        let (said, _) = compound::split(text);
        let words = super::front::words_of(said);
        let (_, from, to) = super::world::duration(&words)?;
        if from == 0 || to != words.len() || !eq_fold(words[from], "на") {
            return None;
        }
        let at = words[from].as_ptr() as usize - text.as_ptr() as usize;
        let deed = self.parse_clause(trim_edges(&text[..at]))?;
        (deed.tail.is_none() && turned_back(&deed.kind).is_some()).then(|| Parsed {
            tail: Some(trim_edges(&text[at..])),
            ..deed
        })
    }

    /// Разбирает просьбу о системной настройке. `None` — фраза не про них.
    pub(super) fn setting<'a>(&mut self, text: &'a str) -> Option<Parsed<'a>> {
        let mut s = trim_edges(text);
        // Обращение и вежливое слово в начале, как у остальных команд (в том числе по слуху).
        for _ in 0..2 {
            let (w, rest) = split_word(s);
            let w = trim_edges(w);
            if !rest.is_empty()
                && (eq_fold(w, "альфред") || eq_fold(w, "пожалуйста") || self.is_noise(w))
            {
                s = trim_edges(rest);
            }
        }
        let (head, tail) = compound::split(s);
        let head = strip_polite(head);
        let mut p = Phrase {
            weakest: 1.0,
            ..Phrase::default()
        };
        for raw in head.split_whitespace() {
            let w = trim_edges(raw);
            if w.is_empty() {
                continue;
            }
            // «Вернись назад» это страница, а похожее «верни назад» возвращает сделанное.
            if super::world::is_go_back(w) {
                return None;
            }
            if let Some(n) = number_of(w) {
                if !p.add_number(n) {
                    return None;
                }
                continue;
            }
            let (word, score) = self.setting_word(w)?;
            if word != Word::Filler {
                p.mask |= word.bit();
            }
            p.weakest = p.weakest.min(score);
        }
        let kind = action(&p)?;
        Some(Parsed {
            kind,
            tail: tail.filter(|t| !t.is_empty()),
            confidence: p.weakest,
        })
    }
}

/// Какими словами возвращают то, что выключили на время. `None`: на время такое не просят.
const fn turned_back(kind: &ActionKind) -> Option<&'static str> {
    let ActionKind::SetSetting(cmd) = kind else {
        return None;
    };
    Some(match cmd {
        SettingCmd::Mute(true) => "включи звук",
        SettingCmd::Mic(false) => "включи микрофон",
        SettingCmd::Playing(false) => "продолжи видео",
        SettingCmd::Wifi(false) => "включи вайфай",
        SettingCmd::Bluetooth(false) => "включи блютуз",
        _ => return None,
    })
}

/// Срок в `text` сразу после того, что выключено: «на пять минут». В срок оно включится само.
#[must_use]
pub fn back_after<'a>(after: &ActionKind, text: &'a str) -> Option<Parsed<'a>> {
    let back = turned_back(after)?;
    let (said, tail) = compound::split(text);
    let words = super::front::words_of(said);
    let (secs, from, to) = super::world::duration(&words)?;
    (from == 0 && to == words.len() && eq_fold(words[0], "на")).then(|| Parsed {
        kind: ActionKind::Wait {
            op: Box::new(WaitOp::Start(WaitPlan {
                until: WaitUntil::After { secs },
                say: None,
                then: Some(WaitThen::Ask(Target::new(back))),
            })),
        },
        tail,
        confidence: 1.0,
    })
}

/// «Прибавь», «убавь немного»: чего прибавить, не сказано.
#[must_use]
pub fn turns_unnamed(phrase: &str) -> bool {
    let named = |w: &str| {
        TABLE
            .iter()
            .filter(|(word, _)| !matches!(word, Word::Filler | Word::Much | Word::UpTo))
            .filter(|(word, _)| !matches!(word, Word::Raise | Word::Lower))
            .any(|(_, aliases)| aliases.iter().any(|a| eq_fold(w, a)))
    };
    !super::front::words_of(phrase).into_iter().any(named)
}

#[cfg(test)]
mod tests;
