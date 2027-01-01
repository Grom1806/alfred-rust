//! Напоминание снимается только по слову хозяина, и только то, которое он назвал.

use alfred_domain::{ActionKind, WaitOp, WaitPick};

use super::{STEM, Sources, numbers, words};

/// Начала слов, которыми просят снять.
const OFF: &[&str] = &[
    "отмен",
    "убер",
    "убра",
    "удал",
    "сними",
    "снять",
    "сброс",
    "отключ",
    "выключ",
    "хватит",
    "перестан",
    "прекрат",
    "cancel",
    "remove",
    "delete",
    "stop",
];
/// Переставить напоминание значит снять прежнее и поставить новое.
const MOVE: &[&str] = &[
    "перенес",
    "передвин",
    "сдвин",
    "отлож",
    "перестав",
    "поменя",
    "измен",
    "move",
    "postpone",
    "reschedule",
    "change",
];
const NOUN: &[&str] = &["напомина", "будильник", "remind", "alarm"];
/// За этими словами названо, о чём напоминание или на какое время.
const ABOUT: &[&str] = &[
    "про",
    "о",
    "об",
    "обо",
    "на",
    "в",
    "во",
    "которое",
    "about",
    "for",
    "at",
];
/// Слова просьбы, которые напоминание не называют.
const FILLER: &[&str] = &[
    "мне",
    "мое",
    "мой",
    "мои",
    "это",
    "этот",
    "его",
    "свое",
    "одно",
    "единственное",
    "больше",
    "уже",
    "сейчас",
    "теперь",
    "пока",
    "совсем",
    "вообще",
    "не",
    "надо",
    "нужно",
    "нужен",
    "нужны",
    "можешь",
    "можете",
    "можно",
    "пожалуйста",
    "альфред",
    "там",
    "и",
    "а",
    "же",
    "ты",
    "вы",
    "я",
    "меня",
    "у",
    "спасибо",
    "the",
    "my",
    "this",
    "please",
    "not",
    "me",
    "час",
    "часа",
    "часов",
];

/// После этих слов напоминание только упомянуто.
const ASIDE: &[&str] = &[
    "с",
    "чтобы",
    "где",
    "пока",
    "когда",
    "with",
    "where",
    "while",
];

/// Снимает ли шаг напоминание.
pub(crate) fn drops_reminder(kind: &ActionKind) -> bool {
    matches!(kind, ActionKind::Wait { op }
        if matches!(**op, WaitOp::Cancel(WaitPick::Reminder(_))))
}

/// Речь о напоминаниях, которые уже могут стоять: «перенеси напоминание», «отмени про цветы».
pub(crate) fn about_reminders(task: &str) -> bool {
    let said = tokens(task);
    noun_in(&said).is_some() || off_about(&said).is_some()
}

/// Просил ли хозяин снять то напоминание, которое снимает мозг. Назвал он одно, а мозг не назвал
/// никакого или назвал другое, значит, снимется чужое: такой шаг не делается. `set`: что стоит и видел
/// мозг.
pub(super) fn off_asked(sources: &Sources, task: &str, about: &str, set: &[Box<str>]) -> bool {
    let asked = asked_about(task);
    let brain: Vec<String> = tokens(about).into_iter().filter(|w| telling(w)).collect();
    let spared = spared(task);
    if !spared.is_empty() && (brain.is_empty() || brain.iter().any(|w| told(&spared, w))) {
        return false;
    }
    if brain.is_empty() {
        return !asked.is_empty() && asked.iter().all(Vec::is_empty);
    }
    // Сказанное в других частях просьбы («таблетки я уже выпил») напоминание не называет.
    let by_words = |named: &Vec<String>| {
        let said = hours(named);
        brain
            .iter()
            .any(|w| same_hour(w, &said, task) || told(named, w))
    };
    names_all(sources, task, about) && asked.iter().any(by_words)
        || spared.is_empty() && by_sense(&asked, task, &brain, set)
}

