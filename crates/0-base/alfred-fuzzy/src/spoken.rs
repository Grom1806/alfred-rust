//! Как хозяин произносит латинское название: русскими буквами, по правилам чтения.
//!
//! Слух пишет только по-русски, а программы подписаны латиницей: «Notion» он слышит как «ноушн»,
//! «OBS» как «о би эс». Побуквенное чтение ([`crate::phonetic_key`]) таких пар не сводит, а
//! держать список известных программ нельзя: завтра хозяин поставит другую. Здесь общие правила:
//! сокращение читается по буквам, слово читается по-английски, у названия из трёх слов первые
//! два часто сокращают. Правила грубые, точности им хватает: дальше работает нечёткое сравнение.

/// Чтений у одного названия не больше этого (обычное, по буквам, сокращённое).
const MAX_READINGS: usize = 3;
/// Сокращение длиннее этого произносят словом.
const MAX_LETTERS: usize = 4;

/// Английские имена букв от `a` до `z`.
const LETTERS: [&str; 26] = [
    "эй",
    "би",
    "си",
    "ди",
    "и",
    "эф",
    "джи",
    "эйч",
    "ай",
    "джей",
    "кей",
    "эл",
    "эм",
    "эн",
    "о",
    "пи",
    "кью",
    "ар",
    "эс",
    "ти",
    "ю",
    "ви",
    "дабл ю",
    "экс",
    "уай",
    "зет",
];

/// Сочетания букв, от длинных к коротким: что написано и что слышно.
const GROUPS: &[(&str, &str)] = &[
    ("tion", "шн"),
    ("sion", "жн"),
    ("ture", "чер"),
    ("igh", "ай"),
    ("tch", "ч"),
    ("chr", "хр"),
    ("ch", "ч"),
    ("sh", "ш"),
    ("ph", "ф"),
    ("th", "т"),
    ("wh", "в"),
    ("wr", "р"),
    ("ck", "к"),
    ("qu", "кв"),
    ("oo", "у"),
    ("ee", "и"),
    ("ea", "и"),
    ("ou", "ау"),
    ("ow", "ау"),
    ("ai", "эй"),
    ("ay", "эй"),
    ("ei", "эй"),
    ("ey", "и"),
    ("au", "о"),
    ("aw", "о"),
    ("oa", "оу"),
    ("ew", "ью"),
    ("ie", "и"),
];

const fn vowel(c: char) -> bool {
    matches!(c, 'a' | 'e' | 'i' | 'o' | 'u' | 'y')
}

/// Долгая ли гласная на месте `i`: за одной согласной немая «e» («drive», «games», «minecraft»)
/// или «tion» («notion»).
fn long(w: &[char], i: usize) -> bool {
    match &w[i + 1..] {
        ['t', 'i', 'o', 'n', ..] => true,
        // «studio», «music»; «writer», «driver».
        [c, v, ..] if w[i] == 'u' => !vowel(*c) && vowel(*v),
        [c, 'e', 'r'] => w[i] == 'i' && !vowel(*c),
        [c, 'e'] | [c, 'e', 's'] => !vowel(*c) && *c != 'x',
        [c, 'e', next, ..] => {
            !vowel(*c) && !vowel(*next) && !matches!(next, 'r' | 'l' | 'n' | 'm' | 't' | 'd')
        }
        _ => false,
    }
}

/// Одно слово (строчные латинские буквы) по-английски.
fn read_word(w: &[char], out: &mut String) {
    let n = w.len();
    let mut i = 0;
    while i < n {
        // «windows»: в конце слова «ow» звучит иначе, чем в середине («power»).
        if w[i..] == ['o', 'w'] || w[i..] == ['o', 'w', 's'] {
            out.push_str(if n - i == 3 { "оус" } else { "оу" });
            return;
        }
        let group = GROUPS
            .iter()
            .find(|(g, _)| g.chars().eq(w[i..].iter().copied().take(g.len())));
        if let Some((g, s)) = group {
            out.push_str(s);
            i += g.len();
            continue;
        }
        let (c, next, last) = (w[i], w.get(i + 1).copied(), i + 1 == n);
        let soft = matches!(next, Some('e' | 'i' | 'y'));
        out.push_str(match c {
            // Немая «e» после согласной: в конце слова, перед «s» («games») и за долгой гласной.
            'e' if n > 3
                && i > 1
                && !vowel(w[i - 1])
                && (last || w[i + 1..] == ['s'] || vowel(w[i - 2]) && long(w, i - 2)) =>
            {
                ""
            }
            'a' if long(w, i) => "эй",
            'i' if long(w, i) => "ай",
            'o' if long(w, i) => "оу",
            'u' if long(w, i) => "ю",
            'a' if next == Some('r') || last => "а",
            // После согласной по-русски пишут «е»: «блендер», «кепкат».
            'a' | 'e' if i > 0 && !vowel(w[i - 1]) => "е",
            'a' | 'e' => "э",
            'u' if next == Some('a') => "у",
            'u' if next != Some('r') => "а",
            'u' => "у",
            'o' => "о",
            'y' if last && n > 1 && w[i - 1] == 'f' || n <= 3 && last => "ай",
            'y' if i == 0 => "й",
            'i' | 'y' => "и",
            'b' => "б",
            'c' if soft => "с",
            'c' | 'k' | 'q' => "к",
            'd' => "д",
            'f' => "ф",
            'g' if soft && i > 0 => "дж",
            'g' => "г",
            'h' => "х",
            'j' => "дж",
            'l' => "л",
            'm' => "м",
            'n' => "н",
            'p' => "п",
            'r' => "р",
            's' => "с",
            't' => "т",
            'v' | 'w' => "в",
            'x' => "кс",
            'z' => "з",
            _ => "",
        });
        i += 1;
    }
}

