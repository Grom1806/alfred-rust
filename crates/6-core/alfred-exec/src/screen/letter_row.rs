//! Какую переписку назвал хозяин. Строка списка чатов это имя, а дальше начало чужого сообщения:
//! «Анна, 2 новых, удалила фото». Именем в просьбе считается только слово на месте имени: рядом с
//! «написал», после «от» и «чат» или сразу после «прочитай». Иначе «что» открыло бы «Борис, что
//! делаешь», а «прочитай» открыло бы «Прочитай договор.exe».

use alfred_fuzzy::same_name;

use super::leave::about_letters;

/// Кто пишет, стоит рядом с этими словами в именительном падеже. Начала слов.
const WRITES: &[&str] = &[
    "написал",
    "напиш",
    "писал",
    "пишет",
    "пишут",
    "ответил",
    "отвечает",
    "прислал",
    "присылал",
    "отправил",
    "скинул",
    "говорит",
    "сказал",
    "спросил",
    "спрашива",
    "просит",
    "просил",
    "хочет",
    "хотел",
    "wrote",
    "write",
    "sent",
    "said",
    "says",
    "asks",
    "asked",
    "schrieb",
    "schreibt",
    "sagt",
    "schickt",
];
/// После этих слов имя стоит в падеже. Начала слов.
const OF: &[&str] = &[
    "диалог",
    "бесед",
    "групп",
    "канал",
    "личк",
    "прочит",
    "прочт",
    "читай",
    "почитай",
    "зачит",
    "озвуч",
    "откро",
    "покаж",
    "найди",
    "посмотр",
    "глян",
    "провер",
    "зайди",
    "read",
    "open",
    "show",
    "check",
    "conversation",
    "group",
    "channel",
    "lies",
    "zeig",
    "gruppe",
];
/// То же целыми словами.
const OF_WORDS: &[&str] = &[
    "от", "с", "со", "у", "к", "ко", "from", "with", "by", "von", "mit",
];
/// Не имена и порядка не меняют: «что мне написал Али».
const SKIP: &[&str] = &[
    "что",
    "чего",
    "кто",
    "как",
    "какие",
    "какое",
    "какой",
    "мне",
    "нам",
    "меня",
    "мой",
    "мои",
    "моя",
    "моей",
    "моего",
    "моим",
    "там",
    "тут",
    "здесь",
    "это",
    "все",
    "есть",
    "ли",
    "же",
    "ну",
    "вот",
    "и",
    "а",
    "но",
    "не",
    "он",
    "она",
    "они",
    "его",
    "ее",
    "им",
    "их",
    "еще",
    "уже",
    "новый",
    "нового",
    "новое",
    "новые",
    "новых",
    "последний",
    "последнее",
    "последнего",
    "последние",
    "последних",
    "непрочитанный",
    "непрочитанное",
    "непрочитанные",
    "сегодня",
    "вчера",
    "утром",
    "днем",
    "вечером",
    "ночью",
    "сейчас",
    "пожалуйста",
    "альфред",
    "вслух",
    "быстро",
    "me",
    "my",
    "the",
    "a",
    "new",
    "last",
    "latest",
    "unread",
    "please",
    "and",
    "mir",
    "der",
    "die",
    "das",
    "neu",
    "neue",
    "ungelesen",
    "und",
];
/// Дальше уже не о том, чей чат. Начала слов.
const STOPS: &[&str] = &[
    "скаж",
    "расскаж",
    "перескаж",
    "ответь",
    "объясн",
    "перевед",
    "кратк",
    "коротк",
    "насчет",
    "потом",
    "затем",
    "если",
    "когда",
    "чтобы",
];
/// То же целыми словами.
const STOP_WORDS: &[&str] = &[
    "в",
    "во",
    "на",
    "о",
    "об",
    "обо",
    "про",
    "по",
    "за",
    "из",
    "до",
    "для",
    "без",
    "под",
    "над",
    "при",
    "через",
    "in",
    "on",
    "about",
    "at",
    "to",
    "for",
    "im",
    "auf",
    "an",
];
/// Начала слов на строке, которая что-то делает, а не называет чат.
const ACTS: &[&str] = &[
    "позвон",
    "удал",
    "откры",
    "откро",
    "ответ",
    "блокир",
    "заблок",
    "разблок",
    "очист",
    "подтвер",
    "отправ",
    "оплат",
    "скача",
    "пересл",
    "архив",
    "закреп",
    "откреп",
    "покин",
    "добав",
    "выйти",
    "войти",
    "вступ",
    "принят",
    "принять",
    "отклон",
    "запуст",
    "установ",
    "включ",
    "отключ",
    "прочит",
    "отмен",
    "созда",
    "написать",
    "anruf",
    "lösch",
    "öffn",
    "antwort",
    "blockier",
    "verlass",
    "weiterleit",
    "archivier",
    "bestätig",
    "bezahl",
    "herunterlad",
];
/// То же целыми словами: `call`, но не `Callum`.
const ACT_WORDS: &[&str] = &[
    "delete", "call", "open", "reply", "block", "unblock", "clear", "confirm", "send", "pay",
    "download", "forward", "leave", "add", "accept", "decline", "join", "install", "run",
    "archive", "mute", "remove", "read",
];

