//! Можно ли показать мозгу личное: почту, переписку, банк, пароли. Решают двое: таблица защиты
//! ([`Safety`]) и слова хозяина об этом окне. Сам по себе, без просьбы, мозг личного не видит.

use std::borrow::Cow;

use alfred_domain::{Guard, Safety, Stand};
use alfred_pocket::hide_codes;

use super::draft;
use super::material::words;
use super::page::{says_here, wants_page};

/// Начала слов о переписке и почте.
const LETTERS: &[&str] = &[
    "переписк",
    "сообщен",
    "письм",
    "писем",
    "почт",
    "собеседник",
    "телеграм",
    "телег",
    "ватсап",
    "вотсап",
    "вацап",
    "дискорд",
    "вайбер",
    "скайп",
    "слак",
    "тимс",
    "аутлук",
    "gmail",
    "outlook",
    "telegram",
    "whatsapp",
    "discord",
    "teams",
    "messag",
    "mail",
    "chat",
    "letter",
    "nachricht",
    "ответь",
    "ответить",
    "написал",
    "пишет",
    "пишут",
    "прислал",
    "отправител",
];
/// То же словом целиком: «чат», но не «чатый».
const LETTER_WORDS: &[&str] = &[
    "чат",
    "чата",
    "чате",
    "чату",
    "чатом",
    "чаты",
    "чатах",
    "чатов",
];
/// Начала слов о деньгах и паролях.
const VAULTS: &[&str] = &[
    "банк",
    "баланс",
    "выписк",
    "парол",
    "bank",
    "password",
    "konto",
];
/// То же целым словом в любой форме: «счётчик» и «кодекс» не о них.
const VAULT_WORDS: &[&str] = &["счет", "код"];

/// Говорит ли хозяин о переписке или почте.
pub(crate) fn about_letters(wish: &str) -> bool {
    let words = words(wish);
    // «Кто написал „Войну и мир“» не о переписке, «кто мне написал» о ней.
    let author = words.first().is_some_and(|w| w == "кто")
        && words.len() > 2
        && !words.iter().any(|w| w == "мне" || w == "нам");
    words
        .iter()
        .filter(|w| !(author && w.starts_with("написал")))
        .any(|w| LETTERS.iter().any(|s| w.starts_with(s)) || LETTER_WORDS.contains(&w.as_str()))
}

/// Начала слов об учебных заданиях.
const HOMEWORK: &[&str] = &[
    "домашк",
    "домашн",
    "задани",
    "сдава",
    "сдать",
    "сдач",
    "несдела",
    "hausaufg",
    "aufgabe",
    "abgabe",
    "abgeb",
    "homework",
    "assignment",
];

/// Говорит ли хозяин об учебных заданиях.
fn about_homework(wish: &str) -> bool {
    words(wish)
        .iter()
        .any(|w| w == "дз" || HOMEWORK.iter().any(|s| w.starts_with(s)))
}

/// Раздел заданий в Teams, а не чат: по заголовку окна «Задания | 10Б | Microsoft Teams».
fn is_homework(title: &str) -> bool {
    const SECTION: &[&str] = &[
        "задания",
        "задание",
        "aufgaben",
        "aufgabe",
        "assignments",
        "assignment",
    ];
    let low = title.to_lowercase();
    let first = low.split(['|', '-', '–', '—']).next().unwrap_or("");
    // «(3) Задания»: сколько нового.
    let first = first.rsplit(')').next().unwrap_or("").trim();
    low.contains("teams") && SECTION.contains(&first)
}

/// Разрешение хозяина на эту просьбу.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Copy)]
pub(crate) struct Leave {
    /// Хозяин сам говорит о том, что перед ним.
    pub(crate) asked: bool,
    /// Он назвал таблицу, отчёт или документ, а где они, не сказал. Открытую им работу это
    /// показывает, а переписку, почту и банк нет: таблицы есть и в его папках (25.12).
    paper: bool,
    /// Он о нём не говорил, окно открыла его просьба, см. [`super::opened`].
    lent: bool,
    /// Он говорит об учебных заданиях, а впереди их раздел в Teams. Чатов рядом это не открывает.
    homework: bool,
    /// Страницу впереди попросил мозг, см. [`crate::Executor::brain_wants_page`].
    wanted: bool,
    safety: Safety,
}

