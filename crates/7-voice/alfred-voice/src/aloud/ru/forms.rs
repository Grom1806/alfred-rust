//! Русские слова чисел и единиц по падежам и родам.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Case {
    Nom,
    Gen,
    Dat,
    Acc,
    Ins,
    Pre,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Gender {
    Masc,
    Fem,
    Neut,
}

use Case::{Acc, Dat, Gen, Ins, Nom, Pre};
use Gender::{Fem, Masc, Neut};

/// Окончания слова при числе.
pub(super) struct Ends {
    pub(super) gender: Gender,
    /// Одно, по падежам.
    one: [&'static str; 6],
    /// Два, три, четыре.
    few: &'static str,
    /// Много: родительный, дательный, творительный, предложный.
    many: [&'static str; 4],
}

pub(super) type Noun = (&'static str, &'static Ends);

const HARD: Ends = Ends {
    gender: Masc,
    one: ["", "а", "у", "", "ом", "е"],
    few: "а",
    many: ["ов", "ам", "ами", "ах"],
};
/// «Пять гигабайт»: после пяти без окончания.
const BARE: Ends = Ends {
    many: ["", "ам", "ами", "ах"],
    ..HARD
};
const SOFT: Ends = Ends {
    gender: Masc,
    one: ["ь", "я", "ю", "ь", "ём", "е"],
    few: "я",
    many: ["ей", "ям", "ями", "ях"],
};
const WOMAN: Ends = Ends {
    gender: Fem,
    one: ["а", "ы", "е", "у", "ой", "е"],
    few: "ы",
    many: ["", "ам", "ами", "ах"],
};
/// «Тысяча», «штука».
const HUSH: Ends = Ends {
    one: ["а", "и", "е", "у", "ей", "е"],
    few: "и",
    ..WOMAN
};
const KOPECK: Ends = Ends {
    gender: Fem,
    one: ["йка", "йки", "йке", "йку", "йкой", "йке"],
    few: "йки",
    many: ["ек", "йкам", "йками", "йках"],
};
/// «Одна целая», «пять десятых».
pub(super) const SHARE: Ends = Ends {
    gender: Fem,
    one: ["ая", "ой", "ой", "ую", "ой", "ой"],
    few: "ых",
    many: ["ых", "ым", "ыми", "ых"],
};
/// «Пять человек».
const MAN: Ends = Ends {
    one: ["", "а", "у", "а", "ом", "е"],
    ..BARE
};
/// «Евро» не меняется.
const STILL: Ends = Ends {
    gender: Masc,
    one: [""; 6],
    few: "",
    many: [""; 4],
};

const THOUSAND: Noun = ("тысяч", &HUSH);
pub(super) const HOUR: Noun = ("час", &HARD);
const PERCENT: Noun = ("процент", &HARD);
pub(super) const EURO: Noun = ("евро", &STILL);
const CENT: Noun = ("цент", &HARD);
pub(super) const DOLLAR: Noun = ("доллар", &HARD);
pub(super) const ROUBLE: Noun = ("рубл", &SOFT);
const COPECK: Noun = ("копе", &KOPECK);

pub(super) const MONTHS: [&str; 12] = [
    "января",
    "февраля",
    "марта",
    "апреля",
    "мая",
    "июня",
    "июля",
    "августа",
    "сентября",
    "октября",
    "ноября",
    "декабря",
];

/// Что значит знак или сокращение за числом.
fn unit(sign: &str) -> Option<Noun> {
    Some(match sign {
        "%" => PERCENT,
        "°" | "°C" | "°С" => ("градус", &HARD),
        "€" | "EUR" => EURO,
        "$" | "USD" => DOLLAR,
        "₽" | "руб" | "р" => ROUBLE,
        "£" => ("фунт", &HARD),
        "тыс" => THOUSAND,
        "млн" => ("миллион", &HARD),
        "млрд" => ("миллиард", &HARD),
        "км" => ("километр", &HARD),
        "м" => ("метр", &HARD),
        "см" => ("сантиметр", &HARD),
        "мм" => ("миллиметр", &HARD),
        "кг" => ("килограмм", &HARD),
        "г" | "гр" => ("грамм", &HARD),
        "мг" => ("миллиграмм", &HARD),
        "л" => ("литр", &HARD),
        "мл" => ("миллилитр", &HARD),
        "ч" => HOUR,
        "мин" => ("минут", &WOMAN),
        "сек" => ("секунд", &WOMAN),
        "шт" => ("штук", &HUSH),
        "чел" => ("человек", &MAN),
        "Мбит" => ("мегабит", &BARE),
        "ТБ" => ("терабайт", &BARE),
        "ГБ" => ("гигабайт", &BARE),
        "МБ" => ("мегабайт", &BARE),
        "КБ" | "Кб" => ("килобайт", &BARE),
        "ГГц" => ("гигагерц", &BARE),
        "МГц" => ("мегагерц", &BARE),
        "Гц" => ("герц", &BARE),
        "кВт" => ("киловатт", &BARE),
        "Вт" => ("ватт", &BARE),
        _ => return None,
    })
}

/// Знак вместе со словами за чертой: «м/с», «км/ч», «€/мес».
pub(super) fn sign_of(sign: &str) -> Option<(Noun, &'static str)> {
    let Some((sign, per)) = sign.split_once('/') else {
        return Some((unit(sign)?, ""));
    };
    let per = match per {
        "с" | "сек" => " в секунду",
        "мин" => " в минуту",
        "ч" | "час" => " в час",
        "день" => " в день",
        "мес" => " в месяц",
        "год" => " в год",
        "кг" => " за килограмм",
        "шт" => " за штуку",
        _ => return None,
    };
    Some((unit(sign)?, per))
}

/// Мелочь этих денег.
pub(super) fn change(noun: Noun) -> Option<Noun> {
    match noun.0 {
        "евро" | "доллар" => Some(CENT),
        "рубл" => Some(COPECK),
        _ => None,
    }
}

/// Два, три, четыре, двадцать два: слово при них стоит в единственном числе.
pub(super) fn is_few(n: u64) -> bool {
    (2..=4).contains(&(n % 10)) && !(12..=14).contains(&(n % 100))
}

pub(super) fn is_one(n: u64) -> bool {
    n % 10 == 1 && n % 100 != 11
}

pub(super) fn counted((stem, ends): Noun, n: u64, case: Case) -> String {
    let end = match case {
        _ if is_one(n) => ends.one[case as usize],
        Nom | Acc if is_few(n) => ends.few,
        Nom | Acc | Gen => ends.many[0],
        Dat => ends.many[1],
        Ins => ends.many[2],
        Pre => ends.many[3],
    };
    format!("{stem}{end}")
}

/// От пяти до двадцати и «тридцать» склоняются одинаково.
fn fifth(word: &str, case: Case) -> String {
    match case {
        Nom | Acc => word.to_owned(),
        Ins => format!("{word}ю"),
        _ if word == "восемь" => "восьми".to_owned(),
        _ => format!("{}и", word.trim_end_matches('ь')),
    }
}

/// От одного до девятнадцати.
fn unit_word(n: u64, case: Case, gender: Gender) -> String {
    const FROM_FIVE: [&str; 15] = [
        "пять",
        "шесть",
        "семь",
        "восемь",
        "девять",
        "десять",
        "одиннадцать",
        "двенадцать",
        "тринадцать",
        "четырнадцать",
        "пятнадцать",
        "шестнадцать",
        "семнадцать",
        "восемнадцать",
        "девятнадцать",
    ];
    let forms = match (n, gender) {
        (1, Masc) => ["один", "одного", "одному", "один", "одним", "одном"],
        (1, Fem) => ["одна", "одной", "одной", "одну", "одной", "одной"],
        (1, Neut) => ["одно", "одного", "одному", "одно", "одним", "одном"],
        (2, Fem) => ["две", "двух", "двум", "две", "двумя", "двух"],
        (2, _) => ["два", "двух", "двум", "два", "двумя", "двух"],
        (3, _) => ["три", "трёх", "трём", "три", "тремя", "трёх"],
        (4, _) => [
            "четыре",
            "четырёх",
            "четырём",
            "четыре",
            "четырьмя",
            "четырёх",
        ],
        _ => {
            let at = usize::try_from(n.saturating_sub(5)).unwrap_or(0);
            return fifth(FROM_FIVE[at.min(14)], case);
        }
    };
    forms[case as usize].to_owned()
}

/// От одного до девятисот девяноста девяти.
fn group(n: u64, case: Case, gender: Gender) -> String {
    let straight = matches!(case, Nom | Acc);
    let mut said = Vec::new();
    match n / 100 {
        0 => {}
        1 => said.push(if straight { "сто" } else { "ста" }.to_owned()),
        2 if straight => said.push("двести".to_owned()),
        few @ (3 | 4) if straight => said.push(unit_word(few, case, Masc) + "ста"),
        many => {
            let end = ["сот", "сот", "стам", "сот", "стами", "стах"][case as usize];
            said.push(unit_word(many, case, Masc) + end);
        }
    }
    let (tens, rest) = match n % 100 {
        rest @ 0..=19 => (0, rest),
        both => (both / 10, both % 10),
    };
    match tens {
        0 => {}
        2 => said.push(fifth("двадцать", case)),
        3 => said.push(fifth("тридцать", case)),
        4 => said.push(
            if straight {
                "сорок"
            } else {
                "сорока"
            }
            .to_owned(),
        ),
        9 => said.push(
            if straight {
                "девяносто"
            } else {
                "девяноста"
            }
            .to_owned(),
        ),
        ten => {
            let end = match case {
                Nom | Acc => "десят",
                Ins => "десятью",
                _ => "десяти",
            };
            said.push(unit_word(ten, case, Masc) + end);
        }
    }
    if rest > 0 {
        said.push(unit_word(rest, case, gender));
    }
    said.join(" ")
}

/// Целое словами, до миллиардов.
pub(super) fn cardinal(n: u64, case: Case, gender: Gender) -> String {
    if n == 0 {
        return ["ноль", "ноля", "нолю", "ноль", "нолём", "ноле"][case as usize].to_owned();
    }
    let mut said = Vec::new();
    for (size, noun) in [
        (1_000_000_000, ("миллиард", &HARD)),
        (1_000_000, ("миллион", &HARD)),
        (1_000, THOUSAND),
    ] {
        let count = n / size % 1000;
        if count == 0 {
            continue;
        }
        // «Тысяча двести», а не «одна тысяча двести».
        if count > 1 || !said.is_empty() {
            said.push(group(count, case, noun.1.gender));
        }
        said.push(counted(noun, count, case));
    }
    if !n.is_multiple_of(1000) {
        said.push(group(n % 1000, case, gender));
    }
    said.join(" ")
}

/// Номер по порядку: «двадцать четвёртого», «две тысячи двадцать шестом». Больше 9999 не бывает.
pub(super) fn ordinal(n: u64, case: Case, gender: Gender) -> Option<String> {
    const LOW: [&str; 19] = [
        "перв",
        "втор",
        "трет",
        "четвёрт",
        "пят",
        "шест",
        "седьм",
        "восьм",
        "девят",
        "десят",
        "одиннадцат",
        "двенадцат",
        "тринадцат",
        "четырнадцат",
        "пятнадцат",
        "шестнадцат",
        "семнадцат",
        "восемнадцат",
        "девятнадцат",
    ];
    const TENS: [&str; 8] = [
        "двадцат",
        "тридцат",
        "сороков",
        "пятидесят",
        "шестидесят",
        "семидесят",
        "восьмидесят",
        "девяност",
    ];
    let low = |n: u64| usize::try_from(n).ok().and_then(|n| LOW.get(n - 1));
    // Склоняется последнее слово, остальные стоят как в счёте.
    let (before, stem) = if n == 0 || n > 9999 {
        return None;
    } else if (1..20).contains(&(n % 100)) {
        (n - n % 100, (*low(n % 100)?).to_owned())
    } else if !n.is_multiple_of(10) {
        (n - n % 10, (*low(n % 10)?).to_owned())
    } else if !n.is_multiple_of(100) {
        let ten = usize::try_from(n % 100 / 10 - 2).ok()?;
        (n - n % 100, (*TENS.get(ten)?).to_owned())
    } else if !n.is_multiple_of(1000) {
        let many = n / 100 % 10;
        let stem = match many {
            1 => "сот".to_owned(),
            _ => unit_word(many, Gen, Masc) + "сот",
        };
        (n - n % 1000, stem)
    } else {
        let many = n / 1000;
        let stem = match many {
            1 => "тысячн".to_owned(),
            _ => unit_word(many, Gen, Masc) + "тысячн",
        };
        (0, stem)
    };
    let end = match gender {
        Fem => ["ая", "ой", "ой", "ую", "ой", "ой"],
        Neut => ["ое", "ого", "ому", "ое", "ым", "ом"],
        Masc => ["ый", "ого", "ому", "ый", "ым", "ом"],
    }[case as usize];
    let soft = match gender {
        Fem => ["ья", "ьей", "ьей", "ью", "ьей", "ьей"],
        Neut => ["ье", "ьего", "ьему", "ье", "ьим", "ьем"],
        Masc => ["ий", "ьего", "ьему", "ий", "ьим", "ьем"],
    }[case as usize];
    let end = match &*stem {
        "трет" => soft,
        "втор" | "шест" | "седьм" | "восьм" | "сороков" if end == "ый" => {
            "ой"
        }
        _ => end,
    };
    let mut said = String::new();
    if before > 0 {
        said = cardinal(before, Nom, Masc) + " ";
    }
    Some(said + &stem + end)
}