/// Имя из просьбы и могло ли оно стоять в падеже.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Said {
    word: String,
    bent: bool,
}

/// Что стоит перед словом.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Spot {
    Nothing,
    Writes,
    Of,
    Name { bent: bool },
}

pub(super) fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .replace('ё', "е")
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

fn begins(word: &str, stems: &[&str]) -> bool {
    stems.iter().any(|s| word.starts_with(s))
}

fn is(word: &str, list: &[&str]) -> bool {
    list.contains(&word)
}

/// Чьи переписки назвал хозяин.
pub(super) fn said_names(told: &str) -> Vec<Said> {
    let words = words(told);
    let mut spot = Spot::Nothing;
    let mut names = Vec::new();
    for (at, word) in words.iter().enumerate() {
        if is(word, SKIP) {
            continue;
        }
        if begins(word, WRITES) {
            spot = Spot::Writes;
            continue;
        }
        if is(word, STOP_WORDS) || begins(word, STOPS) {
            spot = Spot::Nothing;
            continue;
        }
        if is(word, OF_WORDS) || begins(word, OF) || about_letters(word) {
            spot = Spot::Of;
            continue;
        }
        let writes_next = words[at + 1..]
            .iter()
            .find(|w| !is(w, SKIP))
            .is_some_and(|w| begins(w, WRITES));
        let bent = match spot {
            Spot::Of => true,
            Spot::Name { bent } => bent,
            Spot::Writes => false,
            Spot::Nothing if writes_next => false,
            Spot::Nothing => continue,
        };
        spot = Spot::Name { bent };
        names.push(Said {
            word: word.clone(),
            bent,
        });
    }
    names
}

/// Имя в начале строки: до первой запятой, без «Непрочитанное от».
pub(super) fn head(label: &str) -> Vec<String> {
    const WORDS: usize = 4;
    let first = label.split([',', '\n', ';', '·', '|']).next();
    words(first.unwrap_or_default())
        .into_iter()
        .filter(|w| !is(w, SKIP) && !is(w, OF_WORDS) && !about_letters(w))
        .take(WORDS)
        .collect()
}

/// Насколько строка подходит названным именам; 0: это не она.
pub(super) fn fits(names: &[Said], label: &str) -> usize {
    let row = head(label);
    if acts(label) || is_file(label) {
        return 0;
    }
    let hit = |w: &String| names.iter().any(|n| same_name(&n.word, w, n.bent));
    // «Борис Али просил перезвонить»: имя стоит в начале, дальше уже письмо.
    let Some(first) = row.iter().take(2).position(hit) else {
        return 0;
    };
    // «Анна» точнее, чем «Анна Петрова», когда хозяин сказал только «Анна».
    let whole = row.iter().all(hit);
    2 * row.iter().filter(|w| hit(w)).count() + usize::from(first == 0) + usize::from(whole)
}

