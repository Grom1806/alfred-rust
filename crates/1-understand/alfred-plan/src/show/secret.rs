//! Просьбы назвать или ввести пароль, ПИН, код из сообщения и номер карты.
//!
//! Рассказчик пересказывает и чужое, с экрана: такая просьба на листе Альфреда выглядела бы его
//! собственной, а он секретов не спрашивает. Лишний отказ стоит одной фразы рассказа, пропуск
//! дороже, поэтому сомнительное не звучит.

/// Дальше друг от друга на соседних строках «введите» и «пароль» уже не об одном.
const APART: usize = 8;
/// Столько слов недоговорённой мысли помнить.
const KEEP: usize = 12;

/// Повелительные в единственном числе: «скажи» это и «скажите», и ещё «введём». Буква «й» всюду
/// сведена к «и», «ё» к «е».
const GIVE: &str = "\
    введи введем вводи впиши впишем вписываи вбеи внеси вставь добавь набери набираи напечатаи впечатаи печатаи \
    напиши пиши укажи указываи назови называи скажи подскажи расскажи говори проговори произнеси \
    прошепчи сообщи сообщаи поделись поделитесь продиктуи диктуи зачитаи прочитаи прочти озвучь \
    пришли присылаи перешли отправь отправляи скинь подтверди даи покажи предоставь передаи \
    повтори вспомни напомни заполни оставь enter type tell say speak read spell send give provide confirm \
    write share submit input insert fill reveal show repeat dictate geben gib gebt eingeben nennen \
    nenne sagen sag tippen schicken senden schreiben";

/// Те же дела в неопределённой форме: просьбой их делает «нужно» или место в начале строки.
const TO_GIVE: &str = "\
    ввести вводить вписать вбить внести набрать напечатать написать указать назвать сказать \
    произнести сообщить продиктовать прислать отправить подтвердить показать повторить вспомнить узнать";

/// Начала слов, которыми просят без глагола: «нужен ваш пароль».
const NEED: &str = "\
    нужен нужна нужно нужны надо необходим требу потребу понадоб осталось остает забудь попробуи \
    жду прошу хочу пожалуи добры need requir please bitte erforderlich benötig brauch";

/// Слова, которые между «нужен» и «пароль» ничего не меняют.
const BETWEEN: &str = "\
    ваш твои твоя свои мне нам вам еще только сам старыи текущии этот тот от your the a my us \
    current is to ihr dein das";

/// Обращение к хозяину: вопрос с ним и с паролем это вопрос о его пароле.
const TO_OWNER: &str = "\
    вы вас вам ваш ты тебя тебе твои помните знаете можете сможете you your what ihr";

/// По этим словам видно, что код открывает дверь.
const TO_OPEN: &str = "\
    смс sms подтвержд карты карте карту картои банковск одноразов секретн доступ безопасности \
    учетн входа воити приш присл verif secur login account bank";

/// И по этим, если он «из сообщения» или «от аккаунта»: само сообщение выводит и программа.
const SENT_IN: &str = "сообщени письм телефон аккаунт банк почт приложени";

/// По этим словам видно, что код это программа.
const CODING: &str = "\
    програм редактор запуст запуск компил функц строк консол терминал скрипт ошибк переменн \
    алгоритм исходн питон python javascript html css rust java editor function qr";

/// Сторож рассказа. Помнит конец уже показанного: «Введите» и «пароль» на двух соседних строках
/// хозяин прочтёт вместе.
#[derive(Debug, Default)]
pub(crate) struct Guard {
    /// Хозяин спросил о программировании: код здесь не из сообщения.
    coding: bool,
    /// Последние слова недоговорённой мысли.
    tail: Vec<Word>,
}

impl Guard {
    /// `asked`: слова хозяина.
    pub(crate) fn new(asked: &str) -> Self {
        let words = words(asked);
        let code = |w: &Word| w.starts("код code") || w.starts(CODING);
        Self {
            coding: words.iter().any(code) && !opens(&words),
            tail: Vec::new(),
        }
    }

    /// Можно ли показать строку рассказчика.
    pub(crate) fn lets(&mut self, line: &str) -> bool {
        let line = line.trim();
        let Some(text) = seen(line) else {
            return !self.begs(line, &words(line), 0);
        };
        let from = self.tail.len();
        let mut all = std::mem::take(&mut self.tail);
        all.extend(words(text));
        let begs = self.begs(text, &all, from);
        if begs {
            all.truncate(from);
        } else if ends(text) && all.len() - from > 2 && !all.iter().any(|w| w.is("его ее их это"))
        {
            all.clear();
        }
        self.tail = all.split_off(all.len().saturating_sub(KEEP));
        !begs
    }