impl Leave {
    /// `told`: слова хозяина, не мозга.
    pub(crate) fn of(told: Option<&str>, safety: Safety) -> Self {
        // «Счёт матча» и «напиши код на питоне» не о деньгах и не о паролях.
        const OTHER: &[&str] = &["матч", "игр", "футбол", "хокке", "напиш", "write"];
        let vault = |t: &str| {
            let words = words(t);
            let has = |list: &[&str]| words.iter().any(|w| list.iter().any(|s| w.starts_with(s)));
            let named = words
                .iter()
                .any(|w| VAULT_WORDS.iter().any(|s| alfred_fuzzy::same_word(w, s)));
            (named || has(VAULTS)) && !has(OTHER)
        };
        Self {
            asked: told.is_some_and(|t| {
                says_here(t) || about_letters(t) || draft::asks(t, safety) || vault(t)
            }),
            paper: told.is_some_and(wants_page),
            lent: false,
            homework: false,
            wanted: false,
            safety,
        }
    }

    /// Хозяин спросил именно об этом.
    pub(crate) const fn asked(safety: Safety) -> Self {
        Self {
            asked: true,
            paper: false,
            lent: false,
            homework: false,
            wanted: false,
            safety,
        }
    }

    /// Окно открыла просьба, хотя слов о нём в ней нет.
    pub(crate) const fn lent(safety: Safety) -> Self {
        Self {
            asked: true,
            paper: false,
            lent: true,
            homework: false,
            wanted: false,
            safety,
        }
    }

    /// То же разрешение для окна `title`: просьба о заданиях открывает их раздел в Teams, хотя сам Teams
    /// это переписка.
    pub(crate) fn over(self, told: Option<&str>, title: &str) -> Self {
        // Сказал и о переписке: тогда она и открыта, как обычно.
        let task = told.is_some_and(|t| about_homework(t) && !about_letters(t));
        if !task || !is_homework(title) {
            return self;
        }
        Self {
            asked: true,
            homework: true,
            ..self
        }
    }

    /// Открыто только ради заданий и только пока впереди их раздел.
    pub(crate) fn homework(&self, title: &str) -> Option<bool> {
        self.homework.then(|| is_homework(title))
    }

    pub(crate) const fn is_lent(&self) -> bool {
        self.lent
    }

    /// То же, но страницу попросил мозг: «когда я могу забрать книжки» перед страницей заказа. Личное
    /// (банк, переписка, вход) по-прежнему открывают только слова хозяина.
    pub(crate) const fn wanted(self) -> Self {
        Self {
            wanted: true,
            ..self
        }
    }

    /// Открыты ли обычные разделы его работы: заказ, кабинет, документ.
    pub(crate) const fn shows_work(&self) -> bool {
        self.asked || self.paper || self.wanted
    }

    /// Страницу попросил один мозг, в словах хозяина о ней ничего нет.
    pub(crate) const fn only_wanted(&self) -> bool {
        self.wanted && !self.asked && !self.paper
    }

    /// Хозяин ни о чём не спрашивал: личное закрыто всё.
    pub(crate) const fn unasked() -> Self {
        Self {
            asked: false,
            paper: false,
            lent: false,
            homework: false,
            wanted: false,
            safety: Safety::STANDARD,
        }
    }

    /// Открыто ли то, к чему относятся эти пункты. «Спрашивает» здесь то же, что «закрыто»:
    /// остановиться на полпути и спросить чтение пока не умеет.
    pub(crate) fn opens(&self, guards: &[Guard]) -> bool {
        match self.safety.strictest(guards) {
            None => true,
            Some(stand) => self.asked && stand == Stand::Own,
        }
    }