/// Строка-действие: «Позвонить Али», «Удалить чат с Али», `Chat mit Ali löschen`.
fn acts(label: &str) -> bool {
    let first = label.split([',', '\n', ';', '·', '|']).next();
    let words = words(first.unwrap_or_default());
    let does = |w: &String| {
        ["ть", "ться", "ти", "чь", "en"]
            .iter()
            .any(|e| w.ends_with(e))
    };
    words
        .iter()
        .enumerate()
        .any(|(at, w)| is(w, ACT_WORDS) && at == 0 || begins(w, ACTS) && (at == 0 || does(w)))
}

/// «Прочитай договор.exe» это файл из сообщения, а не чат.
fn is_file(label: &str) -> bool {
    label.split_whitespace().any(|word| {
        let word = word.trim_end_matches(|c: char| !c.is_alphanumeric());
        word.rsplit_once('.').is_some_and(|(name, kind)| {
            name.chars().any(char::is_alphanumeric)
                && (2..=4).contains(&kind.chars().count())
                && kind.chars().all(char::is_alphanumeric)
                && kind.chars().any(char::is_alphabetic)
        })
    })
}

#[cfg(test)]
mod tests {
    use super::{fits, said_names};

    /// Проба ревизора 24.12: раньше подходили все строки, кроме названной.
    #[test]
    fn only_the_named_chat_fits() {
        let names = said_names("прочитай, что написал Али");
        for row in [
            "Борис, что делаешь",
            "Прочитай договор.exe",
            "Оля",
            "Алла",
            "Аля",
            "Позвонить Али",
            "Удалить чат с Али",
            "Борис, привет от Али",
            "Али.exe",
        ] {
            assert_eq!(fits(&names, row), 0, "{row}");
        }
        for row in [
            "Али",
            "Ali, 2 новых",
            "Али Хасанов, удалил фото",
            "Непрочитанное от Али",
        ] {
            assert!(fits(&names, row) > 0, "{row}");
        }
    }

    #[test]
    fn a_name_is_found_where_a_name_stands() {
        for (told, rows) in [
            (
                "открой телеграм и прочитай, что написала Анна",
                &["Анна"][..],
            ),
            ("что мне Анна вчера ответила", &["Анна"]),
            (
                "прочитай сообщения от Анны и Бориса",
                &["Анна", "Борис, привет"],
            ),
            (
                "прочитай чат с Анной Петровой про отпуск",
                &["Анна Петрова"],
            ),
            ("найди в ватсапе Анну и прочитай", &["Anna"]),
            ("прочитай Анне последнее сообщение", &["Анна"]),
            ("прочитай, что в группе Семья", &["Семья, мама: ужин"]),
            ("есть новое от мамы?", &["Мама"]),
        ] {
            let names = said_names(told);
            for row in rows {
                assert!(fits(&names, row) > 0, "{told}: {row}");
            }
            for row in ["Отпуск", "Ватсап", "Вчера", "Телеграм", "Сообщения"]
            {
                assert_eq!(fits(&names, row), 0, "{told}: {row}");
            }
        }
        for told in [
            "прочитай последнее сообщение",
            "кто мне написал",
            "что пишут в телеграме",
        ] {
            assert!(said_names(told).is_empty(), "{told}");
        }
    }

    #[test]
    fn a_fuller_name_fits_better() {
        let names = said_names("прочитай, что написала Анна Петрова");
        assert!(fits(&names, "Анна Петрова, 1 новое") > fits(&names, "Анна Иванова"));
        assert!(fits(&names, "Анна") > 0);
        let short = said_names("прочитай, что написала Анна");
        assert!(fits(&short, "Анна, 1 новое") > fits(&short, "Анна Петрова"));
        assert_eq!(fits(&short, "Анна Петрова"), fits(&short, "Анна Иванова"));
    }
}
