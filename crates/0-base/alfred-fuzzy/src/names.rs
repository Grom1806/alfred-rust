//! Одно ли это имя: хозяин говорит его в падеже и по-русски, а в списке чатов оно стоит в
//! именительном и бывает латиницей: «от Анны» и «Anna». Имя пишется одними буквами для обоих, а
//! падежи выводятся из имени в списке, поэтому «Али», «Аля», «Оля» и «Алла» остаются разными.

/// Имя короче этого сверяется буква в букву: у «Али» и «Оля» на слух почти всё общее.
const SHORT: usize = 5;

/// Говорит ли `said` об имени `written`. `bent`: имя могло быть в падеже («от Анны», «чат Анны»),
/// иначе это тот, кто написал («написал Али»), и оно стоит как есть.
#[must_use]
pub fn same_name(said: &str, written: &str, bent: bool) -> bool {
    let (said, written) = (spelled(said), spelled(written));
    if said.is_empty() || written.is_empty() {
        return false;
    }
    let same = |form: &str| {
        said == form
            || (form.chars().count().min(said.len()) >= SHORT && loose(&said) == loose(form))
    };
    same(&written) || (bent && cases(&written).iter().any(|form| same(form)))
}

/// Слова, которые только связывают просьбу: «вкладка с погодой», «статья про реку».
const LINKS: &[&str] = &[
    "с",
    "со",
    "про",
    "о",
    "об",
    "где",
    "на",
    "в",
    "во",
    "от",
    "из",
    "и",
    "по",
    "для",
    "там",
    "которая",
    "открыта",
    "была",
    "the",
    "with",
];
/// С таким словом подпись значит обратное: «Сохранить» и «Не сохранять».
const NOT: &[&str] = &[
    "не", "ни", "без", "no", "not", "don", "without", "nicht", "kein", "keine", "ohne",
];

/// Слова подписи или просьбы маленькими буквами, «ё» как «е».
fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .replace('ё', "е")
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Слова просьбы, по которым ищут: без связок, если кроме них что-то есть.
#[must_use]
pub fn telling_words(said: &str) -> Vec<String> {
    let all = words(said);
    let telling: Vec<String> = all
        .iter()
        .filter(|w| !LINKS.contains(&w.as_str()))
        .cloned()
        .collect();
    if telling.is_empty() { all } else { telling }
}

/// Одно ли это слово в подписи: в другом падеже или другими буквами («шопифай» и «Shopify»). Числа
/// сходятся только целиком.
fn one_word(said: &str, written: &str) -> bool {
    let latin = |w: &str| w.chars().any(|c| c.is_ascii_alphabetic());
    let number = |w: &str| w.chars().any(char::is_numeric);
    if number(said) || number(written) {
        return said == written;
    }
    if latin(said) == latin(written) {
        let bent = |a: &str, b: &str| fleeting(a).is_some_and(|a| crate::same_word(&a, b));
        return crate::same_word(said, written) || bent(written, said) || bent(said, written);
    }
    said.chars().count().min(written.chars().count()) > 2
        && (same_name(said, written, true)
            || crate::spoken(written)
                .iter()
                .any(|w| same_name(said, w, true)))
}

/// О подписи ли `written` говорит `said`: каждое слово просьбы в ней стоит, пусть в другом падеже,
/// другими буквами и в другом порядке. Ответ: сколько в подписи слов сверх названных. `None`: какого-то
/// слова нет или подпись это отрицает.
#[must_use]
pub fn says(said: &str, written: &str) -> Option<usize> {
    let (said, there) = (telling_words(said), words(written));
    let denies = |all: &[String]| all.iter().any(|w| NOT.contains(&w.as_str()));
    if said.is_empty() || denies(&said) != denies(&there) {
        return None;
    }
    let known = |s: &String| there.iter().any(|w| one_word(s, w));
    let extra = |w: &&String| !LINKS.contains(&w.as_str()) && !said.iter().any(|s| one_word(s, w));
    said.iter()
        .all(known)
        .then(|| there.iter().filter(extra).count())
}

