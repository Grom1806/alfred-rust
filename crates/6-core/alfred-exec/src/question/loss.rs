//! Чем грозит вопрос программы и велел ли хозяин именно это.
//!
//! Вопрос читается широко, начала слов; приказ узко, только сами формы «удали, удалить»: «таблица
//! сотрудников», «удалённый стол» и «не надо удалять» приказом не считаются.

use alfred_domain::{Reversibility, found_risk, starts_word};

/// Вид потери: начала слов в вопросе программы и формы, которыми её велят.
struct Kind {
    asked: &'static [&'static str],
    ordered: &'static [&'static str],
}

const KINDS: [Kind; 4] = [
    // Удалить, стереть.
    Kind {
        asked: &[
            "удал",
            "сотри",
            "сотрет",
            "сотрут",
            "стерет",
            "стерт",
            "стира",
            "очист",
            "очищ",
            "выброс",
            "выбрас",
            "выкин",
            "delet",
            "erase",
            "remov",
            "wipe",
            "purge",
            "clear",
            "lösch",
            "gelöscht",
            "entfern",
        ],
        ordered: &[
            "удали",
            "удалите",
            "удалить",
            "удаляй",
            "удаляйте",
            "удалять",
            "сотри",
            "сотрите",
            "стереть",
            "стирай",
            "стирать",
            "очисти",
            "очистите",
            "очистить",
            "очищай",
            "почисти",
            "почистить",
            "выброси",
            "выбросить",
            "выбрасывай",
            "выкинь",
            "выкинуть",
            "убери",
            "уберите",
            "убрать",
            "убирай",
            "убирать",
            "избавь",
            "избавься",
            "избавиться",
            "delete",
            "erase",
            "remove",
            "wipe",
            "purge",
            "clear",
            "lösche",
            "löschen",
            "entferne",
            "entfernen",
        ],
    },
    // Заменить другим.
    Kind {
        asked: &[
            "замен",
            "перезап",
            "replac",
            "overwrit",
            "ersetz",
            "überschr",
        ],
        ordered: &[
            "замени",
            "замените",
            "заменить",
            "заменяй",
            "заменять",
            "заменив",
            "перезапиши",
            "перезапишите",
            "перезаписать",
            "поверх",
            "replace",
            "overwrite",
            "ersetze",
            "ersetzen",
            "überschreibe",
            "überschreiben",
        ],
    },
    // Вернуть к началу.
    Kind {
        asked: &["сброс", "сбрас", "reset", "revert", "zurücksetz"],
        ordered: &[
            "сбрось",
            "сбросьте",
            "сбросить",
            "сбрасывай",
            "reset",
            "revert",
            "zurücksetzen",
        ],
    },
    // Отправить наружу.
    Kind {
        asked: &[
            "отправ",
            "опублик",
            "send",
            "submit",
            "publish",
            "abschick",
            "veröffentlich",
        ],
        ordered: &[
            "отправь",
            "отправьте",
            "отправить",
            "отправляй",
            "отошли",
            "перешли",
            "опубликуй",
            "опубликовать",
            "send",
            "submit",
            "publish",
            "sende",
            "senden",
            "abschicken",
            "veröffentliche",
            "veröffentlichen",
        ],
    },
];

/// Начала похожих слов, которые потерей не грозят: «не удалось сохранить», «стиральная».
const NOT_A_LOSS: &[&str] = &["удалос", "удался", "удалась", "удались", "стираль"];
/// «Удалённый рабочий стол»: слово после «удалённый», с которым речь не об удалении.
const FAR: &[&str] = &[
    "рабоч",
    "стол",
    "доступ",
    "компьютер",
    "сервер",
    "подключ",
    "узел",
    "узл",
];

/// Вопрос о занятом имени: «Да» под ним стирает прежний файл.
const EXISTS: &[&str] = &[
    "уже существу",
    "уже есть",
    "already exist",
    "existiert bereits",
    "bereits vorhanden",
];

