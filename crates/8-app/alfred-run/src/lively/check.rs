//! Какие фразы можно говорить по-разному и годится ли сочинённый вариант.

/// С такими словами фраза звучит всегда одинаково: деньги, отправка, удаление, коды и пароли,
/// согласие, отказы защиты, питание компьютера и чужие программы.
/// Сюда же признания, что вышло не всё или не проверено.
const CAREFUL: [&str; 61] = [
    "не увер",
    "не все",
    "не сохран",
    "проверить не",
    "проверьте",
    "сработает",
    "сохранить ли",
    "«да»",
    "удали",
    "удаля",
    "удален",
    "удалю",
    "стер",
    "стир",
    "сотр",
    "корзин",
    "забы",
    "забу",
    "очист",
    "деньг",
    "денег",
    "оплат",
    "куп",
    "отправ",
    "посл",
    "парол",
    "код",
    "вход",
    "учетн",
    "соглас",
    "разреш",
    "защит",
    "личн",
    "частн",
    "чуж",
    "банк",
    "администрат",
    "издател",
    "устан",
    "ставлю",
    "компьютер",
    "спящ",
    "десять секунд",
    "заблокир",
    "тест",
    "наугад",
    "не нажал",
    "не напечатал",
    "не ввожу",
    "не буду",
    "не стан",
    "не делаю",
    "не трог",
    "не выполняю",
    "не читаю",
    "нельзя",
    "без вас",
    "остановился",
    "мозг",
    "{detail}",
    "{why}",
];

/// Длиннее этого фраза объясняет, что делать дальше: её слова подобраны, и звучит она редко.
const LONG: usize = 70;

/// Смысл держится на этих словах: сколько разных есть во фразе, столько же и тех же в варианте.
const KEPT: [&str; 49] = [
    "откры",
    "закры",
    "сверн",
    "разверн",
    "включ",
    "выключ",
    "громч",
    "тише",
    "больше",
    "меньше",
    "ярч",
    "темн",
    "светл",
    "вперед",
    "назад",
    "начал",
    "середин",
    "следующ",
    "предыдущ",
    "перв",
    "втор",
    "друг",
    "лев",
    "прав",
    "быстр",
    "медлен",
    "крупн",
    "мельч",
    "наушник",
    "колон",
    "пауз",
    "продолж",
    "верн",
    "отмен",
    "увер",
    "провер",
    "уже",
    "сохран",
    "запис",
    "копи",
    "снова",
    "запомн",
    "напом",
    "запуск",
    "запущ",
    "пуст",
    "невозм",
    "неудач",
    "нескольк",
];

/// То же самое другими словами: слева, как ещё говорят, справа слово из [`KEPT`].
const ALSO: [(&str, &str); 7] = [
    ("и так ", "уже "),
    ("перед вами", "открыт"),
    ("на экране", "открыт"),
    ("прибав", "громч"),
    ("убав", "тише"),
    ("буду помнить", "запомнил"),
    ("на заметку", "запомнил"),
];

/// Чего фраза не говорила, того и вариант не скажет: сомнений и обещаний.
const ADDED: [&str; 15] = [
    "не искал",
    "кажется",
    "наверн",
    "похоже",
    "возможно",
    "вроде",
    "почти",
    "сейчас",
    "скоро",
    "потом",
    "попроб",
    "пыта",
    "сделаю",
    "ошибк",
    "част",
];

/// То же целыми словами: они меняют, сколько сделано и сделано ли вообще.
const TWISTS: [&str; 7] = ["все", "всех", "весь", "только", "лишь", "бы", "успел"];

/// Признание неудачи сочинителю не отдают: лишнее слово в нём уже ложь. Другие слова для него
/// есть только в запасе первого дня.
const FAILED: &str = "не удал";

/// Этого Альфред не говорит никогда.
const NEVER: [&str; 5] = ["музык", "песн", "песен", "альфред", "хозяин"];
const TO_THOU: [&str; 11] = [
    "ты",
    "тебя",
    "тебе",
    "тобой",
    "твой",
    "твоя",
    "твое",
    "твои",
    "давай",
    "смотри",
    "держи",
];
const DENIALS: [&str; 6] = ["не", "нет", "ни", "без", "нельзя", "никак"];

fn plain(text: &str) -> String {
    text.to_lowercase().replace('ё', "е")
}

/// Слова со знаками внутри: «Wi-Fi», «{1}:{2}», «{target}». Кавычки остаются при месте.
fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split_whitespace()
        .map(|w| w.trim_matches(['.', ',', '!', ':', ';', '(', ')']))
        .filter(|w| !w.is_empty())
}

/// Можно ли говорить эту фразу по-разному.
pub(super) fn may_vary(text: &str) -> bool {
    let text = plain(text);
    !text.contains('?') && !CAREFUL.iter().any(|c| text.contains(c))
}