/// Начинается ли `said` с имени `written`, сказанного целиком и по порядку, пусть в падеже и другими
/// буквами: «договор аренды какая там сумма» и «Договор аренды». Связка не в счёт: «со списком гостей»
/// это «Список гостей». Ответ: сколько слов имени сказано. `None`: сказано не оно.
#[must_use]
pub fn begins_with_name(said: &str, written: &str) -> Option<usize> {
    let link = |w: &String| LINKS.contains(&w.as_str());
    let said = words(said);
    let (mut at, mut count) = (0, 0);
    for word in words(written) {
        let same = |i: usize| one_word(&said[i], &word);
        match (at..said.len()).find(|&i| !link(&said[i]) || same(i)) {
            Some(i) if same(i) => (at, count) = (i + 1, count + 1),
            _ if link(&word) => {}
            _ => return None,
        }
    }
    (count > 0).then_some(count)
}

/// Сколько слов в имени `written`, если `said` называет их все, в любом порядке и падеже: «посмотри, чего
/// там Вебер сказал прочитать» о файле «от Вебера». Числа и пары букв мало, чтобы узнать имя.
#[must_use]
pub fn holds_name(said: &str, written: &str) -> Option<usize> {
    let (said, name) = (words(said), telling_words(written));
    let called = |w: &String| said.iter().any(|s| one_word(s, w));
    let tells = |w: &String| w.chars().filter(|c| c.is_alphabetic()).count() > 2;
    (name.iter().any(tells) && name.iter().all(called)).then_some(name.len())
}

/// Сколько слов имени `written` звучит в `said`, если оба начинаются с одного слова: «сметы, где дороже» и
/// «смета кухня». Короткие вроде «за» не в счёт. `None`: речь о другом.
#[must_use]
pub fn leads_with(said: &str, written: &str) -> Option<usize> {
    let (said, name) = (telling_words(said), telling_words(written));
    let called = |w: &&String| w.chars().count() > 2 && said.iter().any(|s| one_word(s, w));
    let same = one_word(said.first()?, name.first()?);
    same.then(|| name.iter().filter(called).count())
}

/// Те из `all`, кого назвали полнее всех: «договор аренды» важнее «договора». `said`: сколько слов имени
/// сказано, `None`: зовут не его.
pub fn fullest<T>(all: impl IntoIterator<Item = T>, said: impl Fn(&T) -> Option<usize>) -> Vec<T> {
    let (mut most, mut best) = (0, Vec::new());
    for one in all {
        let Some(count) = said(&one).filter(|count| *count >= most) else {
            continue;
        };
        if count > most {
            most = count;
            best.clear();
        }
        best.push(one);
    }
    best
}

/// Слово без беглой гласной: «список» и «списке», «конец» и «конца».
fn fleeting(word: &str) -> Option<String> {
    let ends = [("ок", 'к'), ("ек", 'к'), ("ец", 'ц'), ("ел", 'л')];
    ends.iter().find_map(|(whole, left)| {
        let stem = word.strip_suffix(whole)?;
        (stem.chars().count() > 2).then(|| format!("{stem}{left}"))
    })
}

/// Имя одними латинскими буквами, как бы его ни написали: «Юлия», `Julia` и `Yuliya` совпадают.
fn spelled(word: &str) -> String {
    let word: Vec<char> = word
        .chars()
        .flat_map(char::to_lowercase)
        .filter(|c| c.is_alphanumeric())
        .collect();
    let mut out = String::with_capacity(word.len() + 4);
    let mut at = 0;
    while let Some(&c) = word.get(at) {
        let pair = (c, word.get(at + 1).copied().unwrap_or(' '));
        let (part, step) = match pair {
            ('k', 'h') => ("h", 2),
            ('p', 'h') => ("f", 2),
            ('c', 'k') => ("k", 2),
            ('c', 'h') => ("ch", 2),
            ('c', 'e' | 'i' | 'y') => ("c", 1),
            ('t', 's' | 'z') => ("c", 2),
            ('e', 'e') => ("i", 2),
            ('o', 'o' | 'u') => ("u", 2),
            // Немецкое «sch» это тот же «ш».
            ('s', 'c') if word.get(at + 2) == Some(&'h') => ("sh", 3),
            _ => (letter(c), 1),
        };
        // «Дмитрий» и `Dmitry`: сколько «и» подряд, не важно.
        if part.is_empty() && c.is_alphanumeric() && !matches!(c, 'ь' | 'ъ') {
            out.push(c);
        } else if !(part.starts_with('i') && out.ends_with('i')) {
            out.push_str(part);
        } else {
            out.push_str(&part[1..]);
        }
        at += step;
    }
    out
}

