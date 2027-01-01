//! Русские числа словами. Падеж и род подсказывают предлог и слово за числом: «до 40 %» это «до
//! сорока процентов», «2 вкладки» это «две вкладки».

use super::figure::{Figure, Found, Said, Word, find, is_digit, own_dot};
use forms::Case::{self, Acc, Dat, Gen, Ins, Nom, Pre};
use forms::Gender::{self, Fem, Masc, Neut};
use forms::{
    DOLLAR, EURO, HOUR, MONTHS, Noun, ROUBLE, SHARE, cardinal, change, counted, is_few, is_one,
    ordinal, sign_of,
};

mod forms;

/// Что стоит перед числом и какого падежа просит.
#[derive(Clone, Copy)]
struct Before<'a> {
    word: &'a str,
    case: Case,
}

impl Before<'_> {
    fn is(&self, words: &[&str]) -> bool {
        words.contains(&self.word)
    }

    /// «В», «на», «о»: за ними бывает предложный.
    fn is_place(&self) -> bool {
        self.is(&["в", "во", "на", "о", "об", "при"])
    }
}

/// Слово фразы строчными.
fn low(words: &[Word<'_>], at: usize) -> String {
    words
        .get(at)
        .map_or_else(String::new, |w| w.core.to_lowercase())
}

/// Слово перед числом `at`. «Минус» пропускаем, а «между 5 и 10» и «в 3 или 4» держатся первого.
fn word_before(words: &[Word<'_>], at: usize) -> String {
    let Some(prev) = at.checked_sub(1).filter(|i| words[*i].after.is_empty()) else {
        return String::new();
    };
    let word = low(words, prev);
    let is_linked = matches!(&*word, "и" | "или")
        && prev > 0
        && words[prev - 1].core.contains(is_digit)
        && words[prev - 1].after.is_empty();
    match &*word {
        "минус" | "плюс" => word_before(words, prev),
        _ if is_linked => word_before(words, prev - 1),
        _ => word,
    }
}

fn case_after(word: &str) -> Case {
    match word {
        "от" | "до" | "из" | "без" | "около" | "после" | "кроме" | "для" | "у" | "против"
        | "ради" | "вместо" | "свыше" | "больше" | "меньше" | "более" | "менее" | "выше"
        | "ниже" | "старше" | "младше" | "дольше" | "порядка" | "с" | "со" => {
            Gen
        }
        "к" | "ко" => Dat,
        "между" | "над" | "перед" => Ins,
        _ => Nom,
    }
}

/// Слово, которое число считает. Служебные слова не в счёт: «2 из 5».
fn noun_after(words: &[Word<'_>], next: usize) -> Option<String> {
    let is_beside = next > 0 && words[next - 1].after.is_empty();
    let word = low(words, next);
    let is_word = word.starts_with(char::is_alphabetic);
    if !is_beside || !is_word {
        return None;
    }
    if matches!(&*word, "и" | "или") && low(words, next + 1).starts_with(is_digit) {
        return noun_after(words, next + 2);
    }
    let is_small = matches!(
        &*word,
        "и" | "или"
            | "а"
            | "но"
            | "на"
            | "в"
            | "во"
            | "с"
            | "со"
            | "из"
            | "до"
            | "от"
            | "по"
            | "за"
            | "к"
            | "ко"
            | "у"
            | "о"
            | "об"
            | "при"
            | "под"
            | "над"
            | "без"
            | "для"
            | "не"
            | "ни"
            | "же"
            | "ли"
            | "бы"
            | "это"
            | "то"
            | "как"
            | "что"
            | "уже"
            | "ещё"
            | "еще"
            | "есть"
            | "нет"
            | "был"
            | "будет"
            | "будут"
            | "x"
            | "х"
    );
    (!is_small).then_some(word)
}

/// Падеж и род числа, которое считает слово `noun`. `None`: это, похоже, номер, а не счёт
/// («5 класс», «на 3 странице»), и писать его словами рано.
fn agree(n: u64, before: Before<'_>, noun: &str, second: &str) -> Option<(Case, Gender)> {
    let ends = |list: &[&str]| list.iter().any(|end| noun.ends_with(end));
    let case = before.case;
    if matches!(noun, "утра" | "дня" | "вечера" | "ночи") {
        return Some((case, Masc));
    }
    // «Последние» и «новых» стоят перед самим словом.
    let is_adjective = ends(&["ые", "ие", "ых", "их"]) && !is_one(n);
    let thing = if is_adjective { second } else { noun };
    if before.is_place() && (thing.ends_with("ах") || thing.ends_with("ях")) {
        return Some((Pre, Fem));
    }
    if (before.is_place() || before.is(&["по"])) && ends(&["е"]) && !is_adjective {
        return None;
    }
    if is_one(n) {
        return one(before, noun);
    }
    if ends(&["ами", "ями", "ьми", "ыми", "ими"]) {
        return Some((Ins, Masc));
    }
    if noun.chars().count() > 3 && ends(&["ам", "ям", "ым", "им"]) && !ends(&["реклам"])
    {
        return Some((Dat, Masc));
    }
    if case != Nom || !is_few(n) {
        return Some((case, Masc));
    }
    match thing.chars().next_back()? {
        'ы' | 'и' => Some((Nom, Fem)),
        'а' | 'я' | 'о' | 'е' => Some((Nom, Masc)),
        _ => None,
    }
}

/// То же для чисел на один: слово при них в единственном числе и само называет род и падеж.
fn one(before: Before<'_>, noun: &str) -> Option<(Case, Gender)> {
    let ends = |list: &[&str]| list.iter().any(|end| noun.ends_with(end));
    let with = before.case == Ins || before.is(&["с", "со", "за", "под"]);
    let to = before.case == Dat || before.is(&["по"]);
    Some(if ends(&["ая", "яя"]) {
        (Nom, Fem)
    } else if ends(&["ого", "его"]) {
        (Gen, Masc)
    } else if ends(&["ому", "ему"]) {
        (Dat, Masc)
    } else if ends(&["мя", "о", "ё", "е"]) {
        (Nom, Neut)
    } else if ends(&["а", "я"]) {
        (before.case, if before.case == Gen { Masc } else { Fem })
    } else if ends(&["у", "ю"]) {
        if to { (Dat, Masc) } else { (Acc, Fem) }
    } else if ends(&["ы", "и"]) {
        (Gen, Fem)
    } else if with && ends(&["ой", "ей", "ью"]) {
        (Ins, Fem)
    } else if with && ends(&["ом", "ем", "ём", "ым", "им"]) {
        (Ins, Masc)
    } else if ends(&["ь"]) && !ends(&["тель", "день", "рубль", "уровень"]) {
        // «Одна запись» или «одну»: по слову не видно.
        return None;
    } else {
        (Nom, Masc)
    })
}

/// Дробь: «две целых три десятых», «пять с половиной», «полтора».
fn decimal(count: u64, part: &str, case: Case, gender: Gender, half: bool) -> Option<String> {
    if half && part == "5" && count > 0 {
        let straight = matches!(case, Nom | Acc);
        return Some(match (count, gender) {
            (1, Fem) if straight => "полторы".to_owned(),
            (1, _) if straight => "полтора".to_owned(),
            (1, _) => "полутора".to_owned(),
            _ => cardinal(count, case, gender) + " с половиной",
        });
    }
    let share = match part.len() {
        1 => "десят",
        2 => "сот",
        3 => "тысячн",
        _ => return None,
    };
    let parts = part.parse().ok()?;
    let say = |n, stem| {
        let noun = (stem, &SHARE);
        format!("{} {}", cardinal(n, case, Fem), counted(noun, n, case))
    };
    Some(format!("{} {}", say(count, "цел"), say(parts, share)))
}

/// Деньги и мелочь: «двенадцать евро пятьдесят центов».
fn money(count: u64, part: &str, case: Case, main: Noun, change: Noun) -> Option<String> {
    let cents: u64 = format!("{part:0<2}").parse().ok()?;
    let say = |n, noun: Noun| {
        let gender = noun.1.gender;
        format!("{} {}", cardinal(n, case, gender), counted(noun, n, case))
    };
    Some(match (count, cents) {
        (_, 0) => say(count, main),
        (0, _) => say(cents, change),
        _ => format!("{} {}", say(count, main), say(cents, change)),
    })
}

/// Время: «четырнадцать тридцать пять», «восемь ноль пять», «девять часов».
fn clock(hour: u64, minute: u64, case: Case) -> String {
    let hours = match hour {
        // «Час тридцать», а не «один тридцать».
        1 => counted(HOUR, 1, case),
        _ => cardinal(hour, case, Masc),
    };
    match minute {
        0 if hour == 1 => hours,
        0 => format!("{hours} {}", counted(HOUR, hour, case)),
        1..=9 => format!("{hours} ноль {}", cardinal(minute, case, Fem)),
        _ => format!("{hours} {}", cardinal(minute, case, Fem)),
    }
}

/// Падеж дня в дате: «до двадцать четвёртого», «на двадцать четвёртое».
fn day_case(before: Before<'_>) -> Case {
    match before.word {
        "на" | "по" | "за" | "сегодня" | "завтра" | "вчера" | "послезавтра" | "это" => {
            Nom
        }
        _ if before.case == Nom => Gen,
        _ => before.case,
    }
}

/// Год словами вместе со словом «год», если оно стоит за ним: сколько слов занято.
fn year(words: &[Word<'_>], next: usize, year: u64, case: Case) -> Option<(String, usize, bool)> {
    let said = ordinal(year, case, Masc)?;
    let is_beside = next > 0 && words[next - 1].after.is_empty();
    let is_short = is_beside && words.get(next).is_some_and(|w| w.core == "г");
    if !is_short {
        return Some((said, 0, false));
    }
    let noun = match case {
        Gen => "года",
        Dat | Pre => "году",
        Ins => "годом",
        Nom | Acc => "год",
    };
    Some((format!("{said} {noun}"), 1, own_dot(words, next)))
}

/// Правдоподобный год.
fn is_year(n: u64) -> bool {
    (1000..3000).contains(&n)
}

/// Стоит ли число `at` днём: за ним месяц либо «по 31 декабря», «и 25 декабря».
fn is_day(words: &[Word<'_>], at: usize) -> bool {
    let is_beside = words.get(at).is_some_and(|w| {
        w.after.is_empty() && w.core.parse::<u64>().is_ok_and(|n| (1..=31).contains(&n))
    });
    let next = low(words, at + 1);
    is_beside
        && (MONTHS.contains(&&*next)
            || matches!(&*next, "по" | "и" | "или" | "до") && is_day(words, at + 2))
}

/// Число словами. `None`: код его не узнал, пусть читает голос.
pub(super) fn say(words: &[Word<'_>], at: usize) -> Option<Said> {
    let found = find(words, at, false)?;
    let word = word_before(words, at);
    // Код, телефон и версию цифрами не считают.
    if matches!(
        &*word,
        "код"
            | "кода"
            | "пин"
            | "пин-код"
            | "пароль"
            | "телефон"
            | "артикул"
            | "индекс"
            | "версия"
            | "версии"
            | "версию"
    ) {
        return None;
    }
    let before = Before {
        word: &word,
        case: case_after(&word),
    };
    let sign = match found.lead {
        "-" | "−" | "–" => "минус ",
        "+" => "плюс ",
        "№" | "#" => "номер ",
        _ => "",
    };
    let next = at + found.used;
    let (text, more, dot) = match found.figure {
        Figure::Clock(hour, minute) => time(words, next, before, &found, hour, minute)?,
        Figure::Date(day, month, date_year) => {
            if !found.rest.is_empty() || found.until.is_some() {
                return None;
            }
            let day = ordinal(day, day_case(before), Neut)?;
            let mut text = format!("{day} {}", MONTHS.get(month - 1)?);
            let mut more = (0, false);
            if let Some(y) = date_year {
                let (said, used, dot) = year(words, next, y, Gen)?;
                text = format!("{text} {said}");
                if used == 0 && !low(words, next).starts_with("год") {
                    text += " года";
                }
                more = (used, dot);
            }
            (text, more.0, more.1)
        }
        Figure::Count(count, part) => counting(words, next, before, &found, count, part)?,
    };
    Some(Said {
        text: sign.to_owned() + &text,
        used: found.used + more,
        dot,
    })
}

fn time(
    words: &[Word<'_>],
    next: usize,
    before: Before<'_>,
    found: &Found<'_>,
    hour: u64,
    minute: u64,
) -> Option<(String, usize, bool)> {
    if !found.rest.is_empty() || !found.lead.is_empty() {
        return None;
    }
    let text = match found.until {
        None => clock(hour, minute, before.case),
        Some(Figure::Clock(h, m)) if before.word.is_empty() || before.case == Nom => {
            format!("с {} до {}", clock(hour, minute, Gen), clock(h, m, Gen))
        }
        Some(_) => return None,
    };
    // «9:00 часов»: слово уже сказано.
    let is_said = low(words, next).starts_with("час") && text.contains("час");
    Some((text, usize::from(is_said), false))
}

/// Счёт: день, год, проценты, деньги, порядковое «5-й» и просто число.
fn counting(
    words: &[Word<'_>],
    next: usize,
    before: Before<'_>,
    found: &Found<'_>,
    count: u64,
    part: &str,
) -> Option<(String, usize, bool)> {
    let at = next - found.used;
    let noun = noun_after(words, next);
    let bare = found.rest.is_empty() && part.is_empty();
    if let Some(Figure::Count(last, _)) = found.until {
        return range(words, next, before, found, count, last);
    }
    if found.until.is_some() {
        return None;
    }
    if bare && found.used == 1 && is_day(words, at) {
        let mut text = ordinal(count, day_case(before), Neut)?;
        // «24 декабря 2026»: год без своего слова.
        let after = words.get(next + 1).filter(|_| words[next].after.is_empty());
        let y = after
            .and_then(|w| w.core.parse().ok())
            .filter(|y| is_year(*y));
        let is_month = MONTHS.contains(&&*low(words, next));
        if let Some(y) = y.filter(|_| is_month) {
            let (said, used, dot) = year(words, next + 2, y, Gen)?;
            text = format!("{text} {} {said}", words[next].core);
            return Some((text, 2 + used, dot));
        }
        return Some((text, 0, false));
    }
    if let Some(ending) = found.rest.strip_prefix('-') {
        return part
            .is_empty()
            .then(|| nth(count, ending, noun.as_deref()))?;
    }
    if bare && is_year(count) && found.used == 1 && found.lead.is_empty() {
        let case = match noun.as_deref() {
            Some("год") => Some(Nom),
            Some("года") => Some(Gen),
            Some("годом") => Some(Ins),
            Some("году") => Some(if before.case == Dat { Dat } else { Pre }),
            Some("г") => Some(match before.word {
                "в" => Pre,
                _ if before.case == Dat => Dat,
                _ => Gen,
            }),
            // «В 2026», «с 2019 по 2026»: без слова «год».
            None if (1900..2100).contains(&count) && !count.is_multiple_of(100) => {
                match before.word {
                    "в" => Some(Pre),
                    "к" => Some(Dat),
                    "с" => Some(Gen),
                    "по" => Some(Nom),
                    _ => None,
                }
            }
            _ => None,
        };
        if let Some(case) = case {
            return year(words, next, count, case);
        }
    }
    let sign = match found.rest {
        "" if !matches!(found.lead, "$" | "€" | "£" | "₽") => None,
        "" => Some((found.lead, 0)),
        rest => Some((rest, 0)),
    };
    let sign = sign.or_else(|| {
        let is_beside = words[next - 1].after.is_empty();
        let word = words.get(next).filter(|_| is_beside)?;
        Some((word.core, 1))
    });
    let named = sign.and_then(|(sign, used)| Some((sign_of(sign)?, used)));
    if let Some(((noun, per), used)) = named {
        let case = with_sign(words, next + used, before);
        let dot = used == 1 && own_dot(words, next);
        return Some((measure(count, part, case, noun)? + per, used, dot));
    }
    // Приписанное, чего код не знает, и сокращения вроде «ГВт·ч» читает голос.
    let is_unknown = |w: &str| !w.contains(['а', 'е', 'ё', 'и', 'о', 'у', 'ы', 'э', 'ю', 'я']);
    if !found.rest.is_empty() || noun.as_deref().is_some_and(is_unknown) {
        return None;
    }
    plain(words, next, before, count, part, noun.as_deref())
}

/// Число со словом, которое оно считает, или совсем без него.
fn plain(
    words: &[Word<'_>],
    next: usize,
    before: Before<'_>,
    count: u64,
    part: &str,
    noun: Option<&str>,
) -> Option<(String, usize, bool)> {
    let Some(noun) = noun else {
        let text = if part.is_empty() {
            cardinal(count, before.case, Masc)
        } else {
            decimal(count, part, before.case, Masc, true)?
        };
        return Some((text, 0, false));
    };
    // «533,33 евро» и «12,50 рубля»: деньги с мелочью.
    let coins = [("евро", EURO), ("доллар", DOLLAR), ("рубл", ROUBLE)];
    let coin = coins.into_iter().find(|(stem, _)| noun.starts_with(stem));
    if let Some((_, main)) = coin
        && (part.len() == 2 || main.0 == "евро")
    {
        return Some((measure(count, part, before.case, main)?, 1, false));
    }
    if part.is_empty() {
        if count == 1 && matches!(noun, "дня" | "ночи") {
            return Some((counted(HOUR, 1, before.case), 0, false));
        }
        let (case, gender) = agree(count, before, noun, &low(words, next + 1))?;
        return Some((cardinal(count, case, gender), 0, false));
    }
    // «Пять с половиной метров», но «пять целых пять десятых метра».
    let is_fem = noun.ends_with(['ы', 'и']);
    let is_single = is_fem || noun.ends_with(['а', 'я']);
    let half = !is_single || count == 1 || is_few(count);
    let gender = if is_fem { Fem } else { Masc };
    Some((decimal(count, part, before.case, gender, half)?, 0, false))
}

/// Падеж числа со знаком: за «с 16 ГБ» и «в 40 % случаев» падеж другой, чем за «с 5» и «в 5».
fn with_sign(words: &[Word<'_>], next: usize, before: Before<'_>) -> Case {
    let goes_on = || {
        words[next..]
            .iter()
            .any(|w| matches!(w.core, "до" | "по" | "на"))
    };
    match before.word {
        "с" | "со" if !goes_on() => Ins,
        "в" if noun_after(words, next).is_some() => Pre,
        _ => before.case,
    }
}

/// Число со знаком или сокращением: «сорок процентов», «два с половиной киловатта».
fn measure(count: u64, part: &str, case: Case, noun: Noun) -> Option<String> {
    let gender = noun.1.gender;
    if part.is_empty() {
        let count_said = cardinal(count, case, gender);
        return Some(format!("{count_said} {}", counted(noun, count, case)));
    }
    if let Some(change) = change(noun).filter(|_| part.len() <= 2) {
        return money(count, part, case, noun, change);
    }
    let said = decimal(count, part, case, gender, true)?;
    // «Полтора процента», «пять с половиной процентов», «ноль целых три десятых процента».
    let noun = match (part, count) {
        ("5", 1) if matches!(case, Nom | Acc) => counted(noun, 2, Nom),
        ("5", 1..) => counted(noun, count.max(2), case),
        _ => counted(noun, 2, Nom),
    };
    Some(format!("{said} {noun}"))
}

/// Отрезок: «пять – десять минут», «двадцать четвёртого – двадцать шестого декабря».
fn range(
    words: &[Word<'_>],
    next: usize,
    before: Before<'_>,
    found: &Found<'_>,
    first: u64,
    last: u64,
) -> Option<(String, usize, bool)> {
    let is_plain = matches!(found.figure, Figure::Count(_, ""))
        && matches!(found.until, Some(Figure::Count(_, "")));
    if !is_plain || !found.lead.is_empty() {
        return None;
    }
    let is_beside = words[next - 1].after.is_empty();
    if found.rest.is_empty() && is_beside && MONTHS.contains(&&*low(words, next)) {
        let case = day_case(before);
        let (from, to) = (ordinal(first, case, Neut)?, ordinal(last, case, Neut)?);
        return Some((format!("{from} – {to}"), 0, false));
    }
    let sign = if found.rest.is_empty() {
        words.get(next).filter(|_| is_beside).map(|w| (w.core, 1))
    } else {
        Some((found.rest, 0))
    };
    let named = sign.and_then(|(sign, used)| Some((sign_of(sign)?, used)));
    if let Some(((noun, per), used)) = named {
        let from = cardinal(first, before.case, noun.1.gender);
        let to = measure(last, "", before.case, noun)?;
        let dot = used == 1 && own_dot(words, next);
        return Some((format!("{from} – {to}{per}"), used, dot));
    }
    if !found.rest.is_empty() || is_year(first) {
        return None;
    }
    let (case, gender) = match noun_after(words, next) {
        Some(noun) => agree(last, before, &noun, &low(words, next + 1))?,
        None => (before.case, Masc),
    };
    let (from, to) = (cardinal(first, case, gender), cardinal(last, case, gender));
    Some((format!("{from} – {to}"), 0, false))
}

/// «5-й», «2-я», «90-х»: порядковое по приписанному окончанию.
fn nth(n: u64, ending: &str, noun: Option<&str>) -> Option<(String, usize, bool)> {
    let years = noun.is_some_and(|w| w.starts_with("год"));
    let many = (n.is_multiple_of(10) && years).then(|| {
        let one = ordinal(n, Nom, Masc)?;
        let stem = one.trim_end_matches("ый").trim_end_matches("ой");
        ["ые", "ых", "ым", "ыми"]
            .into_iter()
            .find(|end| end.ends_with(ending))
            .map(|end| format!("{stem}{end}"))
    });
    let forms = [
        (Nom, Masc),
        (Nom, Fem),
        (Nom, Neut),
        (Gen, Masc),
        (Dat, Masc),
        (Pre, Masc),
        (Acc, Fem),
    ];
    let one = || {
        forms
            .into_iter()
            .filter_map(|(case, gender)| ordinal(n, case, gender))
            .find(|said| said.ends_with(ending))
    };
    let is_ending = !ending.is_empty() && ending.chars().count() <= 3;
    let said = is_ending.then(|| many.flatten().or_else(one))??;
    Some((said, 0, false))
}