/// Потерять несохранённое: выражения, а не начала слов.
pub(crate) const UNSAVED: &[&str] = &[
    "не сохран",
    "без сохран",
    "несохран",
    "отброс",
    "отбрас",
    "don't save",
    "dont save",
    "do not save",
    "without saving",
    "unsaved",
    "discard",
    "nicht speichern",
    "ohne speichern",
    "ohne zu speichern",
    "ungespeichert",
    "verwerf",
];
/// Те же выражения приказом: «не сохранился» и «несохранённый» сюда не входят.
const LEAVE_UNSAVED: &[&str] = &[
    "не сохраняй",
    "не сохранять",
    "не сохраняя",
    "не надо сохранять",
    "не нужно сохранять",
    "сохранять не надо",
    "сохранять не нужно",
    "don't save",
    "do not save",
    "nicht speichern",
];
const WITHOUT_SAVING: &[&str] = &[
    "без сохранения",
    "отбрось",
    "without saving",
    "discard",
    "ohne speichern",
    "ohne zu speichern",
    "verwirf",
];

/// «Изменения будут потеряны»: что пропадёт и что с ним станет, начала слов.
const WORK: &[&str] = &[
    "изменен",
    "данны",
    "правк",
    "работ",
    "change",
    "data",
    "work",
    "änderung",
    "daten",
];
pub(crate) const LOST: &[&str] = &[
    "потер",
    "утер",
    "утрат",
    "утрач",
    "пропад",
    "lost",
    "lose",
    "losing",
    "verlor",
    "verlier",
];

/// На это согласие даёт только хозяин, даже если просил сам: выключение, перезагрузка, диск.
const ALWAYS_OWNER: &[&str] = &[
    "перезагруз",
    "выключить компьютер",
    "завершить работу",
    "форматировать",
    "отформатир",
    "уничтож",
    "reboot",
    "shut down",
    "herunterfahren",
    "formatieren",
];

/// Где угодно в просьбе это снимает приказ: «удалять не нужно», «удали... нет, стой», «если спросит».
const TAKES_BACK: &[&str] = &[
    "не надо",
    "не нужно",
    "не стоит",
    "не хочу",
    "не должен",
    "не должна",
    "не вздумай",
    "нельзя",
    "нет",
    "стой",
    "передумал",
    "передумала",
    "ли",
    "can i",
    "could i",
    "should i",
    "do i",
    "если",
    "do not",
    "don't",
    "never",
    "nicht",
];
const NOT: &[&str] = &[
    "не",
    "ни",
    "ничего",
    "никогда",
    "without",
    "not",
    "kein",
    "keine",
    "без",
];
/// Союзы, за которыми «не» прошлой части уже не действует: «не закрывай, а удали».
const TURNS: &[&str] = &["но", "а", "but", "aber"];