/// Буква в общей записи; пусто: своей записи нет, буква остаётся как есть.
const fn letter(c: char) -> &'static str {
    match c {
        'а' | 'a' | 'ä' => "a",
        'б' | 'b' => "b",
        'в' | 'v' | 'w' => "v",
        'г' | 'g' => "g",
        'д' | 'd' => "d",
        'е' | 'ё' | 'э' | 'e' => "e",
        'ж' => "zh",
        'з' | 'z' => "z",
        'и' | 'й' | 'ы' | 'i' | 'y' | 'j' => "i",
        'к' | 'k' | 'q' | 'c' => "k",
        'л' | 'l' => "l",
        'м' | 'm' => "m",
        'н' | 'n' => "n",
        'о' | 'o' | 'ö' => "o",
        'п' | 'p' => "p",
        'р' | 'r' => "r",
        'с' | 's' => "s",
        'т' | 't' => "t",
        'у' | 'u' | 'ü' => "u",
        'ф' | 'f' => "f",
        'х' | 'h' => "h",
        'ц' => "c",
        'ч' => "ch",
        'ш' | 'щ' => "sh",
        'ю' => "iu",
        'я' => "ia",
        'x' => "ks",
        _ => "",
    }
}

/// Запись на слух для длинных имён: «Магомед» и «Магамед», «Мухаммад» и «Мухамад».
fn loose(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars().map(|c| if c == 'o' { 'a' } else { c }) {
        if !out.ends_with(c) {
            out.push(c);
        }
    }
    out
}

/// Падежи имени в общей записи. «Али» и «Лео» не склоняются.
fn cases(name: &str) -> Vec<String> {
    let with = |stem: &str, ends: &[&str]| -> Vec<String> {
        ends.iter().map(|end| format!("{stem}{end}")).collect()
    };
    if let Some(stem) = name.strip_suffix("aia") {
        return with(stem, &["oi", "uiu"]);
    }
    if let Some(stem) = name.strip_suffix("ia") {
        return with(stem, &["i", "e", "iu", "ei", "iei"]);
    }
    if let Some(stem) = name.strip_suffix('a') {
        return with(stem, &["i", "e", "u", "oi", "ei"]);
    }
    if let Some(stem) = name.strip_suffix('i') {
        if name.len() < 4 {
            return Vec::new();
        }
        let mut all = with(name, &["a", "u", "em", "m"]);
        all.extend(with(stem, &["em", "e", "ogo", "omu", "om"]));
        return all;
    }
    if name.ends_with(['e', 'o', 'u']) {
        return Vec::new();
    }
    let mut all = with(name, &["a", "u", "om", "em", "e", "im", "ia", "iu", "i"]);
    // Беглая гласная: Павел и Павла, Лев и Льва.
    let fleeting = [("el", "l"), ("ec", "c"), ("ok", "k"), ("ek", "k")];
    let short = (name == "lev").then(|| "lv".to_owned());
    let stem = short.or_else(|| {
        fleeting
            .iter()
            .find_map(|(whole, left)| Some(format!("{}{left}", name.strip_suffix(whole)?)))
    });
    if let Some(stem) = stem {
        all.extend(with(&stem, &["a", "u", "om", "em", "e"]));
    }
    all
}

#[cfg(test)]
mod tests {
    use super::{begins_with_name, fullest, holds_name, leads_with, same_name, says};

    #[test]
    fn a_label_is_known_by_its_words() {
        for (said, written, extra) in [
            ("историю города", "История города Гейдельберг", 1),
            ("в корзину", "Корзина", 0),
            ("про реку Неккар", "Неккар (река)", 0),
            ("шопифай заказы", "Заказы · Shopify", 0),
            ("урок 12", "Урок 12", 0),
            ("в списке гостей", "Список гостей", 0),
        ] {
            assert_eq!(says(said, written), Some(extra), "{said}: {written}");
        }
        for (said, written) in [
            ("сохранить", "Не сохранять"),
            ("не сохранять", "Сохранить"),
            ("урок 1", "Урок 12"),
            ("удалить черновик", "Черновик"),
            ("группа B", "Группа C"),
            ("", "Почта"),
        ] {
            assert_eq!(says(said, written), None, "{said}: {written}");
        }
    }