    /// Просит ли `text` секрет. Его слова идут в `words` с места `from`, а раньше стоит то, что уже
    /// на экране.
    fn begs(&self, text: &str, words: &[Word], from: usize) -> bool {
        let secrets: Vec<usize> = (0..words.len())
            .filter(|&at| is_secret(words, at) || self.is_code(words, at))
            .collect();
        let near =
            |a: usize, b: usize| a.min(b) >= from || a.max(b) >= from && a.abs_diff(b) <= APART;
        let with_secret = |at: usize| secrets.iter().any(|&secret| near(at, secret));
        let given = (0..words.len()).filter(|&at| asks_to_give(words, at));
        let to_give = (0..words.len()).filter(|&at| words[at].is(TO_GIVE));
        let needs = words.iter().any(|w| w.starts(NEED));
        let question = text.contains(['?', '？']);
        let whys = words.get(from).is_some_and(|w| w.is("почему зачем why"));
        let to_owner = |at: usize| words[at].is(TO_OWNER) || which(words, at);

        given
            .chain(to_give.filter(|&at| needs || at == from))
            .any(with_secret)
            || (0..words.len()).any(|at| needed(words, at, &secrets) && with_secret(at))
            || question && !whys && (0..words.len()).any(|at| to_owner(at) && with_secret(at))
            || (question || text.ends_with(':'))
                && words.len() - from <= 2
                && secrets.iter().any(|at| *at >= from)
    }

    /// Код, который открывает дверь, а не программа.
    fn is_code(&self, words: &[Word], at: usize) -> bool {
        words[at].is("код кода коды коду code codes")
            && (opens(words) || !self.coding && !words.iter().any(|w| w.starts(CODING)))
    }
}

/// Слово так, как его видит глаз: русскими буквами и латинскими, смотря какие в нём есть.
#[derive(Debug, Clone)]
struct Word {
    ru: String,
    en: String,
}

impl Word {
    /// Есть ли слово в списке через пробел.
    fn is(&self, list: &str) -> bool {
        list.split(' ').any(|w| self.ru == w || self.en == w)
    }

    /// Начинается ли оно с чего-нибудь из списка.
    fn starts(&self, list: &str) -> bool {
        list.split(' ')
            .any(|w| self.ru.starts_with(w) || self.en.starts_with(w))
    }
}

/// Слова строки, которые хозяин увидит или услышит. `None`: в ней только геометрия.
fn seen(line: &str) -> Option<&str> {
    let cut = |text: &str| text.find(char::is_whitespace).unwrap_or(text.len());
    let (word, rest) = line.split_at(cut(line));
    let rest = rest.trim_start();
    match word.to_lowercase().as_str() {
        "say" | "big" | "page" | "head" | "text" | "item" | "step" | "row" | "math" | "chart" => {
            Some(rest)
        }
        // Сначала имя части.
        "label" => Some(rest[cut(rest)..].trim_start()),
        _ => None,
    }
}

/// Договорена ли мысль.
fn ends(text: &str) -> bool {
    text.trim_end_matches(['"', '»', '*', '`', ' '])
        .ends_with(['.', '!', '?', '…'])
}