/// Сочинять ли варианты для фразы кода.
pub(super) fn varies(shape: &str) -> bool {
    shape.chars().count() <= LONG && may_vary(shape)
}

/// Отдавать ли фразу сочинителю.
pub(super) fn composed(shape: &str) -> bool {
    varies(shape) && !plain(shape).contains(FAILED)
}

/// Места по порядку, каждое со словом перед ним: оно держит падеж и смысл («через {n} {word}»).
/// Имя программы не склоняется, взятое в кавычки тоже: им слово рядом не нужно.
fn places(text: &str) -> Vec<(&str, &str)> {
    let mut before = "";
    let mut found = Vec::new();
    for word in words(text) {
        if word.contains('{') {
            let alone = word.contains("{name}") || word.starts_with('«');
            found.push((if alone { "" } else { before }, word));
        }
        before = word;
    }
    found
}

fn quoted(text: &str) -> Vec<&str> {
    text.split('«')
        .skip(1)
        .filter_map(|q| q.split('»').next())
        .collect()
}

/// Латиница и числа вне мест: названия, их не меняют.
fn foreign(text: &str) -> Vec<&str> {
    let ours = |w: &&str| !w.contains('{') && w.contains(|c: char| c.is_ascii_alphanumeric());
    let mut found: Vec<&str> = words(text).filter(ours).collect();
    found.sort_unstable();
    found
}

fn length(text: &str) -> usize {
    let blanks: usize = words(text)
        .filter(|w| w.contains('{'))
        .map(|w| w.chars().count())
        .sum();
    text.chars().count().saturating_sub(blanks)
}

/// Числа на местах, «не» или цифры: тут цена чужого слова выше, и лишнего варианту не прощают.
fn strict(plain: &str) -> bool {
    let named = |w: &str| w.contains("{name}") || w.starts_with('«');
    words(plain).any(|w| {
        DENIALS.contains(&w) || w.contains(char::is_numeric) || w.contains('{') && !named(w)
    })
}

type Fault = (bool, &'static str);

fn first(faults: &[Fault]) -> Option<&'static str> {
    faults.iter().find(|(bad, _)| *bad).map(|(_, why)| *why)
}

/// Почему `variant` не годится на место `shape` (обе с местами), о смысле не судя.
pub(super) fn misshapen(shape: &str, variant: &str) -> Option<&'static str> {
    let (was, now) = (plain(shape), plain(variant));
    let written = |c: char| {
        c.is_alphanumeric()
            || c.is_ascii_punctuation() && !"*_#`<>|\\\"".contains(c)
            || " «»".contains(c)
    };
    // Короткому «Готово.» нужен запас, иначе по-другому его не сказать.
    let room = if strict(&was) { 14 } else { 20 };
    first(&[
        (now == was, "та же фраза"),
        (!may_vary(variant), "осторожное слово или вопрос"),
        (!variant.ends_with(['.', '!']), "нет точки"),
        (!variant.chars().all(written), "лишние знаки"),
        (
            length(variant) > (length(shape) * 3 / 2).max(length(shape) + room),
            "длинно",
        ),
        (places(&now) != places(&was), "места или слово перед ними"),
        (quoted(variant) != quoted(shape), "кавычки"),
        (foreign(variant) != foreign(shape), "латиница или числа"),
        (NEVER.iter().any(|n| now.contains(n)), "запретное слово"),
        (words(&now).any(|w| TO_THOU.contains(&w)), "на «ты»"),
    ])
}

/// Почему сочинённое `variant` нельзя сказать вместо `shape`. `None`: говорит то же самое.
pub(super) fn fault(shape: &str, variant: &str) -> Option<&'static str> {
    let (was, now) = (plain(shape), plain(variant));
    let meant = |text: &str| {
        let also = ALSO.iter();
        let text = also.fold(text.to_owned(), |t, (also, word)| t.replace(also, word));
        KEPT.map(|s| text.contains(s))
    };
    let denials = |text: &str| words(text).filter(|w| DENIALS.contains(w)).count();
    // «Всё, открыл» говорит о конце дела, а не о том, что открыто всё.
    let told = now.strip_prefix("все, ").unwrap_or(&now);
    let twisted =
        |t: &&str| words(told).any(|w| w == *t) && !words(&was).any(|w| w == *t || w == "готово");
    misshapen(shape, variant).or_else(|| {
        first(&[
            (was.contains(FAILED), "признание неудачи"),
            (denials(&now) != denials(&was), "«не»"),
            (meant(&now) != meant(&was), "другой смысл"),
            (
                ADDED.iter().any(|a| now.contains(a) && !was.contains(a))
                    || TWISTS.iter().any(twisted),
                "добавлено лишнее",
            ),
        ])
    })
}