/// Слово называют по буквам: «OBS», «GPT», «vs».
fn spelled(w: &str) -> bool {
    let n = w.len();
    let caps = w.chars().all(|c| c.is_ascii_uppercase());
    let mute = !w.chars().any(|c| vowel(c.to_ascii_lowercase()));
    (2..=MAX_LETTERS).contains(&n) && (caps || mute) && w.chars().all(|c| c.is_ascii_alphabetic())
}

fn letters(w: &str, out: &mut String) {
    for c in w.chars() {
        let at = (c.to_ascii_lowercase() as usize).wrapping_sub('a' as usize);
        if let Some(name) = LETTERS.get(at) {
            if !out.is_empty() && !out.ends_with(' ') {
                out.push(' ');
            }
            out.push_str(name);
        }
    }
}

/// Части названия: `ChatGPT` это «Chat» и «GPT», `PowerPoint` это «Power» и «Point».
fn parts(name: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut word = String::new();
    let chars: Vec<char> = name.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        let after_small = i > 0 && chars[i - 1].is_ascii_lowercase();
        if !word.is_empty() && (!c.is_ascii_alphabetic() || c.is_ascii_uppercase() && after_small) {
            out.push(std::mem::take(&mut word));
        }
        if c.is_ascii_alphabetic() {
            word.push(c);
        }
    }
    if !word.is_empty() {
        out.push(word);
    }
    out
}

fn read(parts: &[String], out: &mut String) {
    for p in parts {
        if !out.is_empty() {
            out.push(' ');
        }
        if spelled(p) {
            letters(p, out);
        } else {
            let low: Vec<char> = p.chars().map(|c| c.to_ascii_lowercase()).collect();
            read_word(&low, out);
        }
    }
}

/// Как могут произнести название `name` (как оно написано, с прописными): русскими буквами, без
/// повторов. Пусто, если латиницы в нём нет или есть и русские буквы.
#[must_use]
pub fn spoken(name: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    if name.chars().any(|c| c.is_alphabetic() && !c.is_ascii()) {
        return out;
    }
    let parts = parts(name);
    let mut add = |s: String| {
        if !s.is_empty() && out.len() < MAX_READINGS && !out.contains(&s) {
            out.push(s);
        }
    };
    let mut whole = String::new();
    read(&parts, &mut whole);
    add(whole);
    // «Visual Studio Code» зовут «ви эс код».
    if let [first @ .., last] = &parts[..]
        && first.len() == 2
        && !first.iter().any(|p| spelled(p))
    {
        let mut short = String::new();
        for p in first {
            letters(&p[..1], &mut short);
        }
        read(std::slice::from_ref(last), &mut short);
        add(short);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::spoken;

    #[test]
    fn latin_names_are_read_the_way_people_say_them() {
        for (name, said) in [
            ("OBS", "о би эс"),
            ("Notion", "ноушн"),
            ("ChatGPT", "чет джи пи ти"),
            ("Outlook", "аутлук"),
            ("Spotify", "спотифай"),
            ("Google Drive", "гугл драйв"),
            ("Paint", "пэйнт"),
            ("Games", "гэймс"),
            ("Windows Terminal", "виндоус терминел"),
        ] {
            assert_eq!(spoken(name)[0], said, "{name}");
        }
        assert_eq!(spoken("Visual Studio Code")[1], "ви эс коуд");
        assert_eq!(spoken("Блокнот"), Vec::<String>::new());
    }
}