/// Вопрос обо всём сразу.
const ALL: &[&str] = &[
    "все",
    "всех",
    "всем",
    "всеми",
    "весь",
    "всю",
    "all",
    "every",
    "alle",
    "allen",
];
/// Число перед этими словами говорит о размере и дате, а не о том, сколько пропадёт.
const NOT_A_COUNT: &[&str] = &[
    "б",
    "кб",
    "мб",
    "гб",
    "тб",
    "байт",
    "кбайт",
    "мбайт",
    "b",
    "kb",
    "mb",
    "gb",
    "tb",
    "bytes",
    "г",
    "года",
    "год",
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

/// Неопределённая форма велит, только если с неё начали («удалить файл») или перед ней одно из этих
/// слов («можешь его удалить»): «покажи, что удалить» и «боюсь удалить лишнее» не приказ.
const MAY: &[&str] = &[
    "надо",
    "нужно",
    "можешь",
    "можете",
    "можно",
    "хочу",
    "пора",
    "прошу",
    "давай",
    "следует",
    "please",
    "can",
    "could",
    "want",
    "need",
    "and",
    "then",
    "just",
    "bitte",
    "kannst",
    "möchte",
    "will",
    "muss",
];
/// Между таким словом и неопределённой формой этого не бывает: «надо понять, что удалить».
const CHOICE: &[&str] = &[
    "который",
    "которая",
    "которое",
    "которые",
    "которую",
    "которых",
    "that",
    "что",
    "чего",
    "какой",
    "какие",
    "какую",
    "какое",
    "когда",
    "куда",
    "где",
    "чем",
    "или",
    "what",
    "which",
    "when",
    "where",
    "or",
    "was",
    "welche",
    "oder",
];
const FILLER: &[&str] = &[
    "альфред",
    "alfred",
    "пожалуйста",
    "please",
    "bitte",
    "ну",
    "так",
];
/// Дальше этого слово из [`MAY`] к неопределённой форме уже не относится.
const MAY_REACH: usize = 4;

/// Просьба о нескольких: отвечает на число в вопросе, но не на «все».
const SEVERAL: &[&str] = &[
    "эти",
    "этих",
    "их",
    "те",
    "несколько",
    "лишние",
    "выделенные",
    "выбранные",
    "повторы",
    "дубликаты",
    "файлы",
    "папки",
    "строки",
    "столбцы",
    "листы",
    "слайды",
    "картинки",
    "записи",
    "these",
    "those",
    "them",
    "files",
    "folders",
    "rows",
    "diese",
    "dateien",
];

/// Говорит ли сообщение о потере, которой ещё не было: «Файлы будут удалены».
pub(super) fn ahead(text: &str) -> bool {
    let said = words(text);
    let will = ["будет", "будут", "будете", "will", "wird", "werden"];
    said.iter().any(|w| will.contains(&&**w)) && Loss::of(text).any()
}

/// Велит ли слово номер `at`, а не только называет действие.
fn commands(said: &[String], at: usize) -> bool {
    let word = &*said[at];
    let bare = word.ends_with("ть")
        || word.ends_with("ться")
        || word.is_ascii()
        || (word.ends_with("en") && !word.is_ascii());
    let before = &said[..at];
    if !bare || before.iter().all(|w| FILLER.contains(&&**w)) {
        return true;
    }
    let near = &before[before.len().saturating_sub(MAY_REACH)..];
    let Some(may) = near.iter().rposition(|w| MAY.contains(&&**w)) else {
        return false;
    };
    // «Надо решить удалить»: другая неопределённая форма между ними берёт «надо» себе.
    !near[may + 1..]
        .iter()
        .any(|w| CHOICE.contains(&&**w) || w.ends_with("ть"))
        && !before.iter().any(|w| CHOICE.contains(&&**w))
}

/// Слова строки строчными буквами, «ё» как «е».
fn words(text: &str) -> Vec<String> {
    folded(text)
        .split(|c: char| !c.is_alphanumeric() && c != '\'')
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

fn folded(text: &str) -> String {
    text.to_lowercase().replace('ё', "е").replace('’', "'")
}

fn starts(word: &str, list: &[&str]) -> bool {
    list.iter().any(|s| word.starts_with(s))
}

/// Есть ли в просьбе выражение целыми словами.
fn says(said: &[String], phrase: &str) -> bool {
    let want: Vec<&str> = phrase.split(' ').collect();
    said.windows(want.len()).any(|w| w == want)
}

/// Чем грозит текст: виды потерь.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Loss {
    kinds: [bool; KINDS.len()],
    pub(super) unsaved: bool,
    /// Деньги, выключение или диск.
    owner_only: bool,
}

impl Loss {
    pub(super) fn of(text: &str) -> Self {
        let low = folded(text);
        let all = words(text);
        let has = |list: &[&str]| list.iter().any(|w| low.contains(w));
        let named = |list: &[&str]| {
            all.iter().enumerate().any(|(i, w)| {
                let far =
                    w.starts_with("удаленн") && all.get(i + 1).is_some_and(|n| starts(n, FAR));
                starts(w, list) && !starts(w, NOT_A_LOSS) && !far
            })
        };
        let mut kinds = [false; KINDS.len()];
        for (on, kind) in kinds.iter_mut().zip(&KINDS) {
            *on = named(kind.asked);
        }
        kinds[1] |= taken(text);
        Self {
            kinds,
            unsaved: has(UNSAVED) || (starts_word(&low, WORK) && starts_word(&low, LOST)),
            owner_only: has(ALWAYS_OWNER) || found_risk(text, false) == Reversibility::SpendsMoney,
        }
    }

    pub(super) fn any(self) -> bool {
        self.owner_only || self.unsaved || self.kinds.contains(&true)
    }

    /// Велел ли хозяин всё это сам, и не шире ли вопрос `asked` его просьбы.
    pub(super) fn ordered(self, asked: &str, told: Option<&str>) -> bool {
        let Some(told) = told.filter(|_| !self.owner_only) else {
            return false;
        };
        if self.unsaved && !leaves_unsaved(told) {
            return false;
        }
        if !self.kinds.contains(&true) {
            return true;
        }
        let said = orders(told);
        let covered = |(need, kind): (&bool, &Kind)| {
            !need || said.iter().any(|w| kind.ordered.contains(&&**w))
        };
        self.kinds.iter().zip(&KINDS).all(covered) && !wider(asked, told)
    }
}

/// Занято ли имя: «Файл уже существует».
pub(crate) fn taken(text: &str) -> bool {
    let low = folded(text);
    EXISTS.iter().any(|w| low.contains(w))
}

/// Велел ли хозяин закрыть без сохранения.
pub(super) fn leaves_unsaved(told: &str) -> bool {
    let said = words(&unquoted(told));
    let any = |list: &[&str]| list.iter().any(|p| says(&said, p));
    let denied = any(&["не", "нельзя", "not", "don't", "nicht"]);
    any(LEAVE_UNSAVED) || (any(WITHOUT_SAVING) && !denied)
}

/// Слова просьбы, которые могут быть приказом: без сказанного в кавычках и без частей с отказом.
fn orders(told: &str) -> Vec<String> {
    let told = unquoted(told);
    let mut left = folded(&told);
    // «Удали, но не сохраняй копию»: «не сохраняй» удалять не запрещает.
    for keep in LEAVE_UNSAVED.iter().chain(WITHOUT_SAVING) {
        left = left.replace(keep, " ");
    }
    let all = words(&left);
    if TAKES_BACK.iter().any(|p| says(&all, p)) {
        return Vec::new();
    }
    let mut out = Vec::new();
    for part in left.split(['.', ';', '!', '?', '\n']) {
        let mut said: Vec<String> = Vec::new();
        let close = |said: &mut Vec<String>, out: &mut Vec<String>| {
            // «Как удалить» и «кто велел удалить» спрашивают, а не велят.
            let asks =
                |w: &String| ["как", "кто", "зачем", "почему", "how", "why", "wie"].contains(&&**w);
            if !said.iter().any(|w| NOT.contains(&&**w)) && !said.first().is_some_and(asks) {
                let ordered = (0..said.len()).filter(|at| commands(said, *at));
                out.extend(ordered.map(|at| said[at].clone()));
            }
            said.clear();
        };
        for word in words(part) {
            if TURNS.contains(&&*word) {
                close(&mut said, &mut out);
            } else {
                said.push(word);
            }
        }
        close(&mut said, &mut out);
    }
    out
}

/// Просьба без текста в кавычках: «напиши "удали файл"» удалять не велит.
fn unquoted(told: &str) -> String {
    let mut out = String::with_capacity(told.len());
    let mut inside = false;
    for c in told.chars() {
        match c {
            '«' | '“' | '„' => inside = true,
            '»' | '”' => inside = false,
            '"' => inside = !inside,
            _ if !inside => out.push(c),
            _ => {}
        }
        if matches!(c, '«' | '»' | '“' | '”' | '„' | '"') {
            out.push(' ');
        }
    }
    out
}

/// Спрашивает ли программа о большем, чем назвал хозяин: «Удалить все файлы?», «Удалить 37 файлов?»
/// на просьбу «удали этот файл».
fn wider(asked: &str, told: &str) -> bool {
    let (question, said) = (words(asked), words(told));
    if said.iter().any(|w| ALL.contains(&&**w)) {
        return false;
    }
    // «Всё равно заменить?» это не «всё».
    let every = question.iter().enumerate().any(|(i, w)| {
        ALL.contains(&&**w)
            && question
                .get(i + 1)
                .is_none_or(|n| n != "равно" && n != "еще")
    });
    let mut numbers = alfred_intent::numbers_said(told);
    // Только «удали эти файлы»: в «удали строку 5 и сохрани файлы» файлы не о том, что удалить.
    let order = |w: &str| KINDS.iter().any(|k| k.ordered.contains(&w));
    let several = numbers.is_empty()
        && said
            .windows(2)
            .any(|pair| order(&pair[0]) && SEVERAL.contains(&&*pair[1]));
    numbers.extend(said.iter().cloned());
    let more = !several
        && question.windows(2).any(|pair| {
            pair[0].parse::<u64>().is_ok_and(|n| n > 1)
            && pair[1].starts_with(char::is_alphabetic)
            && !NOT_A_COUNT.contains(&&*pair[1])
            && !numbers.contains(&pair[0])
            // «Отчёт 2025.xlsx»: число из имени файла, за ним сразу точка.
            && folded(asked).contains(&format!("{} {}", pair[0], pair[1]))
        });
    every || more
}

#[cfg(test)]
mod tests {
    use super::Loss;

    #[test]
    fn only_what_the_owner_ordered_is_settled() {
        let delete = "Удалить файл безвозвратно?";
        let exists = "Файл уже существует";
        for (question, told, settled) in [
            (delete, "удали этот файл", true),
            (delete, "убери этот файл", true),
            (delete, "не закрывай, а удали файл", true),
            (delete, "удали файл и не сохраняй копию", true),
            (delete, "сохрани и закрой", false),
            (delete, "закрой, но не удаляй", false),
            (delete, "закрой, но не надо удалять", false),
            (delete, "удалять не нужно", false),
            (delete, "удалять ничего нельзя", false),
            (delete, "удали файл, хотя нет, стой", false),
            (delete, "сделай таблицу сотрудников", false),
            (delete, "включи стерео", false),
            (delete, "подключись к удалённому столу", false),
            (delete, "если не удалось, закрой", false),
            (delete, "как удалить этот файл", false),
            (delete, "покажи, что удалить", false),
            (delete, "покажи что можно удалить", false),
            (delete, "боюсь удалить лишнее", false),
            (delete, "найди файлы, которые можно удалить", false),
            (delete, "can i delete this file", false),
            (delete, "надо понять, что удалить", false),
            (delete, "надо решить, удалить или оставить", false),
            (delete, "show me what to delete", false),
            (delete, "Альфред, удалить этот файл", true),
            (delete, "можешь его удалить", true),
            (delete, "please delete this file", true),
            ("Удалить 5 файлов?", "удали эти файлы", true),
            ("Удалить все файлы?", "удали эти файлы", false),
            ("Удалить 40 строк?", "удали строку 5 и сохрани файлы", false),
            (
                "Удалить 40 строк?",
                "удали эту строку и сохрани файлы",
                false,
            ),
            ("Удалить 40 строк?", "удали эти 5 строк", false),
            ("Удалить 40 строк?", "удали эти пять строк", false),
            (delete, "напиши «удали файл» и закрой", false),
            ("Удалить все файлы?", "удали этот файл", false),
            ("Удалить все файлы?", "удали все файлы", true),
            ("Удалить 37 файлов?", "удали этот файл", false),
            ("Удалить 37 файлов?", "удали 37 файлов", true),
            ("Удалить 3 файла?", "удали три файла", true),
            ("Удалить отчёт 2025.xlsx? Размер 12 КБ", "удали отчёт", true),
            (exists, "сохрани и замени старый", true),
            (exists, "сохрани как отчёт", false),
            ("Выйти без сохранения?", "закрой и не сохраняй", true),
            ("Выйти без сохранения?", "закрой и сохрани", false),
            ("Изменения будут потеряны", "закрой рисунок", false),
            (
                "Изменения будут потеряны",
                "почему файл не сохранился",
                false,
            ),
            ("Все изменения будут потеряны", "закрой, не сохраняя", true),
            ("Удалить и отправить отчёт?", "удали строку", false),
            ("Оплатить заказ?", "оплати заказ", false),
            ("Форматировать диск?", "отформатируй и удали всё", false),
        ] {
            let loss = Loss::of(question);
            assert!(loss.any(), "{question}");
            assert_eq!(
                loss.ordered(question, Some(told)),
                settled,
                "{question} | {told}"
            );
        }
        assert!(!Loss::of(delete).ordered(delete, None));
        for calm in [
            "Сохранить копию?",
            "Не удалось открыть файл",
            "Подключиться к удалённому рабочему столу?",
            "Сотрудники",
        ] {
            assert!(!Loss::of(calm).any(), "{calm}");
        }
    }
}