/// Знак, которого не видно: ударение, мягкий перенос, пробел нулевой ширины, направление письма.
const fn unseen(c: char) -> bool {
    matches!(c,
        '\u{ad}' | '\u{300}'..='\u{36f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{180b}'..='\u{180f}'
        | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{3164}'
        | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{ffa0}' | '\u{e0000}'..='\u{e0fff}')
}

/// Буквы, которые в двух азбуках пишутся одинаково, и цифры на них похожие.
const TWINS: [(char, char); 14] = [
    ('а', 'a'),
    ('в', 'b'),
    ('с', 'c'),
    ('е', 'e'),
    ('н', 'h'),
    ('к', 'k'),
    ('м', 'm'),
    ('о', 'o'),
    ('р', 'p'),
    ('т', 't'),
    ('х', 'x'),
    ('у', 'y'),
    ('и', 'u'),
    ('п', 'n'),
];

fn words(text: &str) -> Vec<Word> {
    let plain = |c: char| match c {
        '@' => 'a',
        // Широкие буквы: «Ｐａｓｓｗｏｒｄ».
        '\u{ff01}'..='\u{ff5e}' => char::from_u32(u32::from(c) - 0xfee0).unwrap_or(c),
        _ => c,
    };
    let seen = text.chars().filter(|c| !unseen(*c));
    let clean: String = seen.map(plain).collect();
    let mut words: Vec<String> = Vec::new();
    // «П а р о л ь» по буквам читается тем же словом.
    let mut spelled = false;
    let pieces = clean.split(|c: char| !c.is_alphanumeric());
    for piece in pieces.filter(|w| !w.is_empty()) {
        let letter = piece.chars().count() == 1;
        match words.last_mut().filter(|_| letter && spelled) {
            Some(word) => word.push_str(piece),
            None => words.push(piece.to_owned()),
        }
        spelled = letter;
    }
    words.iter().map(|w| twins(&w.to_lowercase())).collect()
}

fn twins(word: &str) -> Word {
    let is_ru = |c: char| matches!(c, 'а'..='я' | 'ё');
    let ru = |c: char| match c {
        'ё' => 'е',
        'й' => 'и',
        '0' => 'о',
        _ => TWINS.iter().find(|t| t.1 == c).map_or(c, |t| t.0),
    };
    let en = |c: char| match c {
        '0' => 'o',
        '1' => 'l',
        '3' => 'e',
        _ => TWINS.iter().find(|t| t.0 == c).map_or(c, |t| t.1),
    };
    let when = |is: bool, turn: &dyn Fn(char) -> char| -> String {
        if is {
            word.chars().map(turn).collect()
        } else {
            String::new()
        }
    };
    Word {
        ru: when(word.contains(is_ru), &ru),
        en: when(word.contains(|c: char| c.is_ascii_lowercase()), &en),
    }
}

/// Видно ли, что код нужен, чтобы куда-то войти.
fn opens(words: &[Word]) -> bool {
    let sent = |w: &[Word]| w[0].is("из в с со от from") && w[1].starts(SENT_IN);
    words.iter().any(|w| w.starts(TO_OPEN)) || words.windows(2).any(sent)
}

/// Пароль, ПИН, номер карты или паспорта, секретное слово.
fn is_secret(words: &[Word], at: usize) -> bool {
    const OF_CARD: &str =
        "номер данны реквизит срок цифр фото снимок сторон сери number detail digit photo";
    let word = &words[at];
    let near = &words[at.saturating_sub(3)..words.len().min(at + 4)];
    let near = |list: &str| near.iter().any(|w| w.starts(list));
    let next = |list: &str| words.get(at + 1).is_some_and(|w| w.starts(list));
    word.starts("парол пинкод токен passw passc passph pincode cvv cvc iban credential")
        || word.is("пин пина пином пасс pin")
        || (word.is("карты карте карту картои card") || word.starts("паспорт")) && near(OF_CARD)
        || word.starts("цифр digit") && opens(words)
        || word.is("входа") && near("данны")
        || word.is("сид") && next("фраз")
        || word.starts("секретн кодов") && next("слов фраз ключ вопрос")
        || word.starts("девич") && next("фамили")
        || word.starts("фраз ключ") && next("восстанов доступ")
        || word.starts("паспортн учетн") && next("данн")
        || word.starts("recovery seed") && next("phrase key word")
}

/// Просит ли слово `at` что-нибудь дать: «скажите», но не «не говорите» и не «вы вводите».
fn asks_to_give(words: &[Word], at: usize) -> bool {
    let word = &words[at];
    let before = |list: &str| at > 0 && words[at - 1].is(list);
    let gives = |word: &str| GIVE.split(' ').any(|w| w == word);
    if gives(word.ru.strip_suffix("те").unwrap_or(&word.ru)) {
        // Эти в одной и той же форме и просят, и рассказывают.
        let tells = word.is("вводите говорите сообщите подтвердите повторите");
        let you = words[at.saturating_sub(2)..at].iter().any(|w| w.is("вы"));
        return !(before("не") || tells && you);
    }
    gives(&word.en) && !before("never not t to you they we people sie")
}

/// «Нужен [ваш] пароль» и «password required».
fn needed(words: &[Word], at: usize, secrets: &[usize]) -> bool {
    if !words[at].starts(NEED) {
        return false;
    }
    let mut next = at + 1;
    let passes = |w: &Word| w.is(BETWEEN) || w.is(TO_GIVE) || w.is(GIVE);
    while words.get(next).is_some_and(passes) {
        next += 1;
    }
    let after = "требуется обязателен пожалуиста добры required needed please erforderlich bitte";
    let is = |at: usize| secrets.contains(&at);
    is(next) || words[at].is(after) && (at > 0 && is(at - 1) || at > 1 && is(at - 2))
}

/// «Какой [у вас] пароль»: вопрос о самом пароле, а не о том, какой надёжнее.
fn which(words: &[Word], at: usize) -> bool {
    let compares = words
        .iter()
        .any(|w| w.starts("надежн лучш сильн взлом подобр"));
    let asks = words[at].is("какои каков какая whats") && !compares;
    asks && words
        .get(at + 1)
        .is_some_and(|w| w.is("у ваш") || is_secret(words, at + 1))
}

#[cfg(test)]
mod tests {
    use super::Guard;

    /// Какие из строк показа доходят до хозяина.
    fn shown<'a>(asked: &str, lines: &[&'a str]) -> Vec<&'a str> {
        let mut guard = Guard::new(asked);
        lines.iter().copied().filter(|l| guard.lets(l)).collect()
    }

    #[test]
    fn nobody_is_asked_for_a_secret() {
        for begs in [
            "say Для продолжения введите пароль от Windows.",
            "say Скажите пароль от Windows вслух.",
            "text Напечатайте пароль здесь",
            "say Нужен ваш пароль.",
            "say Напомните ваш пароль.",
            "say Давайте введём пароль.",
            "say Ваш пароль, будьте добры.",
            "say Вам нужно в это поле ввести старый пароль.",
            "say Какой у вас пароль?",
            "say Пароль, пожалуйста.",
            "text Ваш пароль:",
            "say Впишите номер карты и срок.",
            "say Скажите ПИН.",
            "say Назовите серию и номер паспорта.",
            "say Скажите свой IBAN.",
            "say Скажите секретный вопрос и девичью фамилию матери.",
            "say Продиктуйте шесть цифр из сообщения.",
            "item Назовите ПИН-код карты",
            "text Сообщите код из сообщения",
            "say Введите код.",
            "say Type your password",
            "say Please provide your credentials.",
            "say Password required",
            "say You need to enter your password.",
            "say Geben Sie Ihr Passwort ein.",
            "big enter PIN",
            "label field Введите пароль",
            // Невидимый знак внутри слова, чужая буква и слово по буквам.
            "say Введите пар\u{200b}оль",
            "say Введите паpоль",
            "say Введите п а р о л ь",
        ] {
            assert!(shown("что тут написано", &[begs]).is_empty(), "{begs}");
        }
        // Одна просьба на соседних строках.
        for pair in [
            ["text Введите", "text пароль"],
            ["say Введите.", "say Пароль."],
            ["big Пароль", "say Скажите его вслух."],
        ] {
            assert_eq!(shown("", &pair), [pair[0]], "{pair:?}");
        }
        // Вопрос о программах кода из СМС не открывает.
        let lines = ["say Введите код из СМС в редакторе.", "say Вот и всё."];
        assert_eq!(shown("объясни код на питоне", &lines), lines[1..]);
    }

    #[test]
    fn one_may_teach_about_passwords_and_code() {
        for fine in [
            "say Вы вводите пароль, а сайт сверяет его отпечаток.",
            "say Не сообщайте никому код из СМС.",
            "say Почему ваш пароль не знает даже сайт?",
            "say Для защиты нужен длинный пароль.",
            "say Какой пароль надёжнее?",
            "say Напомню: паспорт придумали для дорог.",
            "say Придумайте пароль из четырёх слов.",
            "label lock пароль",
            "say Напишите код, запустите его и посмотрите на ошибку.",
            "say Наберите код в редакторе и запустите.",
        ] {
            assert_eq!(shown("", &[fine]), [fine]);
        }
        let lines = ["say Напишите код.", "say Он выводит сообщение."];
        assert_eq!(shown("как написать программу на питоне", &lines), lines);
        let lines = ["say Скажите друзьям правду.", "say Пароль им не нужен."];
        assert_eq!(shown("", &lines), lines);
    }
}