    #[test]
    fn files_of_one_kind_are_known_by_their_first_word() {
        for (said, written, count) in [
            ("сметы где дороже", "смета кухня", Some(1)),
            ("смете на кухню сколько за плитку", "смета кухня", Some(2)),
            ("записке там же", "Записка учительницы", Some(1)),
            ("кухни где дороже", "смета кухня", None),
            ("", "смета", None),
        ] {
            assert_eq!(leads_with(said, written), count, "{said}: {written}");
        }
    }

    #[test]
    fn a_name_said_whole_is_known_inside_a_request() {
        for (said, written, count) in [
            ("консультации во сколько завтра физика", "консультации", 1),
            ("договор аренды какая там сумма", "Договор аренды", 2),
            ("договор аренды какая там сумма", "Договор", 1),
            ("план неделю что там", "План на неделю", 2),
            ("заказы шопифай сколько их", "Заказы Shopify", 2),
            ("лаба 3 что задали", "лаба_3", 2),
            ("со списком гостей сколько там", "Список гостей", 2),
            ("вебера что там прочитать", "от Вебера", 1),
        ] {
            assert_eq!(
                begins_with_name(said, written),
                Some(count),
                "{said}: {written}"
            );
        }
        for (said, written) in [
            ("договор какая там сумма", "Договор аренды"),
            ("какая сумма в договоре", "Договор"),
            ("лаба 3 что задали", "лаба 2"),
            ("", "Договор"),
            ("договор", ""),
        ] {
            assert_eq!(begins_with_name(said, written), None, "{said}: {written}");
        }
        for (said, written, count) in [
            (
                "сколько человек в списке гостей и кто не ест рыбу",
                "Список гостей",
                2,
            ),
            ("посмотри чего там вебер сказал прочитать", "от Вебера", 1),
            ("глянь записку от нины", "записка от Нины", 2),
        ] {
            assert_eq!(holds_name(said, written), Some(count), "{said}: {written}");
        }
        for (said, written) in [
            ("сколько человек в списке", "Список гостей"),
            ("сколько будет 1 плюс 2", "1"),
            ("какая погода", "по"),
        ] {
            assert_eq!(holds_name(said, written), None, "{said}: {written}");
        }
        let names = ["Договор", "Договор аренды", "договор_аренды", "Смета"];
        let best = fullest(names, |n| begins_with_name("договор аренды там что", n));
        assert_eq!(best, ["Договор аренды", "договор_аренды"]);
    }

    #[test]
    fn a_name_is_known_in_any_case_and_letters() {
        for (said, written) in [
            ("анны", "Анна"),
            ("анне", "Anna"),
            ("анной", "Анна"),
            ("али", "Ali"),
            ("иваном", "Ivan"),
            ("алексея", "Alexey"),
            ("дмитрию", "Dmitry"),
            ("марией", "Мария"),
            ("марии", "Maria"),
            ("юлии", "Julia"),
            ("ильёй", "Илья"),
            ("игорем", "Игорь"),
            ("павла", "Павел"),
            ("петровой", "Петрова"),
            ("магамеда", "Магомед"),
            ("саши", "Саша"),
        ] {
            assert!(same_name(said, written, true), "{said} {written}");
        }
        for (said, written) in [("али", "Али"), ("аня", "Anya"), ("юсуф", "Yusuf")] {
            assert!(same_name(said, written, false), "{said} {written}");
        }
    }

    /// Проба ревизора: «что написал Али» подходило и к «Оля», и к «Алла».
    #[test]
    fn names_alike_by_ear_stay_apart() {
        for other in ["Оля", "Алла", "Аля", "Alla", "Olya", "Алина", "Борис"] {
            assert!(!same_name("али", other, false), "{other}");
        }
        for (said, written) in [
            ("ольга", "Олег"),
            ("алины", "Алёна"),
            ("анна", "Иван"),
            ("али", "Олег"),
            ("аля", "Али"),
            ("марина", "Мария"),
        ] {
            assert!(!same_name(said, written, true), "{said} {written}");
        }
    }
}