/// Мозг выбрал по смыслу: «про доктора», а то и единственное, какое стоит, если хозяин его никак не
/// назвал. Но если слова хозяина сами подходят к какому-то из напоминаний, выбора у мозга нет, а час,
/// которого ни у одного нет, значит, что хозяин говорит о чём-то другом.
fn by_sense(asked: &[Vec<String>], task: &str, brain: &[String], set: &[Box<str>]) -> bool {
    let set: Vec<Vec<String>> = set.iter().map(|row| tokens(row)).collect();
    let mut picked = set.iter().filter(|row| brain.iter().all(|w| told(row, w)));
    let (Some(picked), None) = (picked.next(), picked.next()) else {
        return false;
    };
    asked.iter().any(|named| {
        let said = hours(named);
        let fits = |row: &Vec<String>| {
            let is_his = |w: &&String| told(row, w) || is_part_of_day(w, row);
            let words = named.iter().filter(is_his).count();
            words + row.iter().filter(|w| same_hour(w, &said, task)).count()
        };
        match set.iter().map(fits).max() {
            Some(best) if best > 0 => fits(picked) == best,
            // Не подошло ни одно: по смыслу выбирают из нескольких. А «про цветы», когда стоит одно и
            // оно про врача, это не согласие его снять.
            _ => said.is_empty() && named.is_empty() == (set.len() == 1),
        }
    })
}

/// Может ли он говорить об этом напоминании, хотя «отмени напоминание» в просьбе нет: «таблетки я уже
/// выпил, не дёргай меня». Просил ли он вообще что-то снять, решает судья, а код следит, чтобы не
/// сняли соседнее: слова хозяина не подходят к другому лучше, чем к выбранному.
pub(super) fn may_mean(task: &str, about: &str, set: &[Box<str>]) -> bool {
    // Что снять, он назвал сам, и это уже сверено.
    if !asked_about(task).is_empty() {
        return false;
    }
    let telling = |text: &str| -> Vec<String> {
        let all = tokens(text).into_iter();
        all.filter(|w| telling(w)).collect()
    };
    let (brain, said, spared) = (telling(about), telling(task), spared(task));
    if brain.iter().any(|w| told(&spared, w)) {
        return false;
    }
    if brain.is_empty() {
        return set.len() == 1 && spared.is_empty();
    }
    let set: Vec<Vec<String>> = set.iter().map(|row| tokens(row)).collect();
    let mut picked = set.iter().filter(|row| brain.iter().all(|w| told(row, w)));
    let (Some(picked), None) = (picked.next(), picked.next()) else {
        return false;
    };
    let his_hours = hours(&said);
    let fits = |row: &Vec<String>| {
        let is_his = |w: &&String| told(row, w) || is_part_of_day(w, row);
        let at = row.iter().filter(|w| same_hour(w, &his_hours, task));
        said.iter().filter(is_his).count() + at.count()
    };
    brain.iter().all(|w| told(&said, w)) || set.iter().all(|row| fits(row) <= fits(picked))
}

/// «Утреннее» это то, что стоит на семь утра. В `row` час стоит за «в».
fn is_part_of_day(word: &str, row: &[String]) -> bool {
    const PARTS: [(&str, std::ops::Range<u8>); 5] = [
        ("утрен", 4..12),
        ("дневн", 11..18),
        ("вечер", 17..24),
        ("ночн", 22..24),
        ("ночн", 0..6),
    ];
    let mut at = row.windows(2).filter(|pair| pair[0] == "в");
    let hour = at.find_map(|pair| pair[1].parse::<u8>().ok());
    hour.is_some_and(|hour| {
        let is_it = |(start, hours): &(&str, std::ops::Range<u8>)| {
            word.starts_with(start) && hours.contains(&hour)
        };
        PARTS.iter().any(is_it)
    })
}

/// Числа, которыми названо напоминание, цифрами и словами.
fn hours(named: &[String]) -> Vec<String> {
    let named = named.join(" ");
    let mut said = numbers(&named);
    said.extend(alfred_intent::numbers_said(&named));
    said.retain(|n| !n.is_empty());
    said
}

fn told(words: &[String], word: &str) -> bool {
    words.iter().any(|n| same_word(n, word))
}