    /// Спрятать пароли и длинные ключи в документе с диска, если они закрыты. Числа остаются: в
    /// таблице и договоре рядом со словом «код» стоит товар, а не вход.
    pub(crate) fn without_passwords<'a>(&self, text: &'a str) -> Cow<'a, str> {
        if self.safety.of(Guard::Secrets) == Stand::Own {
            Cow::Borrowed(text)
        } else {
            Cow::Owned(super::error::without_passwords(text))
        }
    }

    /// Спрятать коды из сообщений и писем, если пароли и коды закрыты.
    pub(crate) fn without_codes<'a>(&self, text: &'a str) -> Cow<'a, str> {
        if self.safety.of(Guard::Secrets) == Stand::Own {
            Cow::Borrowed(text)
        } else {
            hide_codes(text)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Leave;
    use alfred_domain::{Guard, Safety, Stand};
    use alfred_pocket::hide_codes;

    #[test]
    fn letters_open_on_request_and_the_table_decides_about_the_rest() {
        let standard = Safety::STANDARD;
        for (told, guard, table, want) in [
            ("что мне ответить", Guard::Chats, standard, true),
            ("прочитай сообщение", Guard::Chats, standard, true),
            ("какая погода завтра", Guard::Chats, standard, false),
            ("добавь молоко в список", Guard::Chats, standard, false),
            ("какой счёт матча", Guard::Chats, standard, false),
            ("какой код пришёл", Guard::Chats, standard, true),
            ("сколько на счету", Guard::Chats, standard, true),
            ("сбрось счётчик", Guard::Chats, standard, false),
            ("открой уголовный кодекс", Guard::Chats, standard, false),
            ("напиши код на питоне", Guard::Chats, standard, false),
            ("кто написал войну и мир", Guard::Chats, standard, false),
            ("сколько на счёте в банке", Guard::Bank, standard, false),
            (
                "сколько на счёте в банке",
                Guard::Bank,
                standard.with(Guard::Bank, Stand::Own),
                true,
            ),
            (
                "прочитай сообщение",
                Guard::Chats,
                standard.with(Guard::Chats, Stand::Closed),
                false,
            ),
        ] {
            assert_eq!(Leave::of(Some(told), table).opens(&[guard]), want, "{told}");
        }
    }

    /// Впереди чат, а просят о своей таблице. Слово «таблица» показывает его работу, но не переписку;
    /// прямые слова об открытом показывают и её.
    #[test]
    fn a_paper_named_without_a_place_does_not_open_a_chat() {
        for (told, chat) in [
            ("сложи по таблице расходов, сколько ушло на краску", false),
            ("проверь отчёт за ноябрь, есть ли там подпись", false),
            ("какой первый пункт в списке покупок", false),
            ("допиши строку в смету на кухню", false),
            ("удали презентацию по биологии", false),
            ("сколько страниц в отчёте за ноябрь", false),
            ("посчитай сумму в этой таблице", true),
            ("что тут вышло по таблице", true),
            ("допиши абзац", true),
            ("исправь ошибки", true),
            ("замени слово привет на здравствуйте", true),
            ("выдели жирным первый абзац", true),
            ("выпиши цифры отсюда", true),
            ("исправь ошибки в отчёте", false),
            ("убери звук", false),
            ("поменяй обои", false),
            ("перескажи страницу и сохрани в папку Работа", true),
            ("во сколько мы встречаемся, посмотри в переписке", true),
        ] {
            let leave = Leave::of(Some(told), Safety::STANDARD);
            assert_eq!(leave.opens(&[Guard::Chats]), chat, "{told}");
            assert!(leave.shows_work(), "{told}");
        }
    }

    #[test]
    fn codes_and_passwords_are_hidden_in_any_text() {
        assert_eq!(
            hide_codes("Ваш код: 123 456. Встреча в 2027 году"),
            "Ваш код: •••••••. Встреча в •••• году"
        );
        let far = format!("Ihr Code kommt. {} 482913", "слово ".repeat(200));
        for (text, secret) in [
            ("Bestätigungscode 482913", "482913"),
            ("Ihre mTAN ist 48 29 13", "48 29 13"),
            ("Подтверждение входа: 482913", "482913"),
            ("Код для входа 7KQ4F", "7KQ4F"),
            ("Ваш пароль: Qwerty!23", "Qwerty!23"),
            ("пароль от сети: солнышко", "солнышко"),
            ("https://a.example/reset?token=abcdef&x=1", "abcdef"),
            (far.as_str(), "482913"),
        ] {
            assert!(!hide_codes(text).contains(secret), "{text}");
        }
        for text in ["Встреча в 1530", "Заказ 482913 в пути, кодекс чести"]
        {
            assert_eq!(hide_codes(text), text);
        }
    }
}