/// Что хозяин велел не трогать: «все, кроме таблеток», «не про таблетки, а про врача», «а про
/// таблетки оставь».
fn spared(task: &str) -> Vec<String> {
    let said = tokens(task);
    let is = |i: usize, list: &[&str]| said.get(i).is_some_and(|w| list.contains(&w.as_str()));
    // Граница мысли: «…, а про таблетки оставь».
    let bound = |i: usize| is(i, &["а", "но", "but"]);
    let mut out = Vec::new();
    for i in 0..said.len() {
        let keeps = starts(&said[i], &["остав", "keep", "leave"]);
        let except = is(i, &["кроме", "except"]);
        let not_it = is(i, &["не", "not"]) && is(i + 1, ABOUT);
        if keeps || except || not_it {
            out.extend((i + 1..said.len()).take_while(|&k| !bound(k)));
        }
        if keeps {
            out.extend(
                (0..i)
                    .rev()
                    .take_while(|&k| !bound(k) && !starts(&said[k], OFF)),
            );
        }
    }
    let left = out.into_iter().map(|k| said[k].clone());
    left.filter(|w| telling(w)).collect()
}

fn tokens(text: &str) -> Vec<String> {
    text.to_lowercase()
        .replace('ё', "е")
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

fn starts(word: &str, list: &[&str]) -> bool {
    list.iter().any(|s| word.starts_with(s))
}

/// Говорит ли слово, о каком напоминании речь.
fn telling(word: &str) -> bool {
    !FILLER.contains(&word)
        && !ABOUT.contains(&word)
        && ![OFF, MOVE, NOUN].iter().any(|list| starts(word, list))
}

/// Просьбы снять или переставить напоминание: слова, которыми хозяин назвал каждое; пусто, если никак
/// не назвал. Напоминание и «отмени» должны стоять в одной части просьбы, а в следующей хватит «про»:
/// «напоминание про фильтр перенеси на семь, а про лампочку убери».
fn asked_about(task: &str) -> Vec<Vec<String>> {
    let low = task.to_lowercase().replace(", что про", " что про");
    let parts: Vec<Vec<String>> = low
        .split([',', '.', ';', '!', '?', '\n'])
        .flat_map(|part| part.split(" и "))
        .map(tokens)
        .collect();
    let mut asked = Vec::new();
    let mut spoken_of = false;
    for (i, said) in parts.iter().enumerate() {
        let named = without_new_time(said);
        if asks_off(said) {
            asked.extend(names_of(&named, &parts[i + 1..]));
        } else if spoken_of && let Some(about) = short_of(&named) {
            asked.push(tell_apart(&named[about + 1..]));
        }
        spoken_of |= noun_in(said).is_some();
    }
    asked
}

/// Просьба переставить без нового срока: «на семь» в «перенеси напоминание про фильтр на семь»
/// напоминание не называет, иначе снялось бы то, что стоит на семь. Новый срок стоит последним или
/// сразу за «перенеси», а прежний час называет: «напоминание на семь перенеси на восемь».
fn without_new_time(said: &[String]) -> Vec<String> {
    let Some(verb) = said.iter().position(|w| starts(w, MOVE)) else {
        return said.to_vec();
    };
    let ends = |w: &String| {
        ABOUT.contains(&w.as_str()) || [OFF, MOVE, NOUN].iter().any(|list| starts(w, list))
    };
    let to = (0..said.len()).filter(|&i| said[i] == "на" || said[i] == "to");
    let to: Vec<std::ops::Range<usize>> = to
        .map(|i| {
            let end = said[i + 1..].iter().position(ends);
            i..end.map_or(said.len(), |n| i + 1 + n)
        })
        .collect();
    let timed = |at: &std::ops::Range<usize>| !hours(&said[at.clone()]).is_empty();
    let next = to.iter().find(|at| at.start == verb + 1);
    let new = next.filter(|at| at.end < said.len()).or(to.last());
    let old = |i: usize| {
        !to.iter()
            .any(|at| at.contains(&i) && (Some(at) == new || !timed(at)))
    };
    let left = said.iter().enumerate().filter(|&(i, _)| old(i));
    left.map(|(_, w)| w.clone()).collect()
}

fn tell_apart(said: &[String]) -> Vec<String> {
    said.iter().filter(|w| telling(w)).cloned().collect()
}

/// Как названо напоминание в части `said`, которая просит его снять; `more` это части за ней.
fn names_of(said: &[String], more: &[Vec<String>]) -> Option<Vec<String>> {
    let Some(noun) = said.iter().position(|w| starts(w, NOUN)) else {
        // «Отмени про цветы»: названо то, что стоит за «про».
        return Some(tell_apart(&said[off_about(said)? + 1..]));
    };
    // «Утреннее напоминание», «напоминание купить хлеб», «про врача напоминание».
    let mut named: Vec<String> = said
        .iter()
        .enumerate()
        .filter(|&(i, w)| {
            let after = i > 0 && ABOUT.contains(&said[i - 1].as_str());
            telling(w) && (i > noun || i + 1 == noun || after)
        })
        .map(|(_, w)| w.clone())
        .collect();
    // «Отмени напоминание, про врача которое».
    let more = more
        .iter()
        .take_while(|p| p.first().is_some_and(|w| ABOUT.contains(&w.as_str())));
    named.extend(more.flatten().filter(|w| telling(w)).cloned());
    Some(named)
}

/// Где стоит «про» в «а про лампочку убери»: о напоминаниях речь шла раньше. «Удали письмо про
/// таблетки» называет другое.
fn short_of(said: &[String]) -> Option<usize> {
    let about = said
        .iter()
        .position(|w| ["про", "о", "об"].contains(&w.as_str()))?;
    let bare = |w: &String| !telling(w) || ["то", "еще"].contains(&w.as_str());
    let asks = (0..said.len()).any(|i| drops(said, i));
    (asks && said[..about].iter().all(bare)).then_some(about)
}

/// Просит ли слово `i` снять или переставить.
fn drops(said: &[String], i: usize) -> bool {
    let denied = i > 0 && ["не", "not"].contains(&said[i - 1].as_str());
    !denied && (starts(&said[i], OFF) || starts(&said[i], MOVE))
}

/// Где в части названо напоминание. «Удали письмо с напоминанием», «выключи звук чтобы напоминание не
/// мешало»: речь не о нём.
fn noun_in(said: &[String]) -> Option<usize> {
    let aside = |i: usize| i > 0 && ASIDE.contains(&said[i - 1].as_str());
    (0..said.len()).find(|&i| starts(&said[i], NOUN) && !aside(i))
}

/// Где стоит «про» в «отмени про цветы», «отмени то, что про цветы».
fn off_about(said: &[String]) -> Option<usize> {
    let off = said.iter().position(|w| starts(w, &["отмен", "cancel"]))?;
    let about = said.iter().position(|w| w == "про" || w == "about")?;
    let near = |w: &String| ["то", "тот", "ту", "что", "the", "one"].contains(&w.as_str());
    let whole = off < about && said[off + 1..about].iter().all(near);
    (whole && off.checked_sub(1).is_none_or(|i| said[i] != "не")).then_some(about)
}

fn asks_off(said: &[String]) -> bool {
    if off_about(said).is_some() {
        return true;
    }
    let denied = |i: usize| i > 0 && ["не", "not"].contains(&said[i - 1].as_str());
    let asks = said.first().is_some_and(|w| w == "как" || w == "how");
    !asks
        && noun_in(said).is_some()
        && (0..said.len()).any(|i| {
            // «Не напоминай» и «напоминание больше не нужно» тоже просьба.
            drops(said, i) || denied(i) && starts(&said[i], &["напоминай", "нужн", "надо"])
        })
}

/// Все слова и часы мозга есть в просьбе хозяина.
fn names_all(sources: &Sources, task: &str, about: &str) -> bool {
    let mut said = numbers(task);
    said.extend(alfred_intent::numbers_said(task));
    tokens(about)
        .iter()
        .filter(|w| w.starts_with(|c: char| c.is_ascii_digit()))
        .all(|w| w == "00" || same_hour(w, &said, task))
        && words(about).iter().all(|w| sources.named(w))
}

/// Час мозга это час хозяина: «9 вечера» мозг пишет как 21, а «9 утра» так не пишется.
fn same_hour(word: &str, said: &[String], task: &str) -> bool {
    let evening = word.parse::<u8>().ok().filter(|h| (13..24).contains(h));
    let morning = tokens(task).iter().any(|w| w == "утра" || w == "утром");
    said.iter()
        .any(|n| n == word || evening.is_some_and(|h| !morning && *n == (h - 12).to_string()))
}

/// Одно ли это слово в разной форме, в том числе короткое: «чай» и «чая».
fn same_word(said: &str, word: &str) -> bool {
    let long = word.chars().count();
    let stem: String = word.chars().take(STEM.min(long.max(3) - 1)).collect();
    said.starts_with(&stem)
}
